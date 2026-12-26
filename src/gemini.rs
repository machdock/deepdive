//! Gemini Live as the other brain: speech and text go to Google, sound comes back. It uses the same tools as Claude,
//! in the same separate process, so questions, locked programs and stops work the same way.
use crate::{agent::{Event, PROMPT}, ffi::*, json::{b64, quote, J}, net::{self, Socket}, voice::{self, WaveFormat, WaveHdr}, win::*, R};
use std::{collections::{HashSet, VecDeque}, io::{BufRead, BufReader, Write}, os::windows::process::CommandExt, process::{Child, ChildStdin, Command, Stdio}, ptr::null_mut,
    sync::{atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::SeqCst}, mpsc::{self, Receiver, Sender}, Arc, Mutex}, thread, time::{Duration, Instant}};

const MODEL: &str = "models/gemini-live-1";
pub const HOST: &str = "generativelanguage.googleapis.com";
pub const PATH: &str = "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key=";

/// With this, a new connection goes on with the old conversation.
static HANDLE: Mutex<Option<(String, Instant)>> = Mutex::new(None);
/// Pictures belong into the answer of a tool. If the server refuses that, they go the way of camera pictures.
static AS_CAMERA: AtomicBool = AtomicBool::new(false);

/// What the parts of one connection share.
struct Shared { quiet: AtomicU8, turn: AtomicBool, ended: AtomicBool, sent_picture: AtomicBool, lost: AtomicBool, player: Player, gone: Mutex<HashSet<String>>, tools: Mutex<Option<ChildStdin>>, /// For the answer that promises or claims a step without a tool call: whether a tool was called in this turn, what was said in it, and whether the reminder went out already.
    acted: AtomicBool, spoke: Mutex<String>, nudged: AtomicBool }
/// Values of `quiet`: let everything through, drop the rest of this answer, drop everything.
const HEAR: u8 = 0;
const REST: u8 = 1;
const DROP: u8 = 2;

pub struct Gemini { out: Sender<Option<String>>, sh: Arc<Shared> }

/// Forgets the conversation, for a really new one.
pub fn forget() { *HANDLE.lock().unwrap() = None; }

impl Gemini {
    pub fn start(key: String, tell: impl Fn(Event) + Send + Sync + 'static) -> Gemini {
        let (out, rx) = mpsc::channel();
        let sh = Arc::new(Shared { quiet: AtomicU8::new(HEAR), turn: AtomicBool::new(false), ended: AtomicBool::new(false), sent_picture: AtomicBool::new(false), lost: AtomicBool::new(false), player: Player::new(), gone: Mutex::default(), tools: Mutex::new(None), acted: AtomicBool::new(false), spoke: Mutex::default(), nudged: AtomicBool::new(false) });
        let (s, o, tell) = (sh.clone(), out.clone(), Arc::new(tell));
        thread::spawn(move || {
            let r = run(&key, &s, o, rx, tell.clone());
            s.player.hush();
            *s.tools.lock().unwrap() = None; // ends the tool process, which lets go of all keys
            if let (Err(e), false) = (r, s.ended.load(SeqCst)) { tell(Event::Broken(e.replace(&key, "…"))) }
            tell(Event::Gone);
        });
        Gemini { out, sh }
    }
    pub fn say(&self, t: &str) -> R<()> {
        self.out.send(Some(format!(r#"{{"clientContent":{{"turns":[{{"role":"user","parts":[{{"text":{}}}]}}],"turnComplete":true}}}}"#, quote(t)))).map_err(|_| "Die Verbindung zu Gemini ist weg.".to_string())
    }
    /// Silence at once. Whatever still comes of this answer is dropped.
    pub fn stop(&self) { self.sh.quiet.store(DROP, SeqCst); self.sh.player.hush(); }
    /// Listens to answers again after a stop.
    pub fn resume(&self) { if self.sh.quiet.load(SeqCst) == DROP { self.sh.quiet.store(if self.sh.turn.load(SeqCst) { REST } else { HEAR }, SeqCst); } }
    pub fn hush(&self) { self.sh.player.hush(); }
    /// Where the microphone sends its sound to. None means that it was switched off.
    pub fn ear(&self) -> impl FnMut(Option<&[f32]>) + Send + 'static {
        let (out, mut gate) = (self.out.clone(), Gate::default());
        move |p| match p {
            Some(p) => for p in gate.pass(p, voice::PLAYING.load(SeqCst) as f32 / 10_000.0) {
                let raw: Vec<u8> = p.iter().flat_map(|v| ((v * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()).collect();
                let _ = out.send(Some(format!(r#"{{"realtimeInput":{{"audio":{{"data":"{}","mimeType":"audio/pcm;rate=16000"}}}}}}"#, b64(&raw))));
            },
            None => { let _ = out.send(Some(r#"{"realtimeInput":{"audioStreamEnd":true}}"#.into())); }
        }
    }
}
impl Drop for Gemini { fn drop(&mut self) { self.sh.ended.store(true, SeqCst); self.sh.player.hush(); let _ = self.out.send(None); } }

/// Without headphones the microphone also hears Gemini. While it speaks, only sound that is clearly louder than its echo goes through.
struct Gate { echo: f32, loud: u32, open: u32, after: u32, last: VecDeque<Vec<f32>> }
impl Default for Gate { fn default() -> Gate { Gate { echo: 0.3, loud: 0, open: 0, after: 0, last: VecDeque::new() } } }
impl Gate {
    fn pass(&mut self, p: &[f32], playing: f32) -> Vec<Vec<f32>> {
        let mic = (p.iter().map(|v| v * v).sum::<f32>() / p.len().max(1) as f32).sqrt();
        if playing > 0.0 { self.after = 8 } else { self.after = self.after.saturating_sub(1) }
        if self.after == 0 { self.last.clear(); (self.loud, self.open) = (0, 0); return vec![p.to_vec()] }
        if playing > 0.004 {
            let r = mic / playing;
            if r < self.echo * 2.5 { self.echo += (r - self.echo) * 0.05; } else { self.echo *= 1.01; }
            self.echo = self.echo.clamp(0.005, 3.0);
            self.loud = if r > self.echo * 2.5 && mic > 0.012 { self.loud + 1 } else { 0 };
        }
        if self.loud >= 3 { self.open = 20 } else { self.open = self.open.saturating_sub(1) }
        self.last.push_back(p.to_vec());
        // The beginning of the words must not be lost.
        if self.open > 0 { return self.last.drain(..).collect() }
        if self.last.len() > 6 { self.last.pop_front().map(|p| vec![vec![0.0; p.len()]]).unwrap_or_default() } else { vec![] }
    }
}

/// The tools, started like for Claude, but marked as used by Gemini.
fn tools() -> R<(Child, ChildStdin, BufReader<std::process::ChildStdout>, String)> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(me).args(["mcp", "--panel", &std::process::id().to_string(), "--gemini"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    let (mut i, o) = (c.stdin.take().ok_or("no stdin")?, c.stdout.take().ok_or("no stdout")?);
    let mut o = BufReader::new(o);
    let mut line = String::new();
    writeln!(i, r#"{{"jsonrpc":"2.0","id":0,"method":"tools/list"}}"#).and_then(|_| i.flush()).and_then(|_| o.read_line(&mut line)).map_err(|e| e.to_string())?;
    let j = J::parse(line.trim())?;
    let Some(J::Arr(all)) = j.get("result").and_then(|r| r.get("tools")) else { return Err("the tools do not answer".into()) };
    let list = all.iter().map(declare).collect::<Vec<_>>().join(",");
    Ok((c, i, o, list))
}
/// Google writes types in capitals and wants no empty objects.
fn schema(j: &J) -> J {
    match j {
        J::Obj(o) => J::Obj(o.iter().filter(|(k, v)| k != "required" || !matches!(v, J::Arr(a) if a.is_empty())).map(|(k, v)| (k.clone(), match v { J::Str(s) if k == "type" => J::Str(s.to_uppercase()), J::Obj(_) => schema(v), _ => v.clone() })).collect()),
        _ => j.clone(),
    }
}
fn declare(t: &J) -> String {
    let s = |k: &str| t.get(k).unwrap_or(&J::Null).to_string();
    let p = t.get("inputSchema").filter(|i| !matches!(i.get("properties"), Some(J::Obj(o)) if o.is_empty())).map_or(String::new(), |i| format!(r#","parameters":{}"#, schema(i)));
    format!(r#"{{"name":{},"description":{},"behavior":"BLOCKING"{p}}}"#, s("name"), s("description"))
}
fn setup(tools: &str, handle: Option<&str>) -> String {
    let prompt = PROMPT.replace("You are Claude", concat!("You are Gemini, the voice of the program ", name!(), "")).replace("Every message of the user comes with a fresh picture of the whole screen: when it shows what you need, act on it at once and do not call see first. Never click from an older picture than that. Call see only for a closer look at a part, for the numbered list of things, or when you must know what happened.", "You get no picture with a message, and for a task that names its things you need none: tap and pull find the things themselves, so act at once. Call see only when you must know what is on the screen to decide what to do, or what happened.").replace("Your words are often read aloud", "You speak with the user")
        + "\nYour own eyes are weak on small things. Never decide yourself that a button or thing is missing and never leave one out: tap it by its name anyway, the tool finds it and tells you if it is really not there. Do not search for the things with see first: tap right away, the tool looks for you. After tap and pull write the full words the user used for the thing, unchanged and in their language, with everything that tells it apart: which window, which row, which color, and whether they mean the check box or the x beside a label. Never shorten them to the bare label, because the same label is often there more than once. Never add a color, a shape or a place of your own to these words: a wrong guess makes the tool find nothing. Never aim with numbers: click, drag and move with numbers are refused, on a chess board play square e4 or slide e2 e4. Put all steps of a task into one script, also when they are many. An example: the user says: click Ja in the window Frage, then the day 14, then the check box Lineal. Your first and only call is act with the script: tap den Knopf Ja im Fenster Frage; tap den Tag 14; tap das Kästchen Lineal. No see before it, and not one act for each step. Every message of the user is a new task, even when it reads like the one before: do it again with act, and never say that you did something which you did not do with a tool after that message. In a game a tapped key moves the figure almost nothing: hold it with a time, such as key right 700 or key w 1200, or fly with live and hold. Click into the game once before the first key."
        + "\nOn a chess board never use coordinates: play square e4 to click a square and slide e2 e4 to drag a piece. For things of the numbered list play press N. Everything else you cannot aim at with numbers, so never click, drag or move by coordinates: click with tap and words that say exactly which thing (tap the button Speichern), drag with pull and words (pull the puzzle piece with the letter B -> the empty slot labelled Platz 3). Put all taps and pulls you can into one script. Only the box of see takes numbers: thousandths of the screen, X from the left rim, Y from the top, then width and height, and it may be rough. If a tap did not do what it should, look again and describe the thing more exactly. A picture from see with a box shows only that part, bigger. You only see the screen when you call see or another tool, so look before you talk about it. Never say that something is done before the tool said so.";
    format!(r#"{{"setup":{{"model":"{MODEL}","generationConfig":{{"responseModalities":["AUDIO"],"mediaResolution":"MEDIA_RESOLUTION_HIGH"}},"systemInstruction":{{"parts":[{{"text":{}}}]}},"tools":[{{"functionDeclarations":[{tools}]}}],"inputAudioTranscription":{{}},"outputAudioTranscription":{{}},"contextWindowCompression":{{"slidingWindow":{{}}}},"sessionResumption":{}}}}}"#,
        quote(&prompt), handle.map_or("{}".into(), |h| format!(r#"{{"handle":{}}}"#, quote(h))))
}

/// The server's words in the user's language.
fn explain(code: u16, why: &str) -> String {
    crate::watch::log(&format!("gemini ended {code} {}", why.chars().take(200).collect::<String>()));
    let low = why.to_lowercase();
    let what = if low.contains("api key") || low.contains("api_key") || low.contains("credential") || low.contains("unauthenticated") || why.starts_with("status 401") || why.starts_with("status 403") { "Google nimmt den API-Key nicht an. Klick unten auf „API-Key“ und füg ihn neu ein." }
        else if low.contains("prepay") || low.contains("credits") || low.contains("depleted") || low.contains("payment required") || why.starts_with("status 402") { "Dein Guthaben bei Google ist leer. Lade es in Google AI Studio auf oder nimm Claude." }
        else if low.contains("quota") || low.contains("exhausted") || low.contains("billing") || why.starts_with("status 429") { "Dein Kontingent bei Google ist aufgebraucht. Warte etwas oder nimm Claude." }
        else if why.starts_with("Keine Verbindung") { return why.into() }
        else { "Gemini hat die Verbindung beendet." };
    if why.is_empty() && code == 0 { what.into() } else { format!("{what}\nGoogle: {} {}", if code > 0 { code.to_string() } else { String::new() }, why.trim()).replace(":  ", ": ") }
}

fn run(key: &str, sh: &Arc<Shared>, out: Sender<Option<String>>, rx: Receiver<Option<String>>, tell: Arc<dyn Fn(Event) + Send + Sync>) -> R<()> {
    let helper = thread::spawn(tools);
    let safe: String = key.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    // Only for tests: a pretended Google on this PC.
    let test = std::env::var("DEEPDIVE_GEMINI_TEST").ok().and_then(|p| p.parse::<u16>().ok());
    let ws = Arc::new(match test { Some(p) => Socket::open("127.0.0.1", p, &format!("{PATH}{safe}"), false), None => Socket::open(HOST, 443, &format!("{PATH}{safe}"), true) }.map_err(|e| explain(0, &e))?);
    let (mut child, stdin, mut lines, list) = helper.join().map_err(|_| "the tools did not start")??;
    *sh.tools.lock().unwrap() = Some(stdin);
    let handle = HANDLE.lock().unwrap().clone().filter(|h| h.1.elapsed() < Duration::from_secs(50 * 60)).map(|h| h.0);
    ws.send(&setup(&list, handle.as_deref())).map_err(|e| explain(0, &e))?;
    // Nothing may be sent before the server says that it is ready.
    loop {
        match ws.read() {
            Ok(m) => if J::parse(&String::from_utf8_lossy(&m)).is_ok_and(|j| j.get("setupComplete").is_some()) { break },
            Err((code, why)) => {
                let _ = child.kill();
                let e = explain(code, &why);
                if handle.is_some() { forget(); if e.starts_with("Gemini hat") { return Err("Gemini kennt das alte Gespräch nicht mehr. Schick es bitte noch einmal.".into()) } }
                return Err(e)
            }
        }
    }
    tell(Event::Ready);
    let s = ws.clone();
    let done = Arc::new(AtomicBool::new(false));
    let over = done.clone();
    thread::spawn(move || {
        while let Ok(Some(m)) = rx.recv() { if s.send(&m).is_err() { break } }
        s.end();
        // A server that does not answer the goodbye must not keep the thread that reads.
        for _ in 0..30 { if over.load(SeqCst) { return } thread::sleep(Duration::from_millis(100)); }
        s.kill();
    });
    let (work, jobs) = mpsc::channel::<(String, String, String)>();
    let (o, s) = (out.clone(), sh.clone());
    thread::spawn(move || {
        for (n, (id, name, args)) in jobs.into_iter().enumerate() {
            let mut line = String::new();
            let ok = s.tools.lock().unwrap().as_mut().is_some_and(|i| writeln!(i, r#"{{"jsonrpc":"2.0","id":{},"method":"tools/call","params":{{"name":{},"arguments":{args}}}}}"#, n + 1, quote(&name)).and_then(|_| i.flush()).is_ok())
                && lines.read_line(&mut line).is_ok_and(|n| n > 0);
            // Without its tools the conversation cannot go on, so it ends with a clear word.
            if !ok { s.lost.store(true, SeqCst); let _ = o.send(None); break }
            if s.gone.lock().unwrap().remove(&id) { continue }
            for m in reply(&id, &name, &line, AS_CAMERA.load(SeqCst)) { let _ = o.send(Some(m)); }
            if line.contains("\"image\"") { s.sent_picture.store(true, SeqCst); }
        }
        let _ = child.wait();
    });
    let r = loop {
        let m = match ws.read() { Ok(m) => m, Err(e) => break e };
        let Ok(j) = J::parse(&String::from_utf8_lossy(&m)) else { continue };
        if sh.ended.load(SeqCst) { continue }
        if let Some(h) = j.get("sessionResumptionUpdate") {
            if h.get("resumable") == Some(&J::Bool(true)) { if let Some(h) = h.get("newHandle").and_then(J::str).filter(|h| !h.is_empty()) { *HANDLE.lock().unwrap() = Some((h.into(), Instant::now())); } }
        }
        if let Some(J::Arr(ids)) = j.get("toolCallCancellation").and_then(|c| c.get("ids")) {
            sh.gone.lock().unwrap().extend(ids.iter().filter_map(J::str).map(String::from));
            if let Some(i) = sh.tools.lock().unwrap().as_mut() { let _ = writeln!(i, r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{}}}}"#).and_then(|_| i.flush()); }
        }
        if let Some(J::Arr(calls)) = j.get("toolCall").and_then(|c| c.get("functionCalls")) {
            sh.sent_picture.store(false, SeqCst);
            sh.acted.store(true, SeqCst);
            if sh.nudged.load(SeqCst) { let _ = sh.quiet.compare_exchange(REST, HEAR, SeqCst, SeqCst); }
            for c in calls {
                let s = |k: &str| c.get(k).and_then(J::str).unwrap_or("").to_string();
                tell(Event::Tool(s("name")));
                if let Some(f) = std::env::var_os("DEEPDIVE_LOG") { if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(f) { let _ = writeln!(f, "tool {} {}", s("name"), c.get("args").map_or("{}".into(), J::to_string)); } }
                let _ = work.send((s("id"), s("name"), c.get("args").map_or("{}".into(), J::to_string)));
            }
        }
        if let Some(u) = j.get("usageMetadata") { crate::credit::used(u); crate::watch::log(&format!("usage {u}")); }
        if let Some(c) = j.get("serverContent") {
            if content(c, sh, &*tell) { let _ = out.send(Some(format!(r#"{{"clientContent":{{"turns":[{{"role":"user","parts":[{{"text":{}}}]}}],"turnComplete":true}}}}"#, quote(NUDGE)))); }
        }
    };
    done.store(true, SeqCst);
    let _ = out.send(None);
    if sh.ended.load(SeqCst) { return Ok(()) }
    if sh.lost.load(SeqCst) { return Err(concat!("Die Werkzeuge von ", name!(), " sind ausgefallen, darum ist die Verbindung zu. Schick die Aufgabe bitte noch einmal.").into()) }
    // 1007 right after a picture: the server does not want it inside the answer.
    if r.0 == 1007 && sh.sent_picture.load(SeqCst) && !AS_CAMERA.swap(true, SeqCst) { return Err("Gemini wollte das Bild anders haben, das ist jetzt umgestellt. Schick die Aufgabe bitte noch einmal.".into()) }
    // Quiet for two minutes, or the usual end of a long connection. The next message goes on where this one ended.
    if r.0 == 1000 || r.0 == 1001 || HANDLE.lock().unwrap().is_some() && !sh.turn.load(SeqCst) && r.0 != 1007 && r.0 != 1011 { return Ok(()) }
    Err(explain(r.0, &r.1))
}

const NUDGE: &str = "(A note of the program, not of the user: you called no tool after the last message. If it asked for something to be done on the screen, do it now with act and say nothing before. If there is really nothing to do, say nothing at all.)";
/// Words that promise a step or claim one. Said in a turn without any tool call, nothing happened on the screen.
fn hollow(said: &str) -> bool {
    let s = said.to_lowercase();
    ["mach ich", "mache ich", "ich werde", "sofort", "geklickt", "gedrückt", "getippt", "gezogen", "erledigt", "i will", "i'll", "right away", "clicked", "pressed", "dragged"].iter().any(|w| s.contains(w))
}
/// True when the turn ended with a promise or a claim only, so that the caller reminds the model once.
fn content(c: &J, sh: &Shared, tell: &dyn Fn(Event)) -> bool {
    let is = |k: &str| c.get(k) == Some(&J::Bool(true));
    let words = |k: &str| c.get(k).and_then(|t| t.get("text")).and_then(J::str).filter(|t| !t.is_empty()).map(String::from);
    if let Some(t) = words("inputTranscription") { tell(Event::Heard(t)) }
    if is("interrupted") { sh.player.hush(); }
    let quiet = sh.quiet.load(SeqCst) != HEAR;
    if let Some(J::Arr(parts)) = c.get("modelTurn").and_then(|t| t.get("parts")) {
        if !sh.turn.swap(true, SeqCst) && !quiet { tell(Event::Busy) }
        for d in parts.iter().filter_map(|p| p.get("inlineData")) {
            let rate = d.get("mimeType").and_then(J::str).and_then(|m| m.split("rate=").nth(1)).and_then(|r| r.split(';').next()?.parse().ok()).unwrap_or(24_000);
            if !quiet && voice::ALOUD.load(SeqCst) { sh.player.play(rate, unb64(d.get("data").and_then(J::str).unwrap_or(""))); }
        }
    }
    if let Some(t) = words("outputTranscription") { crate::watch::log(&format!("{} {t}", if quiet { "unheard" } else { "says" })); sh.spoke.lock().unwrap().push_str(&t); }
    if let (Some(t), false) = (words("outputTranscription"), quiet) { tell(Event::Text(t)) }
    if is("turnComplete") || is("interrupted") {
        sh.turn.store(false, SeqCst);
        let _ = sh.quiet.compare_exchange(REST, HEAR, SeqCst, SeqCst);
        let (acted, said) = (sh.acted.swap(false, SeqCst), std::mem::take(&mut *sh.spoke.lock().unwrap()));
        if is("turnComplete") {
            // What the model says to the reminder itself is not for the user. Its words are heard again as soon as it calls a tool.
            if !acted && hollow(&said) && !sh.nudged.swap(true, SeqCst) { crate::watch::log("nudge"); let _ = sh.quiet.compare_exchange(HEAR, REST, SeqCst, SeqCst); return true }
            sh.nudged.store(false, SeqCst);
            tell(Event::Done { error: None, login: false })
        }
    }
    false
}

/// The answer of a tool for Gemini, with its picture.
fn reply(id: &str, name: &str, line: &str, camera: bool) -> Vec<String> {
    let j = J::parse(line.trim()).unwrap_or(J::Null);
    let r = j.get("result");
    let (mut text, mut pics) = (String::new(), vec![]);
    if let Some(J::Arr(a)) = r.and_then(|r| r.get("content")) {
        for c in a {
            if let Some(t) = c.get("text").and_then(J::str) { text += t }
            if let (Some(d), Some(m)) = (c.get("data").and_then(J::str), c.get("mimeType").and_then(J::str)) { pics.push((m.to_string(), d.to_string())) }
        }
    }
    let bad = r.is_none_or(|r| r.get("isError") == Some(&J::Bool(true)));
    if text.is_empty() { text = if pics.is_empty() { "no answer".into() } else { "Here is the picture.".into() } }
    let mut out = vec![];
    let mut parts = String::new();
    if camera { for (m, d) in &pics { out.push(format!(r#"{{"realtimeInput":{{"video":{{"data":"{d}","mimeType":"{m}"}}}}}}"#)) } if !pics.is_empty() { text += " The new picture came as a video frame."; } }
    else if !pics.is_empty() { parts = format!(r#","parts":[{}]"#, pics.iter().map(|(m, d)| format!(r#"{{"inlineData":{{"mimeType":"{m}","data":"{d}"}}}}"#)).collect::<Vec<_>>().join(",")); }
    out.push(format!(r#"{{"toolResponse":{{"functionResponses":[{{"id":{},"name":{},"response":{{"{}":{}}}{parts}}}]}}}}"#, quote(id), quote(name), if bad { "error" } else { "result" }, quote(&text)));
    out
}

fn unb64(s: &str) -> Vec<u8> {
    let (mut o, mut n, mut bits) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for c in s.bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => continue };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; o.push((n >> bits) as u8); }
    }
    o
}

// ---- sound ----

#[link(name = "winmm")]
extern "system" {
    fn waveOutOpen(h: *mut H, dev: u32, f: *const WaveFormat, cb: H, inst: usize, flags: u32) -> u32;
    fn waveOutPrepareHeader(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveOutUnprepareHeader(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveOutWrite(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveOutReset(h: H) -> u32;
    fn waveOutClose(h: H) -> u32;
}

struct Player { queue: Arc<Mutex<VecDeque<i16>>>, rate: Arc<AtomicU32>, cut: Arc<AtomicBool>, thread: thread::Thread, _alive: Arc<()> }
impl Player {
    fn new() -> Player {
        let (queue, rate, cut, alive) = (Arc::new(Mutex::new(VecDeque::new())), Arc::new(AtomicU32::new(24_000)), Arc::new(AtomicBool::new(false)), Arc::new(()));
        let (q, r, c, a) = (queue.clone(), rate.clone(), cut.clone(), Arc::downgrade(&alive));
        let t = thread::spawn(move || while a.strong_count() > 0 {
            if q.lock().unwrap().is_empty() { thread::park_timeout(Duration::from_millis(500)); continue }
            unsafe { talk(&q, r.load(SeqCst), &c) };
        });
        Player { queue, rate, cut, thread: t.thread().clone(), _alive: alive }
    }
    fn play(&self, rate: u32, d: Vec<u8>) {
        self.rate.store(rate, SeqCst);
        self.cut.store(false, SeqCst);
        self.queue.lock().unwrap().extend(d.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
        self.thread.unpark();
    }
    fn hush(&self) { self.queue.lock().unwrap().clear(); self.cut.store(true, SeqCst); }
}
/// Plays the queue until nothing came for a while. Four pieces of 20 ms are always on their way.
unsafe fn talk(q: &Mutex<VecDeque<i16>>, rate: u32, cut: &AtomicBool) {
    let f = WaveFormat { tag: 1, channels: 1, rate, bytes: rate * 2, align: 2, bits: 16, extra: 0 };
    let ready = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
    let mut h = null_mut();
    if waveOutOpen(&mut h, u32::MAX, &f, ready, 0, 0x50000) != 0 { q.lock().unwrap().clear(); CloseHandle(ready); return }
    let (n, len) = (size_of::<WaveHdr>() as u32, rate as usize / 50);
    let mut mem = vec![vec![0i16; len]; 4];
    let mut bufs: Vec<WaveHdr> = mem.iter_mut().map(|m| WaveHdr { data: m.as_mut_ptr(), len: len as u32 * 2, got: 0, user: 0, flags: 0, loops: 0, next: 0, res: 0 }).collect();
    let mut loud = [0f32; 4];
    for b in bufs.iter_mut() { waveOutPrepareHeader(h, b, n); }
    let mut last = Instant::now();
    loop {
        if cut.swap(false, SeqCst) { waveOutReset(h); }
        for (i, b) in bufs.iter_mut().enumerate() {
            if std::ptr::read_volatile(&b.flags) & 16 != 0 { continue }
            loud[i] = 0.0;
            let mut q = q.lock().unwrap();
            if q.is_empty() { continue }
            last = Instant::now();
            let mut sum = 0f32;
            for k in 0..len { let v = q.pop_front().unwrap_or(0); *b.data.add(k) = v; sum += (v as f32 / 32768.0).powi(2); }
            drop(q);
            loud[i] = (sum / len as f32).sqrt().max(0.0001);
            b.flags &= !1;
            waveOutWrite(h, b, n);
        }
        let on = loud.iter().any(|l| *l > 0.0);
        voice::PLAYING.store((loud.iter().fold(0f32, |a, b| a.max(*b)) * 10_000.0) as u32, SeqCst);
        voice::TALKING.store(on, SeqCst);
        if !on && last.elapsed() > Duration::from_millis(700) { break }
        WaitForSingleObject(ready, 20);
    }
    waveOutReset(h);
    for b in bufs.iter_mut() { waveOutUnprepareHeader(h, b, n); }
    waveOutClose(h);
    CloseHandle(ready);
}

/// Kept so that the address for keys is in one place.
pub fn key_page() { net::browse("https://aistudio.google.com/apikey") }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_promise_without_a_tool_is_hollow() {
        assert!(hollow("Mach ich sofort für dich."));
        assert!(hollow("Ich habe die Menüpunkte bereits angeklickt."));
        assert!(!hollow("Das ist ein Schachbrett."));
        assert!(!hollow(""));
    }
    #[test]
    fn base64_there_and_back() { for t in ["", "a", "ab", "abc", "Grüezi mitenand"] { assert_eq!(unb64(&b64(t.as_bytes())), t.as_bytes()); } }
    #[test]
    fn tools_in_googles_words() {
        let t = J::parse(r#"{"name":"see","description":"Look","inputSchema":{"type":"object","properties":{"box":{"type":"string"}},"required":[]}}"#).unwrap();
        assert_eq!(declare(&t), r#"{"name":"see","description":"Look","behavior":"BLOCKING","parameters":{"type":"OBJECT","properties":{"box":{"type":"STRING"}}}}"#);
        let t = J::parse(r#"{"name":"windows","description":"List","inputSchema":{"type":"object","properties":{},"required":[]}}"#).unwrap();
        assert_eq!(declare(&t), r#"{"name":"windows","description":"List","behavior":"BLOCKING"}"#);
        J::parse(&setup(&declare(&t), Some("h"))).unwrap();
    }
    #[test]
    fn answers_with_picture() {
        let line = r#"{"id":1,"result":{"content":[{"type":"text","text":"ok"},{"type":"image","mimeType":"image/jpeg","data":"QUJD"}],"isError":false}}"#;
        let r = reply("7", "act", line, false);
        assert!(r.len() == 1 && r[0].contains(r#""parts":[{"inlineData""#) && J::parse(&r[0]).is_ok(), "{r:?}");
        let r = reply("7", "act", line, true);
        assert!(r.len() == 2 && r[0].contains("video") && !r[1].contains("parts") && r.iter().all(|m| J::parse(m).is_ok()));
        assert!(reply("7", "act", "", false)[0].contains(r#""error":"no answer""#));
    }
    #[test]
    fn hears_the_user_over_its_own_voice() {
        let tone = |a: f32| vec![a; 512];
        let mut g = Gate::default();
        // Nothing is playing: everything passes at once.
        assert_eq!(g.pass(&tone(0.1), 0.0), vec![tone(0.1)]);
        // Two seconds of echo from the speakers: only silence goes out.
        let out: Vec<_> = (0..60).flat_map(|_| g.pass(&tone(0.03), 0.15)).collect();
        assert!(!out.is_empty() && out.iter().all(|p| p[0] == 0.0));
        // The user talks louder than the echo: it passes soon, with the beginning.
        let out: Vec<_> = (0..6).flat_map(|_| g.pass(&tone(0.15), 0.15)).collect();
        assert!(out.iter().filter(|p| p[0] > 0.1).count() == 6, "{}", out.len());
    }
    #[test]
    fn explains_errors() {
        assert!(explain(1008, "API key not valid").contains("Key nicht an") && explain(1011, "You exceeded your current quota").contains("Kontingent"));
        assert!(explain(1011, "Your prepayment credits are depleted").contains("Guthaben") && explain(0, "status 402").contains("Guthaben"));
    }
}
