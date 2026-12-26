//! Talking with Claude: listens to the microphone, turns speech into text on this PC, and speaks answers.
use crate::{asr::Asr, ffi::*, gfx::release, win::*, R};
use std::{collections::VecDeque, ffi::CString, mem::transmute, path::PathBuf, ptr::{null, null_mut}, sync::{atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, mpsc, Mutex, OnceLock}, thread, time::{Duration, Instant}};

pub enum Heard { Partial(String), Final(String), Stop, Broken(String) }

const RATE: usize = 16_000;
/// The speech detector works on pieces of 32 ms.
const PIECE: usize = 512;
const PIECE_MS: u64 = 32;

pub fn folder() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_speech"))).unwrap_or("deepdive_speech".into()) }
pub fn installed() -> bool { ["sherpa-onnx-c-api.dll", "onnxruntime.dll", "model.int8.onnx", "tokens.txt", "silero_vad.onnx"].iter().all(|f| folder().join(f).is_file()) }

// ---- hearing: sherpa-onnx finds speech, the model in asr.rs reads it ----

#[link(name = "kernel32")]
extern "system" { fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H; }

/// Loaded once, because reading the model takes a moment.
static EARS: OnceLock<R<Ears>> = OnceLock::new();
unsafe impl Send for Ears {}
unsafe impl Sync for Ears {}

struct Lib(H);
impl Lib {
    unsafe fn get<T: Copy>(&self, name: &str) -> R<T> {
        let p = GetProcAddress(self.0, CString::new(name).unwrap_or_default().as_ptr() as *const u8);
        if p.is_null() { return Err(format!("In der Spracherkennung fehlt etwas: {name}")) }
        Ok(*(&p as *const H as *const T))
    }
}

/// A C structure filled by offsets. Everything not set stays zero, which means "default".
#[repr(C, align(8))]
struct Raw([u8; 4096]);
impl Raw {
    fn put(&mut self, at: usize, d: &[u8]) { self.0[at..at + d.len()].copy_from_slice(d); }
    fn int(&mut self, at: usize, v: i32) { self.put(at, &v.to_ne_bytes()) }
    fn num(&mut self, at: usize, v: f32) { self.put(at, &v.to_ne_bytes()) }
    fn text(&mut self, at: usize, v: &CString) { self.put(at, &(v.as_ptr() as usize).to_ne_bytes()) }
}

pub struct Ears {
    asr: Asr, vad: H, loud: std::cell::Cell<f32>,
    vad_in: extern "C" fn(H, *const f32, i32), vad_on: extern "C" fn(H) -> i32, vad_clear: extern "C" fn(H),
}

impl Ears {
    pub fn load(dir: &std::path::Path) -> R<Ears> {
        let path = |f: &str| CString::new(dir.join(f).to_string_lossy().to_string()).map_err(|e| e.to_string());
        let (vad, cpu) = (path("silero_vad.onnx")?, CString::new("cpu").unwrap_or_default());
        unsafe {
            // Take the needed libraries only from this folder and from Windows itself.
            let open = |f: &str| LoadLibraryExW(wide(&dir.join(f).to_string_lossy()).as_ptr(), null_mut(), 0x100 | 0x800);
            let (ort, l) = (open("onnxruntime.dll"), Lib(open("sherpa-onnx-c-api.dll")));
            if ort.is_null() || l.0.is_null() { return Err("Die Spracherkennung lässt sich nicht laden.".into()) }
            // SherpaOnnxVadModelConfig
            let mut v = Raw([0; 4096]);
            v.text(0, &vad);
            v.num(8, 0.35);
            v.num(12, 0.1); // silence that ends speech
            v.num(16, 0.05); // shortest speech, so that a quick "Stopp" counts
            v.int(20, PIECE as i32);
            v.num(24, 30.0);
            v.int(32, RATE as i32);
            v.int(36, 1);
            v.text(40, &cpu);
            let vad = l.get::<extern "C" fn(*const Raw, f32) -> H>("SherpaOnnxCreateVoiceActivityDetector")?(&v, 40.0);
            if vad.is_null() { return Err("Das Sprachmodell lässt sich nicht laden.".into()) }
            Ok(Ears {
                asr: Asr::load(dir, ort)?, vad, loud: std::cell::Cell::new(0.05),
                vad_in: l.get("SherpaOnnxVoiceActivityDetectorAcceptWaveform")?, vad_on: l.get("SherpaOnnxVoiceActivityDetectorDetected")?, vad_clear: l.get("SherpaOnnxVoiceActivityDetectorClear")?,
            })
        }
    }
    /// The text, and whether it is a call to stop.
    pub fn read(&self, s: &[f32]) -> (String, bool) { self.asr.read(s).unwrap_or_default() }
    /// Quiet microphones are raised for the speech detector, which otherwise misses them.
    fn speech(&self, s: &[f32]) -> bool {
        let peak = s.iter().fold(0f32, |m, v| m.max(v.abs()));
        self.loud.set((self.loud.get() * 0.997).max(peak));
        let gain = (0.3 / self.loud.get().max(0.001)).clamp(1.0, 10.0);
        let s: Vec<f32> = s.iter().map(|v| v * gain).collect();
        (self.vad_in)(self.vad, s.as_ptr(), s.len() as i32);
        (self.vad_on)(self.vad) != 0
    }
}

fn words(s: &str) -> Vec<String> { s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect() }
/// True if the microphone probably only heard Deepdive's own voice.
fn echo(heard: &str, said: &str) -> bool {
    let (h, s) = (words(heard), words(said));
    !h.is_empty() && h.iter().filter(|w| s.contains(w)).count() * 10 >= h.len() * 6
}
/// A call to stop, also when the model misheard it. "Stopp" is often read as "Stock", and "Claude" as "Klod" or "Blut".
pub fn wants_stop(t: &str) -> bool {
    let w = words(t);
    let stop = |w: &String| matches!(w.as_str(), "stopp" | "stoppp" | "stop" | "stopf" | "stoppt" | "stob" | "stobb" | "stock" | "sto" | "stopps" | "schtopp" | "ststop" | "ststo" | "halt");
    let name = |w: &String| w.len() < 9 && (["kl", "cl", "gl"].iter().any(|s| w.starts_with(s)) || matches!(w.as_str(), "blut" | "flut" | "flug"));
    match w.as_slice() {
        [] => false,
        [a, b] if (a.starts_with("hör") || a.starts_with("höh")) && b == "auf" => true,
        [a, b] if name(a) && (stop(b) || b == "opp") => true,
        w => w.len() < 5 && w.iter().all(stop),
    }
}
/// "Okay" comes out in many spellings, such as "Okür" or "Opi". Alone or before a comma it is always the same word.
fn mend(t: String) -> String {
    let end = t.find([',', '.', '?', '!']).unwrap_or(t.len());
    let w = t[..end].to_lowercase();
    let o = w.strip_prefix('h').unwrap_or(&w);
    let odd = w.chars().count() < 8 && ["ok", "ock", "op", "og", "oq"].iter().any(|s| o.starts_with(s)) && ["y", "i", "ie", "ü", "ür", "ih", "is"].iter().any(|e| o.ends_with(e)) && w != "okay";
    if odd { format!("Okay{}", &t[end..]) } else { t }
}

/// Decides when somebody starts and stops talking. Gets pieces of 32 ms.
pub struct Turn { sound: Vec<f32>, before: VecDeque<f32>, talking: bool, quiet: u64, since_read: u64, text: String, fresh: bool, stopped: bool }
impl Turn {
    pub fn new() -> Turn { Turn { sound: vec![], before: VecDeque::new(), talking: false, quiet: 0, since_read: 0, text: String::new(), fresh: false, stopped: false } }
    pub fn feed(&mut self, ears: &Ears, piece: &[f32], said: &str) -> Option<Heard> {
        let on = ears.speech(piece);
        if !self.talking {
            self.before.extend(piece);
            while self.before.len() > RATE / 2 { self.before.pop_front(); }
            if !on { return None }
            (self.talking, self.quiet, self.since_read, self.fresh) = (true, 0, 0, false);
            self.sound = self.before.drain(..).collect();
            self.text.clear();
            return None
        }
        self.sound.extend(piece);
        self.since_read += PIECE_MS;
        if on { self.quiet = 0; self.fresh = false; } else { self.quiet += PIECE_MS; }
        // Read along while the user talks, and once at the first sign of a pause, so the text is ready early.
        let pause = !on && !self.fresh;
        if pause || (on && self.since_read >= 480) {
            let stop;
            (self.text, stop) = ears.read(&self.sound);
            self.text = mend(std::mem::take(&mut self.text));
            (self.since_read, self.fresh) = (0, pause);
            // A stop counts even if Deepdive just said the same word. One stop too many does no harm.
            if stop || wants_stop(&self.text) { self.reset(ears); self.before.clear(); self.stopped = true; return Some(Heard::Stop) }
            if !pause && !words(&self.text).is_empty() && !echo(&self.text, said) { return Some(Heard::Partial(self.text.clone())) }
        }
        // A finished sentence needs a shorter pause than an open one. Both are short, because Claude also
        // accepts the rest as a second message while it is already working.
        let enough = match words(&self.text).len() { 0..=2 => 500, _ if self.text.ends_with(['.', '?', '!']) => 200, _ => 400 };
        if self.quiet >= enough || self.sound.len() > RATE * 25 {
            let t = std::mem::take(&mut self.text);
            // The end of a stop that was already obeyed ("Hör" and then "auf") is no new message.
            let rest = self.stopped && matches!(words(&t).join(" ").as_str(), "auf" | "auch" | "sofort" | "jetzt");
            self.reset(ears);
            if !words(&t).is_empty() && !rest && !echo(&t, said) { return Some(Heard::Final(t)) }
        }
        None
    }
    fn reset(&mut self, ears: &Ears) {
        // The next word may have begun already, so its start is kept.
        let tail = self.sound.len().saturating_sub(RATE * 3 / 10);
        let before = self.sound[tail..].iter().copied().collect();
        *self = Turn { before, ..Turn::new() };
        (ears.vad_clear)(ears.vad);
    }
}

// ---- microphone ----

#[repr(C)]
pub struct WaveFormat { pub tag: u16, pub channels: u16, pub rate: u32, pub bytes: u32, pub align: u16, pub bits: u16, pub extra: u16 }
#[repr(C)]
pub struct WaveHdr { pub data: *mut i16, pub len: u32, pub got: u32, pub user: usize, pub flags: u32, pub loops: u32, pub next: usize, pub res: usize }
#[link(name = "winmm")]
extern "system" {
    fn waveInOpen(h: *mut H, dev: u32, f: *const WaveFormat, cb: H, inst: usize, flags: u32) -> u32;
    fn waveInPrepareHeader(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveInUnprepareHeader(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveInAddBuffer(h: H, b: *mut WaveHdr, n: u32) -> u32;
    fn waveInStart(h: H) -> u32;
    fn waveInReset(h: H) -> u32;
    fn waveInClose(h: H) -> u32;
}

/// Listens until it is dropped.
pub struct Listener { end: mpsc::Sender<()>, pub mute: &'static AtomicBool }
/// How loud the microphone is right now, 0 to 100.
pub static LEVEL: AtomicU64 = AtomicU64::new(0);
/// How loud Gemini is right now, times 10000.
pub static PLAYING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Whether Gemini may be heard.
pub static ALOUD: AtomicBool = AtomicBool::new(false);
/// Gets every piece of sound, and None at the end or when muted.
pub type Tap = Box<dyn FnMut(Option<&[f32]>) + Send>;
static MUTE: AtomicBool = AtomicBool::new(false);

impl Listener {
    pub fn start(tell: impl Fn(Heard) + Send + 'static, tap: Option<Tap>) -> Listener {
        let (end, stop) = mpsc::channel();
        MUTE.store(false, SeqCst);
        thread::spawn(move || if let Err(e) = listen(&stop, &tell, tap) { tell(Heard::Broken(e)) });
        Listener { end, mute: &MUTE }
    }
}
impl Drop for Listener { fn drop(&mut self) { let _ = self.end.send(()); } }

fn listen(stop: &mpsc::Receiver<()>, tell: &dyn Fn(Heard), mut tap: Option<Tap>) -> R<()> {
    // With a tap the speech model is only there to hear "Stopp" on this PC, so it may be missing, and nobody waits for it.
    let ears = if tap.is_none() { Some(EARS.get_or_init(|| Ears::load(&folder())).as_ref().map_err(String::clone)?) } else { thread::spawn(|| if installed() { EARS.get_or_init(|| Ears::load(&folder())); }); None };
    let (mut peak, mut was_mute) = (0.05f32, false);
    let mut turn = Turn::new();
    unsafe {
        let f = WaveFormat { tag: 1, channels: 1, rate: RATE as u32, bytes: RATE as u32 * 2, align: 2, bits: 16, extra: 0 };
        let ready = CreateEventW(null(), 0, 0, null());
        let mut h = null_mut();
        if waveInOpen(&mut h, u32::MAX, &f, ready, 0, 0x50000) != 0 { return Err("Kein Mikrofon gefunden, oder Windows erlaubt den Zugriff nicht (Einstellungen, Datenschutz, Mikrofon).".into()) }
        let n = size_of::<WaveHdr>() as u32;
        let mut mem = vec![[0i16; PIECE]; 40];
        let mut bufs: Vec<WaveHdr> = mem.iter_mut().map(|m| WaveHdr { data: m.as_mut_ptr(), len: PIECE as u32 * 2, got: 0, user: 0, flags: 0, loops: 0, next: 0, res: 0 }).collect();
        for b in bufs.iter_mut() { waveInPrepareHeader(h, b, n); waveInAddBuffer(h, b, n); }
        waveInStart(h);
        let mut at = 0;
        while stop.try_recv() == Err(mpsc::TryRecvError::Empty) {
            WaitForSingleObject(ready, 200);
            while std::ptr::read_volatile(&bufs[at].flags) & 1 != 0 {
                let piece: Vec<f32> = std::slice::from_raw_parts(bufs[at].data, bufs[at].got as usize / 2).iter().map(|s| *s as f32 / 32768.0).collect();
                bufs[at].flags &= !1;
                waveInAddBuffer(h, &mut bufs[at], n);
                at = (at + 1) % bufs.len();
                let ears = ears.or_else(|| EARS.get().and_then(|e| e.as_ref().ok()));
                peak = (peak * 0.997).max(piece.iter().fold(0f32, |m, v| m.max(v.abs())));
                let loud = (piece.iter().map(|v| v * v).sum::<f32>() / PIECE as f32).sqrt();
                LEVEL.store(if MUTE.load(SeqCst) { 0 } else { ((loud / peak.max(0.02)) * 250.0).min(100.0) as u64 }, SeqCst);
                let mute = MUTE.load(SeqCst);
                if let Some(t) = &mut tap { if !mute { t(Some(&piece)) } else if !was_mute { t(None) } }
                was_mute = mute;
                let Some(ears) = ears else { continue };
                if mute { if turn.talking { turn.reset(ears) } continue }
                if piece.len() == PIECE { if let Some(e) = turn.feed(ears, &piece, &recent()) { tell(e) } }
            }
        }
        if let Some(t) = &mut tap { t(None) }
        waveInReset(h);
        for b in bufs.iter_mut() { waveInUnprepareHeader(h, b, n); }
        waveInClose(h);
        CloseHandle(ready);
    }
    Ok(())
}

// ---- voice ----

static SAID: Mutex<(String, Option<Instant>)> = Mutex::new((String::new(), None));
static QUIET: AtomicU64 = AtomicU64::new(0);
pub static TALKING: AtomicBool = AtomicBool::new(false);

/// What Deepdive said in the last moments, to tell its own voice from the user's.
fn recent() -> String {
    let s = SAID.lock().unwrap();
    if TALKING.load(SeqCst) || s.1.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) { s.0.clone() } else { String::new() }
}

/// Speaks with the voices built into Windows. Sentences queue up; `hush` ends all of them at once.
pub struct Mouth(mpsc::Sender<(u64, String)>);
impl Mouth {
    pub fn new() -> Mouth {
        let (tx, rx) = mpsc::channel::<(u64, String)>();
        thread::spawn(move || unsafe {
            CoInitializeEx(null_mut(), 0);
            let Some(v) = sapi() else { return };
            let vt = *(v as *const *const usize);
            let speak = transmute::<usize, extern "system" fn(H, *const u16, u32, *mut u32) -> i32>(*vt.add(20));
            let done = transmute::<usize, extern "system" fn(H, u32) -> i32>(*vt.add(32));
            for (turn, t) in rx {
                if turn != QUIET.load(SeqCst) { continue }
                { let mut s = SAID.lock().unwrap(); if !TALKING.load(SeqCst) { s.0.clear(); } s.0 += " "; s.0 += &t; }
                TALKING.store(true, SeqCst);
                speak(v, wide(&t).as_ptr(), 1 | 16, null_mut());
                while done(v, 30) == 1 { if turn != QUIET.load(SeqCst) { speak(v, null(), 1 | 2, null_mut()); break } }
                SAID.lock().unwrap().1 = Some(Instant::now());
                TALKING.store(false, SeqCst);
            }
            release(v);
        });
        Mouth(tx)
    }
    pub fn say(&self, t: &str) { if t.chars().any(char::is_alphanumeric) { let _ = self.0.send((QUIET.load(SeqCst), t.into())); } }
    pub fn hush(&self) { QUIET.fetch_add(1, SeqCst); }
}

/// The Windows voice. With the German menu a natural German one, if there is one; otherwise the voice Windows is set to.
unsafe fn sapi() -> Option<H> {
    let (clsid, iid) = (Guid(0x96749377, 0x3391, 0x11D2, [0x9E, 0xE3, 0, 0xC0, 0x4F, 0x79, 0x73, 0x96]), Guid(0x6C44DF74, 0x72B9, 0x4992, [0xA1, 0xEC, 0xEF, 0x99, 0x6E, 0x04, 0x22, 0xD4]));
    let (tclsid, tiid) = (Guid(0xEF411752, 0x3736, 0x4CB4, [0x9C, 0x8C, 0x8E, 0xF4, 0xCC, 0xB5, 0x8E, 0xFE]), Guid(0x14056589, 0xE16C, 0x11D2, [0xBB, 0x90, 0, 0xC0, 0x4F, 0x8E, 0xE6, 0xC0]));
    let mut v = null_mut();
    if CoCreateInstance(&clsid, null_mut(), 23, &iid, &mut v) != 0 || v.is_null() { return None }
    let vt = *(v as *const *const usize);
    for name in if crate::lang::now() == 0 { &["deCH_Karsten", "deDE_KatjaM", "deDE_StefanM", "deDE_HeddaM"][..] } else { &[] } {
        let mut t = null_mut();
        if CoCreateInstance(&tclsid, null_mut(), 23, &tiid, &mut t) != 0 { break }
        let id = wide(&format!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech_OneCore\\Voices\\Tokens\\MSTTS_V110_{name}"));
        let set_id = transmute::<usize, extern "system" fn(H, *const u16, *const u16, i32) -> i32>(*(*(t as *const *const usize)).add(15));
        let ok = set_id(t, null(), id.as_ptr(), 0) == 0 && transmute::<usize, extern "system" fn(H, H) -> i32>(*vt.add(18))(v, t) == 0;
        release(t);
        if ok { break }
    }
    transmute::<usize, extern "system" fn(H, i32) -> i32>(*vt.add(28))(v, 2); // a bit faster than normal
    Some(v)
}

/// Cuts finished sentences from a growing text, so that speaking can start before Claude is done.
pub fn sentences(rest: &mut String, all: bool) -> Vec<String> {
    let mut out = vec![];
    while let Some(i) = rest.char_indices().zip(rest.chars().skip(1)).find(|((_, a), b)| ['.', '!', '?', ':', '\n'].contains(a) && b.is_whitespace()).map(|((i, a), _)| i + a.len_utf8()) {
        out.push(rest.drain(..i).collect::<String>().trim().to_string());
    }
    if all && !rest.trim().is_empty() { out.push(std::mem::take(rest).trim().to_string()); }
    out.retain(|s| !s.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuts_sentences() {
        let mut s = "Mach ich. Ich öffne 3.5 Dateien! Und".to_string();
        assert_eq!(sentences(&mut s, false), ["Mach ich.", "Ich öffne 3.5 Dateien!"]);
        assert_eq!((s.as_str(), sentences(&mut s.clone(), true)), (" Und", vec!["Und".to_string()]));
    }
    #[test]
    fn knows_its_own_voice() {
        assert!(echo("ich öffne jetzt den", "Ich öffne jetzt den Editor."));
        assert!(!echo("nein nimm die andere Datei", "Ich öffne jetzt den Editor."));
        assert!(wants_stop("Stopp!") && wants_stop("Claude, stop.") && !wants_stop("Stopp die Musik"));
        assert!(wants_stop("Stock.") && wants_stop("Blut, Stopp.") && wants_stop("Höhe auf.") && !wants_stop("Stück") && !wants_stop("Kleiner Baum") && !wants_stop(""));
        for (a, b) in [("Okür", "Okay"), ("Oky, mach weiter.", "Okay, mach weiter."), ("Opi.", "Okay."), ("Oper", "Oper"), ("Optik ist gut", "Optik ist gut"), ("Hobby", "Hobby"), ("", "")] { assert_eq!(mend(a.into()), b); }
    }

    /// Needs the speech model and wav files: DEEPDIVE_WAVS=folder cargo test --release --bin deepdive -- --ignored --nocapture hears
    #[test]
    #[ignore]
    fn hears_german() {
        let ears = Ears::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("deepdive_speech")).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("DEEPDIVE_WAVS").unwrap()).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
        files.sort();
        for f in files {
            let d = std::fs::read(&f).unwrap();
            let at = d.windows(4).position(|w| w == b"data").unwrap() + 8;
            let mut s = vec![0f32; RATE];
            s.extend(d[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0));
            let end = s.iter().rposition(|v| v.abs() > 0.02).unwrap();
            s.extend(vec![0f32; RATE * 2]);
            let (mut turn, mut slow) = (Turn::new(), Duration::ZERO);
            println!("{}", f.file_name().unwrap().to_string_lossy());
            for (i, p) in s.chunks_exact(PIECE).enumerate() {
                let t = Instant::now();
                let e = turn.feed(&ears, p, "");
                slow = slow.max(t.elapsed());
                let ms = ((i + 1) * PIECE) as i64 * 1000 / RATE as i64 - end as i64 * 1000 / RATE as i64;
                match e {
                    Some(Heard::Partial(x)) => println!("   {ms} ms: {x}"),
                    Some(Heard::Final(x)) => println!("   {ms} ms after the last sound, FINAL: {x}"),
                    Some(Heard::Stop) => println!("   {ms} ms after the last sound: STOP"),
                    _ => {}
                }
            }
            println!("   slowest step {} ms", slow.as_millis());
        }
    }

    /// Short words in many voices, speeds and loudnesses. File names: number=word=voice=speed.wav
    #[test]
    #[ignore]
    fn hears_short_words() {
        let Ok(dir) = std::env::var("DEEPDIVE_SHORT") else { return };
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let modes = [("normal", 0.5, 0.001), ("leise", 0.04, 0.0008), ("rauschen", 0.3, 0.012)];
        let all: std::collections::BTreeMap<String, Vec<String>> = thread::scope(|sc| {
            let jobs: Vec<_> = modes.map(|(mode, gain, noise)| { let files = &files; sc.spawn(move || {
                let ears = Ears::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("deepdive_speech")).unwrap();
                let mut all = std::collections::BTreeMap::<String, Vec<String>>::new();
                for f in files {
                    let d = std::fs::read(f).unwrap();
                    let at = d.windows(4).position(|w| w == b"data").unwrap() + 8;
                    let raw = d[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0);
                    let mut seed = 1u32;
                    let mut s = vec![0f32; RATE];
                    s.extend(raw.map(|v| v * gain));
                    s.extend(vec![0f32; RATE * 3 / 2]);
                    for v in &mut s { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); *v += (seed as f32 / u32::MAX as f32 - 0.5) * 2.0 * noise; }
                    let mut turn = Turn::new();
                    let mut got = vec![];
                    for p in s.chunks_exact(PIECE) { match turn.feed(&ears, p, "") { Some(Heard::Final(x)) => got.push(x), Some(Heard::Stop) => got.push("STOP".into()), _ => {} } }
                    let name = f.file_name().unwrap().to_string_lossy().to_string();
                    let word = name.splitn(3, '=').take(2).collect::<Vec<_>>().join(" ");
                    all.entry(format!("{word} / {mode}")).or_default().push(if got.is_empty() { "-".into() } else { got.join(" + ") });
                }
                all
            }) }).into_iter().collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        for (k, mut v) in all { v.sort(); let mut c: Vec<(usize, String)> = vec![]; for x in v { match c.last_mut() { Some(l) if l.1 == x => l.0 += 1, _ => c.push((1, x)) } } println!("{k}: {}", c.iter().map(|(n, x)| format!("{n}x {x}")).collect::<Vec<_>>().join(" | ")); }
    }
}
