//! Brains that speak the chat protocol OpenAI made common: OpenAI itself, OpenRouter, and a model on this PC (Ollama, LM Studio and others).
//! They get the same tools as Claude, in the same separate process, so questions, locked programs and stops work the same way.
use crate::{agent::{Event, PROMPT}, json::{b64, quote, J}, lang::t, net, R};
use std::{io::{BufRead, BufReader, Write}, os::windows::process::CommandExt, path::PathBuf, process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering::SeqCst}, mpsc::{self, Receiver, Sender}, Arc, Mutex}, thread};

/// One maker of models: its name in the window and in file names, where it listens, the model taken first, and whether it wants a key.
pub struct Maker { pub name: &'static str, pub id: &'static str, pub url: &'static str, pub model: &'static str, pub key: bool, pub page: &'static str, pub models: &'static str }
// No model is built in: their names change every few months, so the user types the one they want.
pub const OPENAI: Maker = Maker { name: "OpenAI", id: "openai", url: "https://api.openai.com/v1", model: "", key: true, page: "https://platform.openai.com/api-keys", models: "https://platform.openai.com/docs/models" };
pub const OPENROUTER: Maker = Maker { name: "OpenRouter", id: "openrouter", url: "https://openrouter.ai/api/v1", model: "", key: true, page: "https://openrouter.ai/keys", models: "https://openrouter.ai/models" };
pub const LOCAL: Maker = Maker { name: "Local", id: "local", url: "http://localhost:11434/v1", model: "", key: false, page: "", models: "https://ollama.com/search?c=vision" };

// ---- what the user chose: the model of each maker and the address of the local server ----

fn file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_models.txt"))).unwrap_or("deepdive_models.txt".into()) }
fn chosen(key: &str) -> Option<String> { std::fs::read_to_string(file()).ok()?.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=').map(|v| v.trim().to_string())).filter(|v| !v.is_empty()) }
fn choose(key: &str, value: &str) -> R<()> {
    let old = std::fs::read_to_string(file()).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k != key)).map(String::from).collect();
    if !value.trim().is_empty() { lines.push(format!("{key}={}", value.trim())); }
    std::fs::write(file(), lines.join("\r\n") + "\r\n").map_err(|e| format!("{}: {e}", t("Das lässt sich nicht speichern")))
}
impl Maker {
    pub fn model(&self) -> String { chosen(self.id).unwrap_or(self.model.into()) }
    pub fn address(&self) -> String { if self.key { self.url.into() } else { chosen("local_url").unwrap_or(self.url.into()) } }
    /// Takes what the user typed into the card: a model name, or for the local server also its address.
    pub fn take(&self, typed: &str) -> R<&'static str> {
        let v = typed.trim();
        if v.is_empty() || v.len() > 200 || v.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\') { return Err(t("Schreib nur den Namen des Modells, ohne Leerzeichen.").into()) }
        if v.starts_with("http://") || v.starts_with("https://") {
            if self.key { return Err(t("Hier gehört der Name des Modells hin, keine Adresse.").into()) }
            choose("local_url", v.trim_end_matches('/'))?;
            return Ok(t("Adresse gespeichert."))
        }
        choose(self.id, v)?;
        Ok(t("Modell gespeichert."))
    }
}

// ---- the conversation ----

struct Shared { stop: AtomicBool, ended: AtomicBool, tools: Mutex<Option<ChildStdin>> }
pub struct Chat { out: Sender<String>, sh: Arc<Shared> }

impl Chat {
    pub fn start(maker: &'static Maker, tell: impl Fn(Event) + Send + 'static) -> Chat {
        let (out, rx) = mpsc::channel();
        let sh = Arc::new(Shared { stop: AtomicBool::new(false), ended: AtomicBool::new(false), tools: Mutex::new(None) });
        let s = sh.clone();
        thread::spawn(move || {
            if let Err(e) = run(maker, &s, rx, &tell) { if !s.ended.load(SeqCst) { tell(Event::Broken(e)) } }
            *s.tools.lock().unwrap() = None; // ends the tool process, which lets go of all keys
            tell(Event::Gone);
        });
        Chat { out, sh }
    }
    pub fn say(&self, text: &str) -> R<()> { self.sh.stop.store(false, SeqCst); self.out.send(text.into()).map_err(|_| t("Die Verbindung zum Modell ist weg.").to_string()) }
    /// Ends the current answer: a running tool is told to stop, and whatever the model still sends is dropped.
    pub fn stop(&self) {
        self.sh.stop.store(true, SeqCst);
        if let Some(i) = self.sh.tools.lock().unwrap().as_mut() { let _ = writeln!(i, r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{}}}}"#).and_then(|_| i.flush()); }
    }
}
impl Drop for Chat { fn drop(&mut self) { self.sh.ended.store(true, SeqCst); self.stop(); } }

/// The tools, started like for Claude, with their list in the words of the chat protocol.
fn tools(name: &str) -> R<(Child, ChildStdin, BufReader<ChildStdout>, String)> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(me).args(["mcp", "--panel", &std::process::id().to_string(), "--as", name]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    let (mut i, o) = (c.stdin.take().ok_or("no stdin")?, c.stdout.take().ok_or("no stdout")?);
    let mut o = BufReader::new(o);
    let mut line = String::new();
    writeln!(i, r#"{{"jsonrpc":"2.0","id":0,"method":"tools/list"}}"#).and_then(|_| i.flush()).and_then(|_| o.read_line(&mut line)).map_err(|e| e.to_string())?;
    let j = J::parse(line.trim())?;
    let Some(J::Arr(all)) = j.get("result").and_then(|r| r.get("tools")) else { return Err("the tools do not answer".into()) };
    Ok((c, i, o, all.iter().map(declare).collect::<Vec<_>>().join(",")))
}
fn declare(tool: &J) -> String {
    let s = |k: &str| tool.get(k).unwrap_or(&J::Null).to_string();
    format!(r#"{{"type":"function","function":{{"name":{},"description":{},"parameters":{}}}}}"#, s("name"), s("description"), tool.get("inputSchema").map_or(r#"{"type":"object","properties":{}}"#.into(), J::to_string))
}

/// One entry of the conversation. A picture is kept apart, so old ones can be left out.
struct Said { json: String, picture: Option<String>, turn: bool }
impl Said {
    fn user(text: &str, jpeg: Option<&[u8]>, turn: bool) -> Said {
        Said { json: format!(r#"{{"type":"text","text":{}}}"#, quote(text)), picture: jpeg.map(|p| format!(r#"{{"type":"image_url","image_url":{{"url":"data:image/jpeg;base64,{}"}}}}"#, b64(p))), turn }
    }
    fn plain(json: String) -> Said { Said { json, picture: None, turn: false } }
    fn write(&self, with_picture: bool, is_user: bool) -> String {
        if !is_user { return self.json.clone() }
        match (&self.picture, with_picture) {
            (Some(p), true) => format!(r#"{{"role":"user","content":[{},{p}]}}"#, self.json),
            (Some(_), false) => format!(r#"{{"role":"user","content":[{},{{"type":"text","text":"(An older screenshot was here. It is left out now.)"}}]}}"#, self.json),
            _ => format!(r#"{{"role":"user","content":[{}]}}"#, self.json),
        }
    }
}
/// The whole request. Only the two newest pictures go along, and a long conversation loses its oldest turns.
fn body(model: &str, system: &str, said: &mut Vec<Said>, tools: &str) -> String {
    while said.len() > 60 { let next = said.iter().skip(1).position(|s| s.turn).map_or(said.len(), |i| i + 1); if next >= said.len() { break } said.drain(..next); }
    let mut left = 2;
    let mut all: Vec<String> = said.iter().rev().map(|s| { let is_user = s.json.starts_with(r#"{"type":"text""#); let with = s.picture.is_some() && left > 0; if with { left -= 1; } s.write(with, is_user) }).collect();
    all.reverse();
    format!(r#"{{"model":{},"messages":[{{"role":"system","content":{}}},{}],"tools":[{tools}]}}"#, quote(model), quote(system), all.join(","))
}

/// What the tool process answered: its words, its newest picture, and whether the user stopped everything.
fn result(line: &str) -> (String, Option<String>) {
    let j = J::parse(line.trim()).unwrap_or(J::Null);
    let r = j.get("result");
    let (mut text, mut pic) = (String::new(), None);
    if let Some(J::Arr(a)) = r.and_then(|r| r.get("content")) {
        for c in a {
            if let Some(t) = c.get("text").and_then(J::str) { text += t }
            if let Some(d) = c.get("data").and_then(J::str) { pic = Some(format!(r#"{{"type":"image_url","image_url":{{"url":"data:{};base64,{d}"}}}}"#, c.get("mimeType").and_then(J::str).unwrap_or("image/jpeg"))) }
        }
    }
    if r.is_none() { text = j.get("error").and_then(|e| e.get("message")).and_then(J::str).map_or("ERROR the tool gave no answer".into(), |m| format!("ERROR {m}")) }
    else if r.is_some_and(|r| r.get("isError") == Some(&J::Bool(true))) && !text.starts_with("ERROR") { text = format!("ERROR {text}") }
    if text.is_empty() { text = if pic.is_some() { "The picture of the screen follows.".into() } else { "done".into() } }
    (text, pic)
}

/// The server's refusal in the user's language.
fn explain(maker: &Maker, code: u32, why: &str) -> String {
    crate::watch::log(&format!("chat failed {code} {}", why.chars().take(200).collect::<String>()));
    let said = J::parse(why).ok().and_then(|j| { let e = j.get("error")?; e.get("message").and_then(J::str).or(e.str()).map(String::from) }).unwrap_or(why.chars().take(160).collect());
    let low = said.to_lowercase();
    let what = if code == 0 && !maker.key { t("Der lokale Server antwortet nicht. Läuft er, und stimmt die Adresse?") }
        else if code == 0 { t("Keine Verbindung zum Anbieter. Prüf dein Internet.") }
        else if code == 401 || code == 403 { t("Der Anbieter nimmt den API-Key nicht an. Klick unten auf „API-Key“ und füg ihn neu ein.") }
        else if code == 402 || low.contains("insufficient") || low.contains("credit") || low.contains("billing") { t("Dein Guthaben beim Anbieter reicht nicht.") }
        else if code == 404 || low.contains("model") && (low.contains("not found") || low.contains("does not exist")) { t("Der Anbieter kennt dieses Modell nicht. Klick unten auf „Modell“ und schreib einen anderen Namen.") }
        else if low.contains("tool") || low.contains("function") || low.contains("image") || low.contains("vision") { t("Dieses Modell kann keine Bilder sehen oder keine Werkzeuge benutzen. Nimm ein anderes Modell.") }
        else if code == 429 { t("Der Anbieter bremst gerade. Warte kurz und schick es noch einmal.") }
        else { t("Der Anbieter hat einen Fehler gemeldet.") };
    if said.trim().is_empty() { what.into() } else { format!("{what}\n{} {}: {}", maker.name, if code > 0 { code.to_string() } else { String::new() }, said.trim()) }
}

fn run(maker: &'static Maker, sh: &Arc<Shared>, rx: Receiver<String>, tell: &dyn Fn(Event)) -> R<()> {
    let (mut child, stdin, mut lines, list) = tools(maker.name)?;
    *sh.tools.lock().unwrap() = Some(stdin);
    let system = PROMPT.replacen("You are Claude, working", &format!("You are an AI model (reached through {}), working", maker.name), 1)
        + "\nYou act only by calling the tools. X and Y of click, move and drag are pixels in the newest screenshot you got, counted from its upper left corner. Never say that you did something unless a tool call did it.";
    let mut said: Vec<Said> = vec![];
    let mut n = 0;
    tell(Event::Ready);
    for text in rx {
        if sh.ended.load(SeqCst) { break }
        // The picture of the screen goes along, so the model can act at once.
        let pic = crate::eye::since(std::time::Instant::now()).and_then(|f| crate::eye::picture(&f, None)).ok();
        said.push(Said::user(&if pic.is_some() { format!("{text}\n\n(The picture shows the whole screen as it is right now, in the size and coordinates that see gives.)") } else { text }, pic.as_deref(), true));
        let mut error = None;
        for round in 0.. {
            if sh.stop.load(SeqCst) || sh.ended.load(SeqCst) { break }
            if round >= 60 { error = Some(t("Das waren sehr viele Schritte ohne Ende. Ich höre hier auf.").to_string()); break }
            let key = if maker.key { net::of(maker.id, net::load_key) } else { None };
            if maker.key && key.is_none() { error = Some(t("Der API-Key fehlt. Klick unten auf „API-Key“.").into()); break }
            let answer = match net::ask(&format!("{}/chat/completions", maker.address()), key.as_deref(), &body(&maker.model(), &system, &mut said, &list)) {
                Ok(a) => a,
                Err((code, why)) => { error = Some(explain(maker, code, &key.as_ref().map_or(why.clone(), |k| why.replace(k.as_str(), "…")))); break }
            };
            if sh.stop.load(SeqCst) || sh.ended.load(SeqCst) { break }
            let j = J::parse(&answer).unwrap_or(J::Null);
            if let Some(u) = j.get("usage") { crate::watch::log(&format!("usage {u}")); }
            let Some(m) = (match j.get("choices") { Some(J::Arr(c)) => c.first().and_then(|c| c.get("message")), _ => None }) else { error = Some(explain(maker, 200, &answer)); break };
            let words = m.get("content").and_then(J::str).unwrap_or("").trim().to_string();
            let calls: Vec<&J> = match m.get("tool_calls") { Some(J::Arr(c)) => c.iter().collect(), _ => vec![] };
            if !words.is_empty() { tell(Event::Text(words.clone())) }
            // Only what the protocol knows goes back, whatever else the server added to its answer.
            let mine: Vec<String> = calls.iter().enumerate().map(|(i, c)| {
                let f = |k: &str| c.get("function").and_then(|f| f.get(k)).and_then(J::str).unwrap_or("").to_string();
                format!(r#"{{"id":{},"type":"function","function":{{"name":{},"arguments":{}}}}}"#, quote(c.get("id").and_then(J::str).unwrap_or(&format!("call{i}"))), quote(&f("name")), quote(&f("arguments")))
            }).collect();
            said.push(Said::plain(format!(r#"{{"role":"assistant","content":{}{}}}"#, if words.is_empty() && !mine.is_empty() { "null".to_string() } else { quote(&words) }, if mine.is_empty() { String::new() } else { format!(r#","tool_calls":[{}]"#, mine.join(",")) })));
            if calls.is_empty() { break }
            let mut newest = None;
            for (i, c) in calls.iter().enumerate() {
                let f = |k: &str| c.get("function").and_then(|f| f.get(k)).and_then(J::str).unwrap_or("").to_string();
                let (id, name, args) = (c.get("id").and_then(J::str).map_or(format!("call{i}"), String::from), f("name"), f("arguments"));
                let args = if args.trim().is_empty() { "{}".to_string() } else { args };
                let text = if sh.stop.load(SeqCst) { "STOPPED by the user. Do not try again. End your turn and wait until the user writes.".to_string() }
                    else if !matches!(J::parse(&args), Ok(J::Obj(_))) { "ERROR the arguments are not a JSON object".to_string() }
                    else {
                        tell(Event::Tool(name.clone()));
                        crate::watch::log(&format!("tool {name} {}", args.chars().take(300).collect::<String>()));
                        n += 1;
                        let mut line = String::new();
                        let ok = sh.tools.lock().unwrap().as_mut().is_some_and(|i| writeln!(i, r#"{{"jsonrpc":"2.0","id":{n},"method":"tools/call","params":{{"name":{},"arguments":{args}}}}}"#, quote(&name)).and_then(|_| i.flush()).is_ok())
                            && lines.read_line(&mut line).is_ok_and(|n| n > 0);
                        if !ok { let _ = child.kill(); return Err(t("Die Werkzeuge sind ausgefallen. Schick die Aufgabe bitte noch einmal.").into()) }
                        let (text, pic) = result(&line);
                        if pic.is_some() { newest = pic; }
                        text
                    };
                said.push(Said::plain(format!(r#"{{"role":"tool","tool_call_id":{},"content":{}}}"#, quote(&id), quote(&text))));
            }
            // The protocol takes pictures only from the user, so the newest one follows the answers of the tools.
            if let Some(p) = newest { said.push(Said { json: r#"{"type":"text","text":"(The program, not the user: this is the screen after your tool calls.)"}"#.into(), picture: Some(p), turn: false }); }
        }
        if sh.ended.load(SeqCst) { break }
        tell(Event::Done { error, login: false });
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_new_pictures_go_along() {
        let mut said: Vec<Said> = (0..4).map(|i| Said::user(&format!("task {i}"), Some(&[1, 2, 3]), true)).collect();
        let b = body("m", "sys", &mut said, "");
        let j = J::parse(&b).unwrap();
        assert_eq!(b.matches("image_url\":{").count(), 2);
        assert_eq!(b.matches("older screenshot").count(), 2);
        let Some(J::Arr(m)) = j.get("messages") else { panic!() };
        assert_eq!(m.len(), 5);
        assert!(b.find("task 0").unwrap() < b.find("task 3").unwrap() && m[4].to_string().contains("image_url"));
    }
    #[test]
    fn long_talks_lose_whole_turns() {
        let mut said: Vec<Said> = vec![];
        for i in 0..30 { said.push(Said::user(&format!("task {i}"), None, true)); said.push(Said::plain(r#"{"role":"assistant","content":"ok"}"#.into())); said.push(Said::plain(r#"{"role":"tool","tool_call_id":"a","content":"x"}"#.into())); }
        let b = body("m", "sys", &mut said, "");
        assert!(said.len() <= 60 && said[0].turn && J::parse(&b).is_ok());
    }
    #[test]
    fn tool_answers_are_read() {
        assert_eq!(result(r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"played 2 actions"},{"type":"image","data":"QUJD","mimeType":"image/jpeg"}]}}"#), ("played 2 actions".into(), Some(r#"{"type":"image_url","image_url":{"url":"data:image/jpeg;base64,QUJD"}}"#.into())));
        assert_eq!(result(r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"no such key"}]}}"#).0, "ERROR no such key");
        assert!(result("rubbish").0.starts_with("ERROR"));
    }
    #[test]
    fn typed_models_are_checked() {
        assert!(OPENAI.take("gpt 5").is_err() && OPENAI.take("").is_err() && OPENAI.take("https://example.com/v1").is_err() && LOCAL.take("a\"b").is_err());
    }
}
