//! Finds things on the screen for a brain that cannot aim by itself: a model that is good at pointing gets the picture and the words, and gives the places.
use crate::{gemini::HOST, json::{b64, quote, J}, R};

/// Tried in this order. DEEPDIVE_EYES names others, for trying them out.
/// The small quick model is not on the list: it finds the wrong square of a board too often, and a wrong click is worse than none.
const MODELS: [&str; 2] = ["gemini-3.6-flash", "gemini-3.8-flash"];

/// The middle of each described thing in thousandths of the picture, or None where it is not to be seen.
pub fn ask(jpeg: &[u8], what: &[String]) -> R<Vec<Option<(i32, i32)>>> {
    // Claude points best by far, so it is asked first where Claude Code is there. Google's pointing models are the way out.
    if std::env::var_os("DEEPDIVE_EYES").is_none() {
        match claude(jpeg, what) { Ok(p) => return Ok(p), Err(e) => crate::watch::log(&format!("point claude failed: {e}")) }
    }
    let key = crate::net::load_key().ok_or("finding things by words needs Claude Code or the Gemini API key")?;
    let safe: String = key.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let squares = what.iter().any(|w| square(w).is_some());
    let lines: String = what.iter().enumerate().map(|(i, w)| format!("{}. {w}\n", i + 1)).collect();
    let prompt = format!("Point at things in this screenshot. For each numbered line below, find that thing and give the point in its middle. Answer with JSON only: a list with one entry per line, in the same order, each {{\"point\":[y,x]}} with y and x from 0 to 1000, or {{\"point\":null}} if it is not on the screenshot.{}\n{lines}", if squares { " Some lines name squares of a chess board, like e4. For those the board itself is measured: add ONE more entry at the very end of the list, {\"board\":[ymin,xmin,ymax,xmax],\"a1\":\"bottom-left\"}. The box is the playing area of 8 by 8 squares, exactly along its outer edges, without any rim or frame. a1 tells in which corner the square a1 lies, read from the letters and numbers at the rim: \"bottom-left\" when white is at the bottom, \"top-right\" when the board is turned and black is at the bottom." } else { "" });
    let body = format!(r#"{{"contents":[{{"parts":[{{"inlineData":{{"mimeType":"image/jpeg","data":"{}"}}}},{{"text":{}}}]}}],"generationConfig":{{"responseMimeType":"application/json","temperature":0}}}}"#, b64(jpeg), quote(&prompt));
    let named = std::env::var("DEEPDIVE_EYES").ok();
    let models: Vec<&str> = named.as_deref().map_or(MODELS.to_vec(), |m| m.split(',').collect());
    let mut last = String::new();
    for model in models {
        // Google's servers are often busy for a moment (503) or ask to slow down (429). Then it is worth asking again.
        let mut r = crate::net::post(HOST, &format!("/v1beta/models/{model}:generateContent?key={safe}"), &body);
        for wait in [700u64, 1500, 3000] {
            if !r.as_ref().is_err_and(|e| ["status 503", "status 429", "status 500"].contains(&e.as_str())) { break }
            std::thread::sleep(std::time::Duration::from_millis(wait));
            r = crate::net::post(HOST, &format!("/v1beta/models/{model}:generateContent?key={safe}"), &body);
        }
        let r = match r { Ok(r) => r, Err(e) => { last = e.replace(&key, "…"); crate::watch::log(&format!("point {model} failed: {last}")); continue } };
        let first = |j: &J| match j { J::Arr(a) => a.first().cloned(), _ => None };
        let text = J::parse(&r).ok().and_then(|j| first(j.get("candidates")?)).and_then(|c| first(c.get("content")?.get("parts")?)).and_then(|p| Some(p.get("text")?.str()?.to_string())).unwrap_or_default();
        crate::watch::log(&format!("point {model} {}", text.split_whitespace().collect::<String>()));
        if let Some(p) = read(&text, what) { return Ok(p) }
        last = "the answer was not understood".into();
    }
    Err(format!("the things could not be looked for ({last})"))
}

/// Width and height of a JPEG picture, from its frame header.
fn size(j: &[u8]) -> Option<(f64, f64)> {
    let mut i = 2;
    while i + 9 < j.len() {
        if j[i] != 0xFF { return None }
        let (m, len) = (j[i + 1], (j[i + 2] as usize) << 8 | j[i + 3] as usize);
        if (0xC0..=0xC2).contains(&m) { return Some((((j[i + 7] as u32) << 8 | j[i + 8] as u32) as f64, ((j[i + 5] as u32) << 8 | j[i + 6] as u32) as f64)) }
        i += 2 + len;
    }
    None
}

/// A fresh Claude Code that waits for one picture.
fn helper() -> R<std::process::Child> {
    use std::{os::windows::process::CommandExt, process::Stdio};
    crate::agent::command()?
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence", "--setting-sources", "", "--tools", "", "--strict-mcp-config"])
        .args(["--model", "sonnet", "--effort", "low", "--system-prompt", "You find things in screenshots and answer with JSON only."])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())
}
static WARM: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);
/// Starts the helper ahead of time. It costs nothing while it waits.
pub fn warm() {
    if std::env::var_os("DEEPDIVE_EYES").is_some() { return }
    let mut w = WARM.lock().unwrap();
    if w.is_none() { *w = helper().ok(); }
}
/// Ends the waiting helper, so that nothing is left behind.
pub fn cool() { if let Some(mut c) = WARM.lock().unwrap().take() { let _ = c.kill(); let _ = c.wait(); } }

/// One question to Claude Code with the picture, without tools. It answers in pixels of the picture, which it reads off best.
fn claude(jpeg: &[u8], what: &[String]) -> R<Vec<Option<(i32, i32)>>> {
    use std::io::{BufRead, BufReader, Write};
    let (w, h) = size(jpeg).ok_or("the picture has no size")?;
    let lines: String = what.iter().enumerate().map(|(i, w)| format!("{}. {w}\n", i + 1)).collect();
    let ask = format!("This is a screenshot, {w} by {h} pixels. Find each thing of the numbered lines below in it and give the pixel coordinates of its middle. Look closely: read labels letter by letter, and for a place on a scale read the numbers of the scale. For a thing that is named by its count, such as the third from the left in row 4, first find that row, then count its things one by one from the named edge. Answer with JSON only, no other words: a list with one entry per line in the same order, each [x,y], or null if the thing is not in the screenshot.\n{lines}");
    let msg = format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"image","source":{{"type":"base64","media_type":"image/jpeg","data":"{}"}}}},{{"type":"text","text":{}}}]}},"parent_tool_use_id":null}}"#, b64(jpeg), quote(&ask));
    let mut child = match WARM.lock().unwrap().take() { Some(c) => c, None => helper()? };
    // The next one starts now, so that its start-up is over when it is needed.
    std::thread::spawn(warm);
    let (mut input, out) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?);
    writeln!(input, "{msg}").and_then(|_| input.flush()).map_err(|e| e.to_string())?;
    let mut text = None;
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        let Ok(m) = J::parse(&line) else { continue };
        if m.get("type").and_then(J::str) == Some("result") {
            if m.get("is_error") != Some(&J::Bool(true)) { text = m.get("result").and_then(J::str).map(str::to_string); }
            break
        }
    }
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    let text = text.ok_or("Claude Code gave no answer")?;
    crate::watch::log(&format!("point claude {}", text.split_whitespace().collect::<String>()));
    let (a, b) = (text.find('[').ok_or("no list")?, text.rfind(']').ok_or("no list")?);
    let J::Arr(list) = J::parse(&text[a..=b])? else { return Err("no list".into()) };
    if list.len() != what.len() { return Err("the answer has the wrong length".into()) }
    let (vw, vh) = crate::eye::view();
    Ok(list.iter().map(|e| match e { J::Arr(p) => match (p.first(), p.get(1)) { (Some(J::Num(x)), Some(J::Num(y))) if *x >= 0.0 && *x <= w && *y >= 0.0 && *y <= h => Some(((x * vw as f64 / w) as i32, (y * vh as f64 / h) as i32)), _ => None }, _ => None }).collect())
}

/// The square a line names, if it names exactly one: file and rank counted from 0.
fn square(w: &str) -> Option<(i32, i32)> {
    let mut found = None;
    for t in w.split(|c: char| !c.is_ascii_alphanumeric()) {
        let b = t.as_bytes();
        if b.len() == 2 && (b'a'..=b'h').contains(&b[0].to_ascii_lowercase()) && (b'1'..=b'8').contains(&b[1]) {
            if found.is_some() { return None }
            found = Some(((b[0].to_ascii_lowercase() - b'a') as i32, (b[1] - b'1') as i32));
        }
    }
    found
}

fn read(text: &str, what: &[String]) -> Option<Vec<Option<(i32, i32)>>> {
    let J::Arr(a) = J::parse(text.trim()).ok()? else { return None };
    let num = |j: Option<&J>| match j { Some(J::Num(v)) if (0.0..=1000.0).contains(v) => Some(*v), _ => None };
    // The board, measured once: its squares are then worked out, which is exact where pointing at each one is not.
    let board = a.iter().find_map(|e| match e.get("board") {
        Some(J::Arr(b)) => { let (t, l, bo, r) = (num(b.first())?, num(b.get(1))?, num(b.get(2))?, num(b.get(3))?); if bo - t < 80.0 || r - l < 40.0 { return None } Some((t, l, bo, r, e.get("a1").and_then(J::str).is_some_and(|c| c.contains("top")))) }
        _ => None,
    });
    let a: Vec<&J> = a.iter().filter(|e| e.get("board").is_none()).collect();
    if a.len() != what.len() { return None }
    Some(a.iter().zip(what).map(|(e, w)| {
        if let (Some((t, l, b, r, turned)), Some((f, k))) = (board, square(w)) {
            let (col, row) = if turned { (7 - f, k) } else { (f, 7 - k) };
            return Some(((l + (r - l) * (col as f64 + 0.5) / 8.0).round() as i32, (t + (b - t) * (row as f64 + 0.5) / 8.0).round() as i32))
        }
        match e.get("point") { Some(J::Arr(p)) => Some((num(p.get(1))? as i32, num(p.first())? as i32)), _ => None }
    }).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_points() {
        let w = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(super::read(r#"[{"point":[654,446]},{"point":null}]"#, &w(&["the button", "x"])), Some(vec![Some((446, 654)), None]));
        assert_eq!(super::read(r#"[{"point":[654,446]}]"#, &w(&["a", "b"])), None);
        // A board from 100 to 900 both ways: a1 is the lower left square, and the upper right one when the board is turned.
        assert_eq!(super::read(r#"[{"point":[1,1]},{"board":[100,100,900,900],"a1":"bottom-left"}]"#, &w(&["the chess square a1"])), Some(vec![Some((150, 850))]));
        assert_eq!(super::read(r#"[{"point":[1,1]},{"board":[100,100,900,900],"a1":"top-right"}]"#, &w(&["the chess square a1"])), Some(vec![Some((850, 150))]));
        assert_eq!(super::square("the piece on e2 or e4"), None);
    }
}
