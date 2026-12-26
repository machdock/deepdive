//! Parses and plays input scripts. Input goes out only while the game is in front.
use crate::{ffi::*, R};
use std::{mem::size_of, thread::sleep, time::{Duration, Instant}};

#[derive(Debug, PartialEq, Clone)]
pub enum Act {
    Key(Vec<u16>, u64), Down(u16), Up(u16), Text(String), Move(i32, i32),
    Click(i32, i32, Btn, u64), Hold(Btn, u64), Drag(i32, i32, i32, i32, u64),
    Look(i32, i32), Scroll(i32), Wait(u64),
    Settle(u64), Change([i32; 4], u64),
}

/// What a script is played on. It decides whether input may still go out.
pub trait Target {
    /// Called before every single input event.
    fn check(&self) -> R<()>;
    /// Called before a key goes down, and while one is held.
    fn typing(&self) -> R<()> { Ok(()) }
    /// Called before a mouse button goes down or the wheel turns where the pointer is.
    fn press(&self) -> R<()> { Ok(()) }
    fn to_screen(&self, x: i32, y: i32) -> R<(i32, i32)>;
    /// How long the pointer takes to fly to a far place, so that a person can follow it. 0 jumps.
    fn glide(&self) -> u64 { 0 }
    /// Flies the pointer from one screen pixel to another in a way a person likes to watch. False if this target does not do that.
    fn fly(&self, _from: (i32, i32), _to: (i32, i32), _check: &dyn Fn() -> R<()>) -> R<bool> { Ok(false) }
    /// Waits until the picture (or a part of it) is still (false) or changes (true).
    fn watch(&self, _part: Option<[i32; 4]>, _change: bool, _ms: u64) -> R<()> { Err("this program cannot watch the picture".into()) }
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Btn { Left, Right, Middle }

pub const HELP: &str = "Actions, separated by ';' or a new line:
  key NAME[+NAME..] [ms] [xN] press keys together, e.g. key ctrl+s, key w 1500. key l x30 presses 30 times
  down NAME / up NAME         hold or release a key (all are released at the end)
  text WORDS                  type text as it is, also with ; in it. For a new line use key enter
  move X Y                    move the pointer
  click X Y [left|right|middle] [ms]
  hold left|right|middle [ms] hold a button where the pointer is
  drag X1 Y1 X2 Y2 [ms]       drag with the left button
  look DX DY                  move the mouse relatively (camera)
  scroll N                    wheel, positive is up
  wait ms
X and Y are pixels in the full screenshot. The Pause key stops a script.";

/// Longest single wait or hold, and longest whole script.
const MAX_MS: u64 = 60_000;
const VK_PAUSE: i32 = 0x13;

pub fn vk(name: &str) -> R<u16> {
    let n = name.to_lowercase();
    let b = n.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() { return Ok(b[0].to_ascii_uppercase() as u16) }
    if let Some(f) = n.strip_prefix('f').and_then(|f| f.parse::<u16>().ok()) {
        if (1..=12).contains(&f) { return Ok(0x6F + f) }
    }
    Ok(match n.as_str() {
        "win" => 0x5B, "space" => 0x20, "enter" => 0x0D, "esc" | "escape" => 0x1B, "tab" => 0x09,
        "backspace" => 0x08, "shift" => 0xA0, "ctrl" => 0xA2, "alt" => 0xA4,
        "left" => 0x25, "up" => 0x26, "right" => 0x27, "down" => 0x28,
        "pageup" => 0x21, "pagedown" => 0x22, "end" => 0x23, "home" => 0x24, "insert" => 0x2D, "delete" => 0x2E,
        "plus" => 0xBB, "comma" => 0xBC, "minus" => 0xBD, "period" => 0xBE,
        _ => return Err(format!("unknown key '{name}'")),
    })
}

fn btn(s: &str) -> R<Btn> {
    Ok(match s { "left" => Btn::Left, "right" => Btn::Right, "middle" => Btn::Middle, _ => return Err(format!("unknown button '{s}'")) })
}

fn parse_one(raw: &str) -> R<Act> {
    let (cmd, rest) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    let a: Vec<&str> = rest.split_whitespace().collect();
    let int = |i: usize| -> R<i32> {
        let s = a.get(i).ok_or("a number is missing")?;
        s.parse().map_err(|_| format!("'{s}' is not a whole number"))
    };
    let ms = |i: usize, d: u64| -> R<u64> {
        let v = match a.get(i) { None => d, Some(s) => s.parse().map_err(|_| format!("'{s}' is not a time in ms"))? };
        if v > MAX_MS { Err(format!("at most {MAX_MS} ms")) } else { Ok(v) }
    };
    let first = || a.first().copied().ok_or("a value is missing".to_string());
    let (act, max) = match cmd {
        "key" => (Act::Key(first()?.split('+').map(vk).collect::<R<_>>()?, ms(1, 60)?), 2),
        "down" => (Act::Down(vk(first()?)?), 1),
        "up" => (Act::Up(vk(first()?)?), 1),
        "text" => { first()?; (Act::Text(rest.trim().into()), usize::MAX) }
        "move" => (Act::Move(int(0)?, int(1)?), 2),
        "click" => {
            let b = a.get(2).map_or(Ok(Btn::Left), |s| btn(s))?;
            (Act::Click(int(0)?, int(1)?, b, ms(3, 60)?), 4)
        }
        "hold" => (Act::Hold(btn(first()?)?, ms(1, 500)?), 2),
        "drag" => (Act::Drag(int(0)?, int(1)?, int(2)?, int(3)?, ms(4, 500)?), 5),
        "look" => (Act::Look(int(0)?, int(1)?), 2),
        "scroll" => (Act::Scroll(int(0)?), 1),
        "wait" => { first()?; (Act::Wait(ms(0, 0)?), 1) }
        "settle" => (Act::Settle(ms(0, 3000)?), 1),
        "change" => (Act::Change([int(0)?, int(1)?, int(2)?, int(3)?], ms(4, 5000)?), 5),
        _ => return Err("unknown action".into()),
    };
    if a.len() > max { Err("too many values".into()) } else { Ok(act) }
}

/// "key l x30" presses a key that many times.
fn many(part: &str) -> (&str, usize) {
    if !part.starts_with("key ") { return (part, 1) }
    match part.rsplit_once(char::is_whitespace) {
        Some((head, last)) => match last.strip_prefix('x').and_then(|n| n.parse::<usize>().ok()) { Some(n) if (1..=400).contains(&n) => (head.trim_end(), n), _ => (part, 1) },
        None => (part, 1),
    }
}

pub fn parse(script: &str) -> R<Vec<Act>> {
    let mut acts = vec![];
    for line in script.lines() {
        // A ';' inside typed text belongs to the text, unless a whole action follows it.
        let (mut text, mut open): (Option<String>, usize) = (None, 0);
        for part in line.split(';') {
            let one = parse_one(many(part.trim()).0);
            if let Some(t) = &mut text {
                // A ';' at the very end only closes the action.
                if part.trim().is_empty() { open += 1; continue }
                if one.is_err() { for _ in 0..=open { t.push(';'); } t.push_str(part); open = 0; continue }
                acts.push(Act::Text(t.trim().into()));
                text = None;
            }
            if part.trim().is_empty() { continue }
            match one.map_err(|e| format!("'{}': {e}", part.trim()))? { Act::Text(t) => text = Some(t), a => for _ in 0..many(part.trim()).1 { acts.push(a.clone()) } }
        }
        if let Some(t) = text { acts.push(Act::Text(t.trim().into())); }
    }
    Ok(acts)
}

struct Player<'a> { win: &'a dyn Target, keys: Vec<u16>, btns: Vec<Btn>, end: Instant, clicked: Option<(Instant, i32, i32)> }

impl Drop for Player<'_> {
    /// Never leave a key or button stuck, whatever ended the script.
    fn drop(&mut self) {
        for k in std::mem::take(&mut self.keys) { key_event(k, false); }
        for b in std::mem::take(&mut self.btns) { btn_event(b, false); }
    }
}

fn send(i: Input) -> bool { unsafe { SendInput(1, &i, size_of::<Input>() as i32) == 1 } }
fn mouse(dx: i32, dy: i32, data: i32, flags: u32) -> bool {
    send(Input { kind: 0, u: InputUnion { mouse: MouseInput { dx, dy, data, flags, time: 0, extra: 0 } } })
}
fn key_raw(vk: u16, scan: u16, flags: u32) -> bool {
    send(Input { kind: 1, u: InputUnion { key: KeyInput { vk, scan, flags, time: 0, extra: 0 } } })
}
/// Games often read scan codes, so send those.
fn key_event(k: u16, down: bool) -> bool {
    let scan = unsafe { MapVirtualKeyW(k as u32, 0) } as u16;
    let ext = matches!(k, 0x21..=0x28 | 0x2D | 0x2E | 0x5B) as u32;
    key_raw(0, scan, 8 | ext | if down { 0 } else { 2 })
}
/// Presses or releases one key, for steering that is not a script.
#[allow(dead_code)] // only deepdive uses it
pub fn key(k: u16, down: bool) -> R<()> { sent(key_event(k, down)) }
/// Turns the camera or moves the mouse relatively.
#[allow(dead_code)]
pub fn turn(dx: i32, dy: i32) -> R<()> { sent(mouse(dx, dy, 0, 1)) }
/// Moves the pointer to a real screen pixel.
pub fn point(sx: i32, sy: i32) -> R<()> {
    let m = |i| unsafe { GetSystemMetrics(i) } as i64;
    // Map to 0..65535 over the whole virtual desktop, aiming at the pixel's centre.
    let abs = |v: i32, o: i64, len: i64| (((v as i64 - o) * 65536 + 32768) / len.max(1)) as i32;
    sent(mouse(abs(sx, m(76), m(78)), abs(sy, m(77), m(79)), 0, 0x1 | 0x8000 | 0x4000))
}
fn btn_event(b: Btn, down: bool) -> bool {
    let f = match b { Btn::Left => 2, Btn::Right => 8, Btn::Middle => 0x20 };
    mouse(0, 0, 0, if down { f } else { f * 2 })
}

fn sent(ok: bool) -> R<()> { if ok { Ok(()) } else { Err("Windows refused the input. Is the game running as administrator?".into()) } }

impl Player<'_> {
    fn check(&self) -> R<()> {
        if unsafe { GetAsyncKeyState(VK_PAUSE) } != 0 { return Err("stopped with the Pause key".into()) }
        self.win.check()?;
        if !self.keys.is_empty() { self.win.typing()?; }
        if Instant::now() > self.end { return Err("stopped because the script took too long".into()) }
        Ok(())
    }
    fn wait(&self, ms: u64) -> R<()> {
        let t = Instant::now() + Duration::from_millis(ms);
        loop {
            self.check()?;
            let left = t.saturating_duration_since(Instant::now());
            if left.is_zero() { return Ok(()) }
            sleep(left.min(Duration::from_millis(15)));
        }
    }
    fn key(&mut self, k: u16, down: bool) -> R<()> {
        self.check()?;
        if down { self.win.typing()?; }
        self.keys.retain(|x| *x != k);
        if down { self.keys.push(k); }
        sent(key_event(k, down))
    }
    fn btn(&mut self, b: Btn, down: bool) -> R<()> {
        self.check()?;
        if down { self.win.press()?; }
        self.btns.retain(|x| *x != b);
        if down { self.btns.push(b); }
        sent(btn_event(b, down))
    }
    fn goto(&self, x: i32, y: i32) -> R<()> {
        self.check()?;
        let (sx, sy) = self.win.to_screen(x, y)?;
        let ms = self.win.glide();
        let mut p = Point::default();
        if unsafe { GetCursorPos(&mut p) } != 0 && self.win.fly((p.x, p.y), (sx, sy), &|| self.check())? { return point(sx, sy) }
        if ms > 0 && unsafe { GetCursorPos(&mut p) } != 0 {
            // Short ways are quicker. The flight starts fast and lands softly.
            let far = (((sx - p.x) as f32).hypot((sy - p.y) as f32) / 600.0).min(1.0);
            let n = (ms as f32 * far / 8.0) as i32;
            for i in 1..n {
                let f = 1.0 - (1.0 - i as f32 / n as f32).powi(3);
                point(p.x + ((sx - p.x) as f32 * f) as i32, p.y + ((sy - p.y) as f32 * f) as i32)?;
                self.wait(8)?;
            }
        }
        point(sx, sy)
    }
    fn run(&mut self, a: &Act) -> R<()> {
        match a {
            Act::Key(ks, ms) => {
                for k in ks { self.key(*k, true)?; }
                self.wait(*ms)?;
                for k in ks.iter().rev() { self.key(*k, false)?; }
                self.wait(30)
            }
            Act::Down(k) => self.key(*k, true),
            Act::Up(k) => self.key(*k, false),
            Act::Text(t) => {
                // A field needs a moment after the click before it takes letters. Web pages often build it only then,
                // and letters that come too early go to the page, where they are shortcuts.
                if let Some((at, x, y)) = self.clicked.take() {
                    let since = at.elapsed().as_millis() as u64;
                    if since < 1000 {
                        self.wait(250u64.saturating_sub(since))?;
                        let _ = self.win.watch(Some([(x - 150).max(0), (y - 40).max(0), 300, 80]), false, 500);
                        self.check()?;
                    }
                }
                for u in t.encode_utf16() {
                    self.check()?;
                    self.win.typing()?;
                    sent(key_raw(0, u, 4) && key_raw(0, u, 4 | 2))?;
                    self.wait(15)?;
                }
                Ok(())
            }
            Act::Move(x, y) => { self.goto(*x, *y)?; self.wait(30) }
            Act::Click(x, y, b, ms) => { self.goto(*x, *y)?; self.wait(50)?; self.run(&Act::Hold(*b, *ms))?; self.clicked = Some((Instant::now(), *x, *y)); Ok(()) }
            Act::Hold(b, ms) => { self.btn(*b, true)?; self.wait(*ms)?; self.btn(*b, false)?; self.wait(30) }
            Act::Drag(x1, y1, x2, y2, ms) => {
                self.goto(*x1, *y1)?;
                self.wait(50)?;
                self.btn(Btn::Left, true)?;
                let n = (*ms / 15).max(1) as i64;
                for i in 1..=n {
                    let at = |a: i32, b: i32| a + ((b - a) as i64 * i / n) as i32;
                    self.goto(at(*x1, *x2), at(*y1, *y2))?;
                    self.wait(15)?;
                }
                self.wait(50)?;
                self.btn(Btn::Left, false)?;
                self.wait(30)
            }
            Act::Look(dx, dy) => {
                let n = (dx.unsigned_abs().max(dy.unsigned_abs()) / 20 + 1) as i64;
                let part = |d: i32, i: i64| (d as i64 * i / n - d as i64 * (i - 1) / n) as i32;
                for i in 1..=n { self.check()?; sent(mouse(part(*dx, i), part(*dy, i), 0, 1))?; self.wait(8)?; }
                Ok(())
            }
            Act::Scroll(n) => {
                for _ in 0..n.unsigned_abs().min(100) { self.check()?; self.win.press()?; sent(mouse(0, 0, 120 * n.signum(), 0x800))?; self.wait(30)?; }
                Ok(())
            }
            Act::Wait(ms) => self.wait(*ms),
            Act::Settle(ms) => self.win.watch(None, false, *ms),
            Act::Change(part, ms) => self.win.watch(Some(*part), true, *ms),
        }
    }
}

pub fn play(win: &dyn Target, acts: &[Act]) -> R<()> {
    unsafe { GetAsyncKeyState(VK_PAUSE) }; // forget an old press
    let mut p = Player { win, keys: vec![], btns: vec![], end: Instant::now() + Duration::from_millis(MAX_MS), clicked: None };
    for (i, a) in acts.iter().enumerate() { p.run(a).map_err(|e| format!("action {} ({a:?}): {e}", i + 1))?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_many_times() {
        assert_eq!(super::parse("key 0; key l x30; key right").unwrap().len(), 32);
        assert_eq!(super::parse("key w 500 x2").unwrap().len(), 2);
        assert_eq!(super::parse("text key l x30").unwrap().len(), 1);
    }
    use super::*;
    #[test]
    fn input_size() { assert_eq!(size_of::<Input>(), 40); }
    #[test]
    fn scripts() {
        assert_eq!(parse("key ctrl+s; key w 1500\nclick 10 20 right; wait 5;").unwrap(), vec![
            Act::Key(vec![0xA2, 0x53], 60), Act::Key(vec![0x57], 1500), Act::Click(10, 20, Btn::Right, 60), Act::Wait(5)]);
        assert_eq!(parse("text Hallo Welt").unwrap(), vec![Act::Text("Hallo Welt".into())]);
        assert_eq!(parse("text Hallo; wie geht es dir; gut?; key enter;").unwrap(), vec![Act::Text("Hallo; wie geht es dir; gut?".into()), Act::Key(vec![0x0D], 60)]);
        assert_eq!(parse("text a;; b\ntext c;").unwrap(), vec![Act::Text("a;; b".into()), Act::Text("c".into())]);
        for bad in ["jump", "key", "key foo", "click 1", "wait", "wait 999999", "move 1 2 3"] { assert!(parse(bad).is_err(), "{bad}"); }
    }
}
