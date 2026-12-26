//! The live picture. A thread films the screen while Claude is active; frames stay in memory only.
use crate::{ffi::*, gfx::Dib, win::*, R};
use std::{collections::VecDeque, ptr::null_mut, sync::{atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, Arc, Condvar, Mutex, Once}, thread, time::{Duration, Instant}};

/// Claude's coordinates refer to a picture of the main screen that is at most this wide.
pub const VIEW_W: i32 = 1280;
const FRAME_MS: u64 = 40;
/// The autopilot gets every frame Windows can deliver.
pub static FAST: AtomicBool = AtomicBool::new(false);
/// Filming stops this long after the last use.
const AWAKE_MS: u64 = 10_000;
pub const SMALL_W: i32 = 640;
const HISTORY: usize = 64;
/// Time between remembered frames, normally and for the autopilot.
const HISTORY_MS: [u64; 2] = [120, 45];

pub struct Frame { pub w: i32, pub h: i32, pub px: Vec<u8>, pub at: Instant }
struct Film { last: Option<Arc<Frame>>, small: Option<Arc<Frame>>, past: VecDeque<Arc<Frame>>, error: Option<String> }
static FILM: Mutex<Film> = Mutex::new(Film { last: None, small: None, past: VecDeque::new(), error: None });
static NEW: Condvar = Condvar::new();
static USED: AtomicU64 = AtomicU64::new(0);

pub fn view() -> (i32, i32) {
    let (w, h) = screen();
    // Gemini thinks in thousandths of the picture.
    if square() { return (1000, 1000) }
    if w <= VIEW_W { (w, h) } else { (VIEW_W, h * VIEW_W / w) }
}
/// Gemini counts thousandths of the picture, each way for itself. A square picture with a black rest made it miss by a lot.
fn square() -> bool { crate::guard::GEMINI.load(SeqCst) && screen().0 >= screen().1 }
/// Turns a box in Claude's coordinates into real pixels.
pub fn real(r: [i32; 4]) -> R<[i32; 4]> {
    let ((sw, sh), (vw, vh)) = (screen(), view());
    let [x, y, w, h] = r;
    if x < 0 || y < 0 || w < 1 || h < 1 || x.saturating_add(w) > vw || y.saturating_add(h) > vh { return Err(format!("the box {x} {y} {w} {h} is outside the picture ({vw}x{vh})")) }
    Ok([x * sw / vw, y * sh / vh, (w * sw / vw).max(1), (h * sh / vh).max(1)])
}

/// Reads a part of the screen right now.
pub fn grab(r: [i32; 4]) -> R<Dib> {
    let d = Dib::new(r[2], r[3])?;
    let ok = unsafe {
        let s = GetDC(null_mut());
        let ok = BitBlt(d.dc, 0, 0, r[2], r[3], s, r[0], r[1], 0x00CC0020);
        ReleaseDC(null_mut(), s);
        ok
    };
    if ok == 0 { return Err("Windows does not show the screen. Is it locked?".into()) }
    let mut d = stage(d, r)?;
    // Private programs never get into a picture, whoever asks for it.
    crate::guard::veil(d.bytes_mut(), r);
    Ok(d)
}
/// For measuring without the real screen: DEEPDIVE_SCENE names a raw picture of the whole screen that is seen instead.
fn stage(mut d: Dib, r: [i32; 4]) -> R<Dib> {
    static SCENE: Mutex<(Option<std::time::SystemTime>, Vec<u8>)> = Mutex::new((None, vec![]));
    let Some(f) = std::env::var_os("DEEPDIVE_SCENE") else { return Ok(d) };
    let (sw, sh) = screen();
    let mut s = SCENE.lock().unwrap();
    let m = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    if m != s.0 || s.1.is_empty() { if let Ok(b) = std::fs::read(&f) { if b.len() == (sw * sh * 4) as usize { *s = (m, b); } } }
    if s.1.is_empty() { return Ok(d) }
    let px = d.bytes_mut();
    for y in 0..r[3] { for x in 0..r[2] {
        let (u, v) = (r[0] + x, r[1] + y);
        if u >= 0 && v >= 0 && u < sw && v < sh { let (i, j) = (((y * r[2] + x) * 4) as usize, ((v * sw + u) * 4) as usize); px[i..i + 4].copy_from_slice(&s.1[j..j + 4]); }
    } }
    Ok(d)
}

fn film() {
    let mut kept = Instant::now() - Duration::from_secs(9);
    loop {
        if unsafe { GetTickCount64() } > USED.load(SeqCst) + AWAKE_MS {
            let mut f = FILM.lock().unwrap();
            (f.last, f.small) = (None, None);
            f.past.clear();
            drop(f);
            thread::park();
            continue;
        }
        let at = Instant::now();
        let (w, h) = screen();
        let shot = grab([0, 0, w, h]);
        let fast = FAST.load(SeqCst);
        let small = shot.as_ref().ok().map(|d| Arc::new(shrink(d.bytes(), w, h, at)));
        let keep = at - kept >= Duration::from_millis(HISTORY_MS[fast as usize]);
        if keep { kept = at; }
        let next = shot.map(|d| Arc::new(Frame { w, h, px: d.bytes().to_vec(), at }));
        let mut f = FILM.lock().unwrap();
        match next { Ok(n) => { f.last = Some(n); f.error = None; } Err(e) => { f.last = None; f.error = Some(e); } }
        f.small = small.clone();
        if let Some(s) = small.filter(|_| keep) { f.past.push_back(s); while f.past.len() > HISTORY { f.past.pop_front(); } }
        drop(f);
        NEW.notify_all();
        thread::sleep(Duration::from_millis(if fast { 1 } else { FRAME_MS }).saturating_sub(at.elapsed()));
    }
}

/// A picture 640 pixels wide, averaged from four points per pixel.
pub fn shrink(px: &[u8], w: i32, h: i32, at: Instant) -> Frame {
    let (sw, sh) = if w <= SMALL_W { (w, h) } else { (SMALL_W, h * SMALL_W / w) };
    let mut out = vec![0u8; (sw * sh * 4) as usize];
    let step = (w / sw / 2) as usize;
    for y in 0..sh {
        let row = (y * h / sh * w) as usize;
        let below = if (y * h / sh) as usize + step < h as usize { step * w as usize } else { 0 };
        for x in 0..sw {
            let (i, o) = ((row + (x * w / sw) as usize) * 4, ((y * sw + x) * 4) as usize);
            for c in 0..3 {
                out[o + c] = ((px[i + c] as u32 + px[i + step * 4 + c] as u32 + px[i + below * 4 + c] as u32 + px[i + (below + step) * 4 + c] as u32) / 4) as u8;
            }
        }
    }
    Frame { w: sw, h: sh, px: out, at }
}

/// The small version of the first frame taken after `t`.
pub fn small_since(t: Instant) -> R<Arc<Frame>> {
    since(t)?;
    FILM.lock().unwrap().small.clone().ok_or("no picture from the screen".into())
}
/// Remembered small frames that are newer than `t`.
pub fn past_since(t: Instant) -> Vec<Arc<Frame>> { FILM.lock().unwrap().past.iter().filter(|f| f.at > t).cloned().collect() }

/// Keeps the camera running for a while.
pub fn wake() {
    static START: Once = Once::new();
    static T: Mutex<Option<thread::Thread>> = Mutex::new(None);
    USED.store(unsafe { GetTickCount64() }, SeqCst);
    START.call_once(|| { *T.lock().unwrap() = Some(thread::spawn(film).thread().clone()); });
    if let Some(t) = &*T.lock().unwrap() { t.unpark() }
}

/// The first frame that was taken after `t`.
pub fn since(t: Instant) -> R<Arc<Frame>> {
    wake();
    let end = Instant::now() + Duration::from_secs(3);
    let mut f = FILM.lock().unwrap();
    loop {
        if let Some(x) = &f.last { if x.at >= t { return Ok(x.clone()) } }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(f.error.clone().unwrap_or("no picture from the screen".into())) }
        f = NEW.wait_timeout(f, left).unwrap().0;
    }
}

/// Share of pixels that differ clearly inside a box, from 0 to 1.
pub fn diff(a: &[u8], b: &[u8], w: i32, r: [i32; 4]) -> f32 {
    let step = if r[2] * r[3] > 40_000 { 4 } else { 1 };
    let (mut n, mut d) = (0u32, 0u32);
    for y in (r[1]..r[1] + r[3]).step_by(step) {
        for x in (r[0]..r[0] + r[2]).step_by(step) {
            let i = ((y * w + x) * 4) as usize;
            let s: i32 = (0..3).map(|k| (a[i + k] as i32 - b[i + k] as i32).abs()).sum();
            n += 1;
            d += (s > 40) as u32;
        }
    }
    d as f32 / n.max(1) as f32
}

/// Waits until the screen (or a real-pixel box) changes, or stands still for 160 ms. False means time ran out.
pub fn watch(part: Option<[i32; 4]>, change: bool, ms: u64, check: &dyn Fn() -> R<()>) -> R<bool> {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut base = since(Instant::now())?;
    let r = part.unwrap_or([0, 0, base.w, base.h]);
    loop {
        check()?;
        if Instant::now() > end { return Ok(false) }
        let f = since(base.at.max(Instant::now() - Duration::from_millis(FRAME_MS)) + Duration::from_micros(1))?;
        if (f.w, f.h) != (base.w, base.h) { return Err("the screen size changed".into()) }
        let moved = diff(&f.px, &base.px, f.w, r) > if change { 0.01 } else { 0.002 };
        if change && moved { return Ok(true) }
        if !change {
            if moved { base = f } else if f.at - base.at >= Duration::from_millis(160) { return Ok(true) }
        }
    }
}

fn dib(f: &Frame) -> R<Dib> {
    let mut d = Dib::new(f.w, f.h)?;
    d.bytes_mut().copy_from_slice(&f.px);
    Ok(d)
}

/// A JPEG for Claude. A box in Claude's coordinates is returned in full detail.
pub fn picture(f: &Frame, part: Option<[i32; 4]>) -> R<Vec<u8>> {
    let (from, (w, h)) = match part {
        None if square() => ([0, 0, f.w, f.h], (VIEW_W, f.h * VIEW_W / f.w)),
        None => ([0, 0, f.w, f.h], view()),
        Some(r) => { let r = real(r)?; let k = (VIEW_W / r[2]).min(900 / r[3]).clamp(1, 3); (r, (r[2] * k, r[3] * k)) }
    };
    // Gemini counts thousandths along both sides, so its pictures are square: the rest stays black.
    let mut out = Dib::new(w, h)?;
    out.paste(&dib(f)?, from, [0, 0, w, h]);
    out.jpeg()
}

/// The last moments as one picture with a time on each small image.
pub fn strip(ms: u64) -> R<Vec<u8>> {
    since(Instant::now())?;
    let now = Instant::now();
    let all: Vec<_> = FILM.lock().unwrap().past.iter().filter(|f| now - f.at <= Duration::from_millis(ms)).cloned().collect();
    if all.is_empty() { return Err("nothing was filmed yet, try again".into()) }
    let n = all.len().min(9);
    let pick: Vec<_> = (0..n).map(|i| all[if n == 1 { 0 } else { i * (all.len() - 1) / (n - 1) }].clone()).collect();
    let cols = if n > 4 { 3 } else { 2.min(n as i32) };
    let (tw, th) = (1440 / cols.max(2), 1440 / cols.max(2) * pick[0].h / pick[0].w);
    let mut out = Dib::new(tw * cols, th * ((n as i32 + cols - 1) / cols))?;
    for (i, f) in pick.iter().enumerate() {
        out.paste(&dib(f)?, [0, 0, f.w, f.h], [i as i32 % cols * tw, i as i32 / cols * th, tw, th]);
    }
    let c = out.canvas();
    for (i, f) in pick.iter().enumerate() {
        let (x, y) = ((i as i32 % cols * tw) as f32, (i as i32 / cols * th) as f32);
        c.fill(0xE0101820, [x + 6.0, y + 6.0, 82.0, 26.0], 6.0);
        c.text(0xFFFFFFFF, [x + 10.0, y + 8.0, 90.0, 26.0], 16.0, true, &format!("-{:.2} s", (now - f.at).as_secs_f32()));
    }
    drop(c);
    out.jpeg()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn differences() {
        let (a, mut b) = (vec![0u8; 400], vec![0u8; 400]);
        b[0] = 200;
        assert_eq!(diff(&a, &b, 10, [0, 0, 10, 10]), 0.01);
        assert_eq!(diff(&a, &b, 10, [5, 5, 5, 5]), 0.0);
    }
    #[test]
    fn jpeg_in_memory() {
        let j = Dib::new(64, 32).unwrap().jpeg().unwrap();
        assert!(j.starts_with(&[0xFF, 0xD8]) && j.ends_with(&[0xFF, 0xD9]));
    }
}
