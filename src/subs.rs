//! Live subtitles: the sound of the PC goes to Google's live translation model, and its text is shown at the bottom of the screen.
use crate::{ffi::*, gemini::{HOST, PATH}, gfx::{release, Dib}, guard, json::{b64, quote, J}, net::Socket, win::*, R};
use std::{mem::transmute, path::PathBuf, ptr::{null, null_mut}, sync::{atomic::{AtomicBool, Ordering::SeqCst}, Arc, Mutex}, thread, time::Duration};

/// Models that look at the screen to find who talks, the first that answers is kept.
const EYES: [&str; 2] = ["gemini-3.5-flash-lite", "gemini-3.6-flash"];
const MODELS: [&str; 2] = ["models/gemini-4-live-translate", "models/gemini-3.5-live-translate-preview"];

fn file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_subtitles.txt"))).unwrap_or("deepdive_subtitles.txt".into()) }
/// The language the user wants subtitles in, if they are switched on.
pub fn wanted() -> Option<String> { std::fs::read_to_string(file()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
pub fn want(lang: &str) -> R<()> {
    let ok = !lang.is_empty() && lang.len() <= 12 && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !ok { return Err("the language must be a code such as de, en or pt-BR".into()) }
    std::fs::write(file(), lang).map_err(|e| format!("cannot switch the subtitles on: {e}"))
}
pub fn end() { let _ = std::fs::remove_file(file()); }

#[derive(Default)]
pub struct Said { pub text: String, pub at: u64, pub error: Option<String>, /// Where the talking person is: middle and lower rim of the face in thousandths of the screen, and when that was seen.
    pub face: Option<(i32, i32, i32, u64)> }
pub struct Subs { pub lang: String, pub said: Arc<Mutex<Said>>, over: Arc<AtomicBool>, win: H, shown: (String, bool), at: Option<(i32, i32)> }

impl Subs {
    pub fn start(key: String, lang: &str) -> Subs {
        let (said, over) = (Arc::new(Mutex::new(Said::default())), Arc::new(AtomicBool::new(false)));
        let (s, o, l) = (said.clone(), over.clone(), lang.to_string());
        let (k2, s2, o2) = (key.clone(), said.clone(), over.clone());
        thread::spawn(move || if let Err(e) = run(&key, &l, &s, &o) { if !o.load(SeqCst) { s.lock().unwrap().error = Some(e.replace(&key, "…")); } });
        thread::spawn(move || find(&k2, &s2, &o2));
        let win = unsafe { CreateWindowExW(0x080800A8, wide("Static").as_ptr(), wide(crate::NAME).as_ptr(), 0x80000000, 0, 0, 10, 10, null_mut(), null_mut(), GetModuleHandleW(null()), null()) };
        Subs { lang: lang.into(), said, over, win, shown: (String::new(), false), at: None }
    }
    /// Draws the last words, and takes them away after a while of silence.
    pub fn show(&mut self) {
        let (text, face) = { let s = self.said.lock().unwrap(); (if guard::now() > s.at + 7000 { String::new() } else { tail(&s.text, 150) }, s.face.filter(|f| guard::now() < f.3 + 9000)) };
        // The text stays where it is while the person only moves a little, so it does not jump about.
        let spot = match (face, self.at) {
            (Some(f), Some(a)) if (f.0 - a.0).abs() < 60 && (f.1 - a.1).abs() < 60 => Some(a),
            (Some(f), _) => Some((f.0, f.1 + f.2)),
            (None, _) => None,
        };
        if text == self.shown.0 && spot == self.at { return }
        self.at = spot;
        self.shown.0 = text.clone();
        if text.is_empty() { if self.shown.1 { unsafe { ShowWindow(self.win, 0) }; self.shown.1 = false; } return }
        let (sw, sh) = screen();
        let k = sh as f32 / 1080.0;
        // Under a person the text is narrower and a bit smaller, so it covers less of the picture.
        let (w, size) = if spot.is_some() { ((sw as f32 * 0.4) as i32, 21.0 * k) } else { ((sw as f32 * 0.62) as i32, 25.0 * k) };
        let Ok(mut probe) = Dib::new(8, 8) else { return };
        let (tw, th) = probe.canvas().text(0, [0.0, 0.0, w as f32 - 44.0 * k, 400.0 * k], size, true, &text);
        let (bw, bh) = ((tw + 46.0 * k) as i32, (th + 26.0 * k) as i32);
        let Ok(mut d) = Dib::new(bw, bh) else { return };
        {
            let c = d.canvas();
            c.clear(0);
            c.fill(0xD0101014, [0.0, 0.0, bw as f32, bh as f32], 14.0 * k);
            c.text(0xFFFFFFFF, [22.0 * k, 12.0 * k, tw + 4.0, th + 4.0], size, true, &text);
        }
        unsafe {
            GdiFlush();
            // Under the person who talks, a head's height below the chin. Without one, at the bottom in the middle.
            let (x, y) = match spot {
                Some((x, y)) => ((x * sw / 1000 - bw / 2).clamp(8, (sw - bw - 8).max(8)), (y * sh / 1000).clamp(8, (sh - bh - 8).max(8))),
                None => ((sw - bw) / 2, (sh as f32 * 0.86) as i32 - bh),
            };
            UpdateLayeredWindow(self.win, null_mut(), &Point { x, y }, &Point { x: bw, y: bh }, d.dc, &Point::default(), 0, &[0, 0, 255, 1], 2);
            ShowWindow(self.win, 8);
            SetWindowPos(self.win, -1, 0, 0, 0, 0, 0x13);
        }
        self.shown.1 = true;
    }
}
impl Drop for Subs { fn drop(&mut self) { self.over.store(true, SeqCst); unsafe { DestroyWindow(self.win) }; } }

/// The end of a long text, from a whole word on.
fn tail(t: &str, n: usize) -> String {
    let t = t.trim();
    let c: Vec<char> = t.chars().collect();
    if c.len() <= n { return t.into() }
    let cut: String = c[c.len() - n..].iter().collect();
    cut.split_once(' ').map_or(cut.clone(), |(_, r)| r.to_string())
}

fn run(key: &str, lang: &str, said: &Arc<Mutex<Said>>, over: &Arc<AtomicBool>) -> R<()> {
    let safe: String = key.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let mut last = String::new();
    for model in MODELS {
        let ws = Arc::new(Socket::open(HOST, 443, &format!("{PATH}{safe}"), true).map_err(|e| format!("Keine Verbindung zu Google für die Untertitel: {e}"))?);
        ws.send(&format!(r#"{{"setup":{{"model":"{model}","generationConfig":{{"responseModalities":["AUDIO"],"translationConfig":{{"targetLanguageCode":{},"echoTargetLanguage":true}}}},"outputAudioTranscription":{{}}}}}}"#, quote(lang)))?;
        let ready = loop {
            match ws.read() {
                Ok(m) => if J::parse(&String::from_utf8_lossy(&m)).is_ok_and(|j| j.get("setupComplete").is_some()) { break true },
                Err((code, why)) => { last = format!("{code} {why}"); break false }
            }
        };
        if !ready { continue }
        crate::watch::log(&format!("subs ready {model}"));
        let (w, o) = (ws.clone(), over.clone());
        let ear = thread::spawn(move || {
            let r = unsafe { hear(&o, &mut |pcm| w.send(&format!(r#"{{"realtimeInput":{{"audio":{{"data":"{}","mimeType":"audio/pcm;rate=16000"}}}}}}"#, b64(pcm))).is_ok()) };
            w.end();
            thread::sleep(Duration::from_millis(300));
            w.kill();
            r
        });
        let r = loop {
            let m = match ws.read() { Ok(m) => m, Err(e) => break e };
            let Ok(j) = J::parse(&String::from_utf8_lossy(&m)) else { continue };
            if let Some(t) = j.get("serverContent").and_then(|c| c.get("outputTranscription")).and_then(|t| t.get("text")).and_then(J::str) {
                let mut s = said.lock().unwrap();
                // After a pause the old sentence is not carried along.
                if guard::now() > s.at + 7000 { s.text.clear(); }
                s.text += t;
                if s.text.len() > 4000 { s.text = tail(&s.text, 400); }
                s.at = guard::now();
            }
        };
        over.store(true, SeqCst);
        if let Ok(Err(e)) = ear.join() { return Err(e) }
        return if r.0 == 1000 || r.0 == 1001 || r.0 == 0 { Ok(()) } else { Err(format!("Die Untertitel sind zu Ende, Google hat die Verbindung beendet: {} {}", r.0, r.1.trim())) }
    }
    Err(format!("Google nimmt die Live-Übersetzung mit diesem Key nicht an: {}", last.trim()))
}

/// Looks at the screen every few seconds while somebody talks, and asks where the talking person is.
fn find(key: &str, said: &Arc<Mutex<Said>>, over: &Arc<AtomicBool>) {
    let safe: String = key.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let (mut model, mut fails) = (0, 0);
    while !over.load(SeqCst) && fails < 4 {
        thread::sleep(Duration::from_millis(400));
        let (at, seen) = { let s = said.lock().unwrap(); (s.at, s.face.map_or(0, |f| f.3)) };
        let now = guard::now();
        if now > at + 3000 || now < seen + 2500 { continue }
        let Some(jpeg) = shot() else { fails += 1; continue };
        let body = format!(r#"{{"contents":[{{"parts":[{{"inlineData":{{"mimeType":"image/jpeg","data":"{}"}}}},{{"text":"This is a screenshot. Somebody is talking right now in a video or a video call on it. Find the face of the person who is talking: with one person visible it is that person, in a call it is the person whose tile is marked as speaking. Answer with JSON only: {{\"box_2d\":[ymin,xmin,ymax,xmax]}} with numbers from 0 to 1000 for that face. If no person is visible, or you cannot tell who is talking, answer {{\"box_2d\":null}}."}}]}}],"generationConfig":{{"responseMimeType":"application/json","temperature":0}}}}"#, b64(&jpeg));
        crate::watch::log("face asks");
        let r = crate::net::post(HOST, &format!("/v1beta/models/{}:generateContent?key={safe}", EYES[model]), &body);
        let Ok(r) = r else {
            let e = r.unwrap_err();
            crate::watch::log(&format!("face {} {e}", EYES[model]));
            fails += 1;
            model = (model + 1) % EYES.len();
            continue
        };
        let first = |j: &J| match j { J::Arr(a) => a.first().cloned(), _ => None };
        let text = J::parse(&r).ok().and_then(|j| first(j.get("candidates")?)).and_then(|c| first(c.get("content")?.get("parts")?)).and_then(|p| Some(p.get("text")?.str()?.to_string())).unwrap_or_default();
        let face = boxed(&text);
        crate::watch::log(&format!("face {face:?}"));
        fails = 0;
        let mut s = said.lock().unwrap();
        s.face = face.map(|b| ((b[1] + b[3]) / 2, b[2], b[2] - b[0], guard::now()));
        drop(s);
        if face.is_none() { thread::sleep(Duration::from_millis(2500)); }
    }
}
/// The four numbers of a box in the model's answer, if it is a sensible one.
fn boxed(t: &str) -> Option<[i32; 4]> {
    let n: Vec<i32> = t.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
    // The "2" of box_2d comes first.
    let n = n.strip_prefix(&[2]).unwrap_or(&n);
    if n.len() != 4 || n.iter().any(|v| *v > 1000) || n[2] <= n[0] || n[3] <= n[1] || n[2] - n[0] > 700 { return None }
    Some([n[0], n[1], n[2], n[3]])
}
/// The screen as a small picture.
fn shot() -> Option<Vec<u8>> {
    let (w, h) = screen();
    let full = crate::eye::grab([0, 0, w, h]).ok()?;
    let (sw, sh) = (1280.min(w), 1280.min(w) * h / w);
    let mut small = Dib::new(sw, sh).ok()?;
    small.paste(&full, [0, 0, w, h], [0, 0, sw, sh]);
    small.jpeg().ok()
}

unsafe fn slot(o: H, i: usize) -> usize { *(*(o as *const *const usize)).add(i) }

/// Listens to what the PC plays, and hands it on as 16 kHz mono in pieces of a tenth of a second.
unsafe fn hear(over: &AtomicBool, send: &mut dyn FnMut(&[u8]) -> bool) -> R<()> {
    CoInitializeEx(null_mut(), 0);
    let no = |what: &str| format!("Der Ton vom PC lässt sich nicht abgreifen: {what}");
    let (mut en, mut dev, mut client, mut cap, mut fmt) = (null_mut(), null_mut(), null_mut(), null_mut(), null_mut::<u8>());
    if CoCreateInstance(&Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]), null_mut(), 23, &Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]), &mut en) != 0 { return Err(no("kein Zugang zu den Geräten")) }
    let r = (|| -> R<()> {
        if transmute::<usize, extern "system" fn(H, u32, u32, *mut H) -> i32>(slot(en, 4))(en, 0, 0, &mut dev) != 0 { return Err(no("kein Lautsprecher gefunden")) }
        let iid = Guid(0x1CB9AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
        if transmute::<usize, extern "system" fn(H, *const Guid, u32, H, *mut H) -> i32>(slot(dev, 3))(dev, &iid, 23, null_mut(), &mut client) != 0 { return Err(no("Gerät antwortet nicht")) }
        if transmute::<usize, extern "system" fn(H, *mut *mut u8) -> i32>(slot(client, 8))(client, &mut fmt) != 0 || fmt.is_null() { return Err(no("unbekanntes Format")) }
        let rd16 = |at: usize| u16::from_le_bytes([*fmt.add(at), *fmt.add(at + 1)]);
        let (tag, chans, rate, bits) = (rd16(0), rd16(2) as usize, u32::from_le_bytes([*fmt.add(4), *fmt.add(5), *fmt.add(6), *fmt.add(7)]) as f64, rd16(14) as usize);
        let float = tag == 3 || tag == 0xFFFE && *fmt.add(24) == 3;
        if chans == 0 || !(float && bits == 32 || !float && bits == 16) { return Err(no("unbekanntes Format")) }
        let hr = transmute::<usize, extern "system" fn(H, u32, u32, i64, i64, *const u8, H) -> i32>(slot(client, 3))(client, 0, 0x20000, 10_000_000, 0, fmt, null_mut());
        if hr != 0 { return Err(no(&format!("Fehler {hr:#x}"))) }
        let iid = Guid(0xC8ADBD64, 0xE71E, 0x48A0, [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17]);
        if transmute::<usize, extern "system" fn(H, *const Guid, *mut H) -> i32>(slot(client, 14))(client, &iid, &mut cap) != 0 { return Err(no("kein Mitschnitt")) }
        transmute::<usize, extern "system" fn(H) -> i32>(slot(client, 10))(client);
        let (step, mut pos, mut sum, mut n) = (rate / 16_000.0, 0f64, 0f32, 0u32);
        let (mut out, mut quiet, mut loud) = (Vec::<u8>::with_capacity(3200), 0u32, false);
        let mut push = |v: f32, out: &mut Vec<u8>, loud: &mut bool| {
            sum += v; n += 1; pos += 1.0;
            if pos >= step { pos -= step; let s = sum / n as f32; sum = 0.0; n = 0; if s.abs() > 0.004 { *loud = true; } out.extend_from_slice(&((s * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()); }
        };
        while !over.load(SeqCst) {
            let mut frames = 0u32;
            transmute::<usize, extern "system" fn(H, *mut u32) -> i32>(slot(cap, 5))(cap, &mut frames);
            if frames == 0 {
                thread::sleep(Duration::from_millis(10));
                // Nothing plays: a little silence now and then keeps the connection, and ends the last sentence.
                quiet += 1;
                if quiet % 10 == 0 && (quiet < 300 || quiet % 300 == 0) { if !send(&[0u8; 3200]) { break } }
                continue
            }
            let (mut data, mut flags) = (null_mut::<u8>(), 0u32);
            if transmute::<usize, extern "system" fn(H, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> i32>(slot(cap, 3))(cap, &mut data, &mut frames, &mut flags, null_mut(), null_mut()) != 0 { break }
            for f in 0..frames as usize {
                let mut v = 0f32;
                if flags & 2 == 0 { for c in 0..chans {
                    let p = data.add((f * chans + c) * bits / 8);
                    v += if float { f32::from_le_bytes([*p, *p.add(1), *p.add(2), *p.add(3)]) } else { i16::from_le_bytes([*p, *p.add(1)]) as f32 / 32768.0 };
                } }
                push(v / chans as f32, &mut out, &mut loud);
                if out.len() >= 3200 {
                    // Long silence is not sent, it would only cost.
                    quiet = if loud { 0 } else { quiet + 10 };
                    if quiet < 300 || quiet % 300 == 0 { if !send(&out) { over.store(true, SeqCst); } }
                    out.clear();
                    loud = false;
                }
            }
            transmute::<usize, extern "system" fn(H, u32) -> i32>(slot(cap, 4))(cap, frames);
        }
        transmute::<usize, extern "system" fn(H) -> i32>(slot(client, 11))(client);
        Ok(())
    })();
    if !fmt.is_null() { CoTaskMemFree(fmt as H); }
    for o in [cap, client, dev, en] { if !o.is_null() { release(o); } }
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_the_end() {
        assert_eq!(super::tail("eins zwei drei vier", 9), "vier");
        assert_eq!(super::tail("kurz", 9), "kurz");
        assert_eq!(super::boxed(r#"{"box_2d":[120, 400, 300, 520]}"#), Some([120, 400, 300, 520]));
        assert_eq!(super::boxed(r#"{"box_2d":null}"#), None);
    }
    /// Run by hand: how long the question about the face takes, with the user's own key. Prints no key.
    #[test]
    #[ignore]
    fn times_the_eyes() {
        let key = crate::net::load_key().expect("no key");
        let jpeg = super::shot().unwrap();
        println!("jpeg {} bytes", jpeg.len());
        for model in ["gemini-3.6-flash", "gemini-3.8-flash", "gemini-3.5-flash-lite"] { for extra in [r#","thinkingConfig":{"thinkingBudget":0}"#, r#","thinkingConfig":{"thinkingLevel":"minimal"}"#, ""] {
            let body = format!(r#"{{"contents":[{{"parts":[{{"inlineData":{{"mimeType":"image/jpeg","data":"{}"}}}},{{"text":"Answer with JSON only: {{\"box_2d\":[ymin,xmin,ymax,xmax]}} (0 to 1000) for the largest face in this screenshot, or {{\"box_2d\":null}}."}}]}}],"generationConfig":{{"responseMimeType":"application/json","temperature":0{extra}}}}}"#, crate::json::b64(&jpeg));
            let t = std::time::Instant::now();
            let r = crate::net::post(super::HOST, &format!("/v1beta/models/{model}:generateContent?key={key}"), &body);
            println!("{model} {extra} -> {} ms {}", t.elapsed().as_millis(), match r { Ok(t) => t.chars().filter(|c| !c.is_whitespace()).take(160).collect::<String>(), Err(e) => e.replace(&key, "") });
        } }
    }
    /// Run by hand: listens to the PC for three seconds.
    #[test]
    #[ignore]
    fn hears_the_pc() {
        let over = std::sync::atomic::AtomicBool::new(false);
        let (mut n, mut loud, t) = (0, 0, std::time::Instant::now());
        let r = unsafe { super::hear(&over, &mut |p| { n += 1; if p.chunks(2).any(|c| i16::from_le_bytes([c[0], c[1]]).abs() > 300) { loud += 1; } t.elapsed().as_secs() < 3 }) };
        println!("pieces {n} loud {loud} {r:?}");
        assert!(r.is_ok() && n > 0);
    }
}
