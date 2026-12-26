//! Speech to text. Runs the model directly, so that short utterances can be scored against known short phrases.
use crate::{ffi::*, R};
use std::{collections::HashMap, ffi::{c_char, CStr}, mem::transmute, path::Path, ptr::{null, null_mut}};

const MELS: usize = 80;
const WIN: usize = 400;
const HOP: usize = 160;
const FFT: usize = 512;

/// Functions of the ONNX Runtime table, by position.
#[derive(Clone, Copy)]
struct Api(*const usize);
macro_rules! api { ($($name:ident $at:literal ($($t:ty),*));* $(;)?) => { impl Api { $(#[allow(non_snake_case)] fn $name(&self) -> extern "system" fn($($t),*) -> H { unsafe { transmute(*self.0.add($at)) } })* } } }
api! {
    message 2 (H);
    env 3 (i32, *const u8, *mut H);
    session 7 (H, *const u16, H, *mut H);
    run 9 (H, H, *const *const u8, *const H, usize, *const *const u8, usize, *mut H);
    options 10 (*mut H);
    threads 24 (H, i32);
    input_name 36 (H, usize, H, *mut *const u8);
    output_name 37 (H, usize, H, *mut *const u8);
    tensor 49 (H, *const u8, usize, *const i64, usize, i32, *mut H);
    data 51 (H, *mut *const f32);
    dims 62 (H, *mut i64, usize);
    shape 65 (H, *mut H);
    cpu 69 (i32, i32, *mut H);
    allocator 78 (*mut H);
    end_status 93 (H);
    end_value 96 (H);
    end_shape 99 (H);
}
impl Api {
    fn ok(&self, status: H) -> R<()> {
        if status.is_null() { return Ok(()) }
        let t = unsafe { CStr::from_ptr(self.message()(status) as *const c_char) }.to_string_lossy().to_string();
        self.end_status()(status);
        Err(t)
    }
}

pub struct Asr { api: Api, session: H, memory: H, inputs: [*const u8; 2], output: *const u8, tokens: Vec<String>, blank: usize, mel: Vec<Vec<(usize, f32)>>, phrases: Vec<Phrase> }

/// Something people often say on its own, with every way to spell it in the pieces of the model.
struct Phrase { text: &'static str, ways: Vec<Vec<usize>>, stop: bool }

const STOPS: &[&str] = &["Stopp", "Stop", "Halt", "Hör auf", "Aufhören", "Stopp stopp", "Stopp, stopp", "Claude stopp", "Claude, stopp", "Claude, stop", "Claude stop", "Deepdive stopp", "Deepdive stopp", "Deep Dive stopp", "Dive stopp", "Deepdive, stopp", "Halt, stopp"];
const SHORT: &[&str] = &["Okay", "Ja", "Nein", "Ja, bitte", "Nein, danke", "Ja, genau", "Ja, mach", "Okay, danke", "Okay, mach", "Weiter", "Mach weiter", "Mach das", "Mach", "Los", "Los geht's", "Hallo", "Hallo Claude", "Hey Claude", "Claude", "Danke", "Genau", "Warte", "Start", "Links", "Rechts", "Geradeaus", "Zurück", "Vorwärts", "Rückwärts", "Hoch", "Runter", "Schneller", "Langsamer", "Springen", "Klar", "Alles klar", "Gut", "Super", "Doch", "Bitte", "Pause", "Fertig", "Nochmal", "Noch mal", "Richtig", "Falsch", "Abbrechen", "Was", "Wie bitte"];

impl Asr {
    pub fn load(dir: &Path, lib: H) -> R<Asr> {
        let tokens: Vec<String> = std::fs::read_to_string(dir.join("tokens.txt")).map_err(|e| e.to_string())?.lines().filter_map(|l| l.rsplit_once(' ')).map(|(t, _)| t.to_string()).collect();
        let blank = tokens.len() - 1;
        unsafe {
            let base = GetProcAddress(lib, c"OrtGetApiBase".as_ptr() as *const u8);
            if base.is_null() { return Err("onnxruntime.dll passt nicht".into()) }
            let base = transmute::<H, extern "system" fn() -> *const extern "system" fn(u32) -> *const usize>(base)();
            let api = Api((*base)(16));
            if api.0.is_null() { return Err("onnxruntime.dll ist zu alt".into()) }
            let (mut env, mut opt, mut session, mut memory, mut alloc) = (null_mut(), null_mut(), null_mut(), null_mut(), null_mut());
            api.ok(api.env()(3, c"deepdive".as_ptr() as *const u8, &mut env))?;
            api.ok(api.options()(&mut opt))?;
            api.ok(api.threads()(opt, 4))?;
            api.ok(api.session()(env, wide(&dir.join("model.int8.onnx").to_string_lossy()).as_ptr(), opt, &mut session))?;
            api.ok(api.cpu()(1, 0, &mut memory))?;
            api.ok(api.allocator()(&mut alloc))?;
            let (mut inputs, mut output) = ([null(); 2], null());
            for (i, n) in inputs.iter_mut().enumerate() { api.ok(api.input_name()(session, i, alloc, n))?; }
            api.ok(api.output_name()(session, 0, alloc, &mut output))?;
            let ids: HashMap<&str, usize> = tokens.iter().enumerate().map(|(i, t)| (t.as_str(), i)).collect();
            let phrases = STOPS.iter().map(|t| (t, true)).chain(SHORT.iter().map(|t| (t, false))).map(|(t, stop)| Phrase { text: t, ways: spell(t, &ids), stop }).collect();
            Ok(Asr { api, session, memory, inputs, output, tokens, blank, mel: filters(), phrases })
        }
    }

    /// Log probabilities of every piece, for each 80 ms of sound.
    pub fn hear(&self, s: &[f32]) -> R<Vec<Vec<f32>>> {
        let (x, frames) = features(s, &self.mel);
        let a = self.api;
        let len = [frames as i64];
        let (mut i0, mut i1, mut out, mut info, mut p) = (null_mut(), null_mut(), null_mut(), null_mut(), null());
        let mut d = [0i64; 3];
        a.ok(a.tensor()(self.memory, x.as_ptr() as *const u8, x.len() * 4, [1, MELS as i64, frames as i64].as_ptr(), 3, 1, &mut i0))?;
        a.ok(a.tensor()(self.memory, len.as_ptr() as *const u8, 8, [1i64].as_ptr(), 1, 7, &mut i1))?;
        let r = a.ok(a.run()(self.session, null_mut(), self.inputs.as_ptr(), [i0, i1].as_ptr(), 2, &self.output, 1, &mut out));
        a.end_value()(i0);
        a.end_value()(i1);
        r?;
        a.ok(a.shape()(out, &mut info))?;
        let r = a.ok(a.dims()(info, d.as_mut_ptr(), 3));
        a.end_shape()(info);
        r?;
        a.ok(a.data()(out, &mut p))?;
        let (t, v) = (d[1] as usize, d[2] as usize);
        let rows = unsafe { std::slice::from_raw_parts(p, t * v) }.chunks_exact(v).map(<[f32]>::to_vec).collect();
        a.end_value()(out);
        Ok(rows)
    }

    /// The most likely text without any other knowledge, and how sure the model is of it.
    fn plain(&self, rows: &[Vec<f32>]) -> (String, Vec<usize>) {
        let (mut ids, mut last) = (vec![], self.blank);
        for r in rows {
            let best = (0..r.len()).max_by(|a, b| r[*a].total_cmp(&r[*b])).unwrap_or(self.blank);
            if best != last && best != self.blank { ids.push(best); }
            last = best;
        }
        let t: String = ids.iter().map(|i| self.tokens[*i].as_str()).collect();
        (t.replace('▁', " ").trim().replace(" ,", ",").replace(" .", ".").replace(" ?", "?"), ids)
    }

    /// The text, and whether it is a call to stop.
    pub fn read(&self, s: &[f32]) -> R<(String, bool)> {
        let rows = self.hear(s)?;
        let (text, ids) = self.plain(&rows);
        if ids.is_empty() || text.split_whitespace().count() > 3 || text.chars().count() > 20 { return Ok((text, false)) }
        let own = forward(&rows, &ids, self.blank);
        let best = self.phrases.iter().map(|p| (p, p.ways.iter().map(|w| forward(&rows, w, self.blank)).fold(f32::NEG_INFINITY, add))).max_by(|a, b| a.1.total_cmp(&b.1));
        #[cfg(test)]
        if std::env::var("DEEPDIVE_SCORES").is_ok() { if let Some((p, v)) = &best { println!("      {text} {own:.1} | {} {v:.1}", p.text); } }
        match best {
            Some((p, v)) if v + if p.stop { 7.0 } else { 6.0 } > own => Ok((p.text.into(), p.stop)),
            _ => Ok((text, false)),
        }
    }
}

fn add(a: f32, b: f32) -> f32 { let (h, l) = if a > b { (a, b) } else { (b, a) }; if l == f32::NEG_INFINITY { h } else { h + (l - h).exp().ln_1p() } }

/// Total log probability that the sound is exactly this row of pieces (the CTC forward sum).
fn forward(rows: &[Vec<f32>], ids: &[usize], blank: usize) -> f32 {
    let n = ids.len() * 2 + 1;
    let id = |i: usize| if i % 2 == 0 { blank } else { ids[i / 2] };
    let mut a = vec![f32::NEG_INFINITY; n];
    for (t, r) in rows.iter().enumerate() {
        let b = a.clone();
        for i in 0..n {
            let mut v = if t == 0 { if i < 2 { 0.0 } else { f32::NEG_INFINITY } } else { b[i] };
            if t > 0 && i > 0 { v = add(v, b[i - 1]); }
            if t > 0 && i > 1 && i % 2 == 1 && id(i) != id(i - 2) { v = add(v, b[i - 2]); }
            a[i] = v + r[id(i)];
        }
    }
    if n > 1 { add(a[n - 1], a[n - 2]) } else { a[0] }
}

/// All ways to cut a phrase into pieces of the model, in both cases of the first letter and with or without a full stop.
fn spell(text: &str, ids: &HashMap<&str, usize>) -> Vec<Vec<usize>> {
    fn go(rest: &str, ids: &HashMap<&str, usize>, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if rest.is_empty() { return out.push(cur.clone()) }
        if out.len() > 60 { return }
        let mut ends: Vec<usize> = rest.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
        ends.reverse(); // long pieces first, they are the usual ones
        for e in ends { if let Some(i) = ids.get(&rest[..e]) { cur.push(*i); go(&rest[e..], ids, cur, out); cur.pop(); } }
    }
    let mut all = vec![];
    let small = text.to_lowercase();
    for t in [text, &small] { for end in ["", "."] {
        let mut out = vec![];
        go(&format!("▁{}{end}", t.replace(' ', "▁")), ids, &mut vec![], &mut out);
        out.sort_by_key(Vec::len);
        out.truncate(12);
        all.extend(out);
    } }
    all.sort();
    all.dedup();
    all
}

fn filters() -> Vec<Vec<(usize, f32)>> {
    // The Slaney scale: straight up to 1000 Hz, then logarithmic.
    let mel = |f: f32| if f < 1000.0 { f * 3.0 / 200.0 } else { 15.0 + (f / 1000.0).ln() * 27.0 / 6.4f32.ln() };
    let hz = |m: f32| if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * ((m - 15.0) * 6.4f32.ln() / 27.0).exp() };
    let edge = |i: usize| hz(mel(8000.0) * i as f32 / (MELS + 1) as f32);
    (0..MELS).map(|m| {
        let (l, c, r) = (edge(m), edge(m + 1), edge(m + 2));
        (0..=FFT / 2).filter_map(|b| {
            let f = b as f32 * 16000.0 / FFT as f32;
            let w = ((f - l) / (c - l)).min((r - f) / (r - c));
            (w > 0.0).then_some((b, w * 2.0 / (r - l)))
        }).collect()
    }).collect()
}

/// Loudness per frequency band and 10 ms, evened out per band, as the model learned it.
fn features(s: &[f32], mel: &[Vec<(usize, f32)>]) -> (Vec<f32>, usize) {
    let frames = (s.len() + HOP / 2) / HOP;
    let mut x = vec![0f32; frames * MELS];
    let hann: Vec<f32> = (0..WIN).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (WIN - 1) as f32).cos()).collect();
    let at = |i: isize| { let n = s.len() as isize; let i = if i < 0 { -i - 1 } else if i >= n { 2 * n - 1 - i } else { i }; s.get(i.max(0) as usize).copied().unwrap_or(0.0) };
    let turn: Vec<(f32, f32)> = (0..FFT / 2).map(|i| (std::f32::consts::TAU * i as f32 / FFT as f32).sin_cos()).collect();
    for f in 0..frames {
        let start = (f * HOP + HOP / 2) as isize - (WIN / 2) as isize;
        let (mut re, mut im) = ([0f32; FFT], [0f32; FFT]);
        for i in 0..WIN {
            let v = at(start + i as isize);
            let b = if i == 0 { v } else { at(start + i as isize - 1) };
            re[(i.reverse_bits() >> (usize::BITS - 9)) & (FFT - 1)] = (v - 0.97 * b) * hann[i];
        }
        let mut n = 2;
        while n <= FFT {
            for k in (0..FFT).step_by(n) { for j in 0..n / 2 {
                let (sn, cs) = turn[j * FFT / n];
                let (a, b) = (k + j, k + j + n / 2);
                let (tr, ti) = (re[b] * cs + im[b] * sn, im[b] * cs - re[b] * sn);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                re[a] += tr;
                im[a] += ti;
            } }
            n *= 2;
        }
        for (m, w) in mel.iter().enumerate() { x[m * frames + f] = w.iter().map(|(b, w)| (re[*b] * re[*b] + im[*b] * im[*b]) * w).sum::<f32>().max(f32::EPSILON).ln(); }
    }
    for band in x.chunks_exact_mut(frames.max(1)) {
        let mean = band.iter().sum::<f32>() / frames as f32;
        let dev = (band.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / frames as f32).sqrt() + 1e-5;
        for v in band { *v = (*v - mean) / dev; }
    }
    (x, frames)
}
