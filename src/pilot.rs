//! The autopilot. Claude writes a short plan about once a second; the computer carries it out in every frame.
use crate::{eye::{self, Frame}, guard::{self, Desk, RUN}, input::{self, Act, Target}, ui, R};
use std::{collections::VecDeque, sync::{atomic::{AtomicBool, Ordering::SeqCst}, Arc, Condvar, Mutex}, thread, time::{Duration, Instant}};

pub const HELP: &str = "One order per line. X Y are pixels in the screenshot you saw last; the program knows how old it is and catches up with what moved since.
  track NAME X Y W H              lock on to the thing in this box and follow it (box tight around it, with clear edges)
  color NAME X Y W H in X Y W H   follow the middle of everything in the second box that has the color of the first box, e.g. a road
  keep NAME                       go on following a NAME of the plan before
  hold KEY[+KEY]                  hold keys while the plan runs, e.g. hold w
  aim NAME X Y                    turn the camera with the mouse until NAME is at X Y, and keep it there
  steer NAME X LEFT RIGHT [TOL]   tap or hold the keys LEFT and RIGHT to bring NAME to X, e.g. steer road 640 a d 30
  pointer NAME                    keep the mouse pointer on NAME
  do SCRIPT                       play an act script once, right now, next to everything else
  when COND do SCRIPT             play it each time COND becomes true. SCRIPT can also be 'tell WORDS' (wakes you up) or 'end' (lets go of everything)
      COND: lost NAME | found NAME | near NAME X Y R | left NAME X | right NAME X | above NAME Y | below NAME Y | bigger NAME PERCENT | change X Y W H | seen X Y W H RRGGBB | gone X Y W H RRGGBB | after MS
  for MS                          the plan ends by itself after this time if you send no new one, default 4000, max 30000
A new plan replaces the old one without letting go of keys that both hold.";

// ---- plans ----

#[derive(Debug, Clone, PartialEq)]
pub enum Cond { Lost(String), Found(String), Near(String, [f32; 3]), Side(String, u8, f32), Bigger(String, f32), Change([i32; 4]), Color([i32; 4], u32, bool), After(u64) }
#[derive(Debug, Clone, PartialEq)]
pub enum Do { Script(Vec<Act>), Tell(String), End }
#[derive(Debug, Clone, PartialEq)]
pub enum Eye { Track([i32; 4]), Color([i32; 4], [i32; 4]), Keep }
#[derive(Debug, Clone, PartialEq)]
pub enum Hand { Aim(String, f32, f32), Steer(String, f32, u16, u16, f32), Pointer(String) }
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan { pub eyes: Vec<(String, Eye)>, pub hands: Vec<Hand>, pub hold: Vec<u16>, pub rules: Vec<(Cond, Do)>, pub ms: u64 }

impl Plan {
    /// True if the plan uses mouse or keyboard at all.
    fn touches(&self) -> bool { !self.hands.is_empty() || !self.acts().is_empty() }
    /// Everything it may press, so that permissions are checked before it starts.
    pub fn acts(&self) -> Vec<Act> {
        self.rules.iter().filter_map(|r| if let Do::Script(a) = &r.1 { Some(a.clone()) } else { None }).flatten().chain(self.hold.iter().map(|k| Act::Down(*k))).collect()
    }
}

fn job(s: &str) -> R<Do> {
    let s = s.trim();
    if s == "end" { return Ok(Do::End) }
    if let Some(t) = s.strip_prefix("tell ") { return Ok(Do::Tell(t.trim().into())) }
    let a = input::parse(s)?;
    if a.is_empty() { Err("the script is missing".into()) } else { Ok(Do::Script(a)) }
}

pub fn parse(s: &str) -> R<Plan> {
    let mut p = Plan { ms: 4000, ..Plan::default() };
    for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) { line(&mut p, l).map_err(|e| format!("'{l}': {e}"))?; }
    let known = |n: &String| p.eyes.iter().any(|e| e.0 == *n);
    let used = p.hands.iter().map(|h| match h { Hand::Aim(n, ..) | Hand::Steer(n, ..) | Hand::Pointer(n) => n })
        .chain(p.rules.iter().filter_map(|r| match &r.0 { Cond::Lost(n) | Cond::Found(n) | Cond::Near(n, _) | Cond::Side(n, ..) | Cond::Bigger(n, _) => Some(n), _ => None }));
    for n in used { if !known(n) { return Err(format!("'{n}' is not followed. Add a track, color or keep line for it.")) } }
    Ok(p)
}

fn line(p: &mut Plan, l: &str) -> R<()> {
    let (cmd, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
    let a: Vec<&str> = rest.split_whitespace().collect();
    let n = |i: usize| -> R<i32> { a.get(i).ok_or("a number is missing")?.parse().map_err(|_| format!("'{}' is not a whole number", a[i])) };
    let area = |i: usize| -> R<[i32; 4]> { let r = [n(i)?, n(i + 1)?, n(i + 2)?, n(i + 3)?]; eye::real(r)?; Ok(r) };
    let name = || a.first().map(|s| s.to_string()).ok_or("the name is missing".to_string());
    let len = |k: usize| if a.len() == k { Ok(()) } else { Err(format!("needs {k} values")) };
    match cmd {
        "track" => { len(5)?; p.eyes.push((name()?, Eye::Track(area(1)?))) }
        "color" => {
            len(10)?;
            if a[5] != "in" { return Err("the word 'in' is missing".into()) }
            p.eyes.push((name()?, Eye::Color(area(1)?, area(6)?)))
        }
        "keep" => { len(1)?; p.eyes.push((name()?, Eye::Keep)) }
        "hold" => { len(1)?; for k in a[0].split('+') { p.hold.push(input::vk(k)?) } }
        "aim" => { len(3)?; p.hands.push(Hand::Aim(name()?, n(1)? as f32, n(2)? as f32)) }
        "steer" => {
            if a.len() != 4 && a.len() != 5 { return Err("needs 4 or 5 values".into()) }
            let tol = if a.len() == 5 { n(4)?.max(1) } else { 25 };
            p.hands.push(Hand::Steer(name()?, n(1)? as f32, input::vk(a[2])?, input::vk(a[3])?, tol as f32))
        }
        "pointer" => { len(1)?; p.hands.push(Hand::Pointer(name()?)) }
        "do" => p.rules.push((Cond::After(0), job(rest)?)),
        "when" => {
            let (c, d) = rest.split_once(" do ").ok_or("the word 'do' is missing")?;
            let a: Vec<&str> = c.split_whitespace().collect();
            let n = |i: usize| -> R<i32> { a.get(i).ok_or("a number is missing")?.parse().map_err(|_| format!("'{}' is not a whole number", a[i])) };
            let name = || a.get(1).map(|s| s.to_string()).ok_or("the name is missing".to_string());
            let area = || -> R<[i32; 4]> { let r = [n(1)?, n(2)?, n(3)?, n(4)?]; eye::real(r)?; Ok(r) };
            let color = || -> R<u32> { u32::from_str_radix(a.get(5).filter(|c| c.len() == 6).ok_or("the color is missing")?, 16).map_err(|_| "bad color".into()) };
            let (cond, count) = match *a.first().ok_or("the condition is missing")? {
                "lost" => (Cond::Lost(name()?), 2),
                "found" => (Cond::Found(name()?), 2),
                "near" => (Cond::Near(name()?, [n(2)? as f32, n(3)? as f32, n(4)? as f32]), 5),
                "left" => (Cond::Side(name()?, 0, n(2)? as f32), 3),
                "right" => (Cond::Side(name()?, 1, n(2)? as f32), 3),
                "above" => (Cond::Side(name()?, 2, n(2)? as f32), 3),
                "below" => (Cond::Side(name()?, 3, n(2)? as f32), 3),
                "bigger" => (Cond::Bigger(name()?, n(2)? as f32 / 100.0), 3),
                "change" => (Cond::Change(area()?), 5),
                "seen" => (Cond::Color(area()?, color()?, true), 6),
                "gone" => (Cond::Color(area()?, color()?, false), 6),
                "after" => (Cond::After(n(1)?.max(0) as u64), 2),
                c => return Err(format!("unknown condition '{c}'")),
            };
            if a.len() != count { return Err("the condition has too many values".into()) }
            p.rules.push((cond, job(d)?));
        }
        "for" => { len(1)?; p.ms = n(0)?.clamp(200, 30_000) as u64 }
        _ => return Err("unknown order".into()),
    }
    Ok(())
}

// ---- following things ----

/// Where a followed thing is, in small-frame pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot { pub x: f32, pub y: f32, pub sure: f32, pub size: f32, pub seen: bool }

const GRID: usize = 20;
type Patch = Vec<f32>;

/// Finds a small piece of the picture again in the next frame.
pub struct Tracker { first: Patch, now: Patch, rough_first: Patch, rough_now: Patch, w: f32, h: f32, scale: f32, x: f32, y: f32, vx: f32, vy: f32, missed: u32, usual: f32, at: Instant }

fn gray(f: &Frame, x: f32, y: f32) -> f32 {
    let (x, y) = ((x as i32).clamp(0, f.w - 1), (y as i32).clamp(0, f.h - 1));
    let i = ((y * f.w + x) * 4) as usize;
    f.px[i] as f32 * 0.2 + f.px[i + 1] as f32 * 0.5 + f.px[i + 2] as f32 * 0.3
}
/// Cuts a patch and removes its brightness and contrast, so that light changes matter less.
fn cut(f: &Frame, x: f32, y: f32, w: f32, h: f32, out: &mut Patch) -> bool {
    out.clear();
    for j in 0..GRID { for i in 0..GRID {
        out.push(gray(f, x + ((i as f32 + 0.5) / GRID as f32 - 0.5) * w, y + ((j as f32 + 0.5) / GRID as f32 - 0.5) * h));
    } }
    let mean = out.iter().sum::<f32>() / out.len() as f32;
    let dev = (out.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>()).sqrt();
    let k = 1.0 / dev.max(1.0);
    for v in out.iter_mut() { *v = (*v - mean) * k; }
    dev / GRID as f32 > 4.0
}
fn alike(a: &Patch, b: &Patch) -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

/// A softened gray copy of a part of the picture. Small sharp things are found from further away in it.
struct Soft { x: i32, y: i32, w: i32, h: i32, v: Vec<f32> }
const ROUGH: usize = 10;
impl Soft {
    fn new(f: &Frame, x: f32, y: f32, rx: f32, ry: f32) -> Soft {
        let (l, t) = (((x - rx) as i32).clamp(0, f.w - 1), ((y - ry) as i32).clamp(0, f.h - 1));
        let (w, h) = ((((x + rx) as i32).clamp(0, f.w - 1) - l + 1) as usize, (((y + ry) as i32).clamp(0, f.h - 1) - t + 1) as usize);
        let mut a: Vec<f32> = (0..w * h).map(|i| gray(f, (l + (i % w) as i32) as f32, (t + (i / w) as i32) as f32)).collect();
        for step in [1, w] {
            let b = a.clone();
            for (i, o) in a.iter_mut().enumerate() {
                let (at, len) = if step == 1 { (i % w, w) } else { (i / w, h) };
                let side = |d: usize| (if at >= d { b[i - d * step] } else { b[i] }) + if at + d < len { b[i + d * step] } else { b[i] };
                *o = (b[i] * 3.0 + side(1) * 2.0 + side(2)) / 9.0;
            }
        }
        Soft { x: l, y: t, w: w as i32, h: h as i32, v: a }
    }
    fn cut(&self, x: f32, y: f32, w: f32, h: f32, out: &mut [f32; ROUGH * ROUGH]) {
        let mut mean = 0.0;
        for j in 0..ROUGH { for i in 0..ROUGH {
            let sx = (x + ((i as f32 + 0.5) / ROUGH as f32 - 0.5) * w) as i32 - self.x;
            let sy = (y + ((j as f32 + 0.5) / ROUGH as f32 - 0.5) * h) as i32 - self.y;
            let v = self.v[(sy.clamp(0, self.h - 1) * self.w + sx.clamp(0, self.w - 1)) as usize];
            out[j * ROUGH + i] = v;
            mean += v;
        } }
        mean /= (ROUGH * ROUGH) as f32;
        let k = 1.0 / out.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>().sqrt().max(1.0);
        for v in out.iter_mut() { *v = (*v - mean) * k; }
    }
}

impl Tracker {
    /// The box is in small-frame pixels.
    pub fn new(f: &Frame, r: [f32; 4]) -> R<Tracker> {
        let (w, h) = (r[2].max(6.0), r[3].max(6.0));
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let mut p = vec![];
        if !cut(f, x, y, w, h, &mut p) { return Err("the box is almost one single color, nothing to hold on to. Pick a part with edges, or use 'color'.".into()) }
        let mut q = [0.0; ROUGH * ROUGH];
        Soft::new(f, x, y, w, h).cut(x, y, w, h, &mut q);
        Ok(Tracker { first: p.clone(), now: p, rough_first: q.to_vec(), rough_now: q.to_vec(), w, h, scale: 1.0, x, y, vx: 0.0, vy: 0.0, missed: 0, usual: 0.95, at: f.at })
    }
    pub fn step(&mut self, f: &Frame) -> Spot {
        let dt = (f.at - self.at).as_secs_f32().clamp(0.001, 0.2);
        self.at = f.at;
        let lost = self.missed > 4;
        let (px, py) = if lost { (self.x, self.y) } else { (self.x + self.vx * dt, self.y + self.vy * dt) };
        let small = self.w.min(self.h) * self.scale;
        let (reach, step) = if lost { ((40.0 + self.missed as f32 * 8.0).min(260.0), (small * 0.15).clamp(2.0, 5.0)) } else { ((14.0 + dt * 500.0 + self.missed as f32 * 10.0).min(60.0), (small * 0.1).clamp(1.5, 3.0)) };
        let mut p = Vec::with_capacity(GRID * GRID);
        let mut best = (-1.0f32, px, py, self.scale);
        let mut look = |me: &Tracker, x: f32, y: f32, s: f32, best: &mut (f32, f32, f32, f32)| {
            if x < 0.0 || y < 0.0 || x >= f.w as f32 || y >= f.h as f32 { return }
            cut(f, x, y, me.w * s, me.h * s, &mut p);
            // When lost, only the original look counts, so it does not lock on to something else.
            let v = if lost { alike(&p, &me.first) } else { alike(&p, &me.now) };
            if v > best.0 { *best = (v, x, y, s) }
        };
        // First roughly in the softened picture, then the best places exactly.
        let (tw, th) = (self.w * self.scale, self.h * self.scale);
        let soft = Soft::new(f, px, py, reach + tw, reach + th);
        let model = if lost { &self.rough_first } else { &self.rough_now };
        let mut q = [0.0; ROUGH * ROUGH];
        let mut top: Vec<(f32, f32, f32)> = vec![];
        let n = (reach / step) as i32;
        for j in -n..=n { for i in -n..=n {
            let (x, y) = (px + i as f32 * step, py + j as f32 * step);
            if x < 0.0 || y < 0.0 || x >= f.w as f32 || y >= f.h as f32 { continue }
            soft.cut(x, y, tw, th, &mut q);
            let v: f32 = q.iter().zip(model).map(|(a, b)| a * b).sum();
            if let Some(o) = top.iter_mut().find(|o| (o.1 - x).abs() <= step * 1.5 && (o.2 - y).abs() <= step * 1.5) { if v > o.0 { *o = (v, x, y); } }
            else if top.len() < 4 { top.push((v, x, y)) }
            else if let Some(o) = top.iter_mut().min_by(|a, b| a.0.total_cmp(&b.0)) { if v > o.0 { *o = (v, x, y); } }
        } }
        for (_, x, y) in top {
            let mut here = (-1.0f32, x, y, self.scale);
            look(self, x, y, self.scale, &mut here);
            for d in [2.0, 1.0, 1.0, 0.5] {
                let (_, x, y, s) = here;
                for (i, j) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] { look(self, x + i * d, y + j * d, s, &mut here) }
            }
            if here.0 > best.0 { best = here }
        }
        for k in [0.96, 1.04] { let (_, x, y, _) = best; look(self, x, y, (self.scale * k).clamp(0.3, 4.0), &mut best) }
        // A sudden drop means that it is covered or gone, even if something else looks a bit like it.
        if best.0 > if lost { 0.86 } else { (self.usual - 0.15).max(0.72) } {
            self.usual += (best.0 - self.usual) * 0.1;
            let k = (dt / 0.05).min(1.0) * 0.6;
            if lost { (self.vx, self.vy) = (0.0, 0.0) } else {
                self.vx += ((best.1 - self.x) / dt - self.vx) * k;
                self.vy += ((best.2 - self.y) / dt - self.vy) * k;
            }
            (self.x, self.y, self.scale, self.missed) = (best.1, best.2, best.3, 0);
            if best.0 < 0.97 { // learn the new look slowly
                cut(f, self.x, self.y, self.w * self.scale, self.h * self.scale, &mut p);
                for (a, b) in self.now.iter_mut().zip(&p) { *a = *a * 0.92 + b * 0.08; }
                let len = alike(&self.now, &self.now).sqrt().max(0.001);
                for a in self.now.iter_mut() { *a /= len; }
                soft.cut(self.x, self.y, self.w * self.scale, self.h * self.scale, &mut q);
                for (a, b) in self.rough_now.iter_mut().zip(&q) { *a = *a * 0.92 + b * 0.08; }
            }
        } else { self.missed += 1; }
        Spot { x: self.x, y: self.y, sure: best.0.max(0.0), size: self.scale, seen: self.missed == 0 }
    }
}

pub struct Blob { rgb: [f32; 3], within: [f32; 4], least: f32 }
impl Blob {
    pub fn new(f: &Frame, sample: [f32; 4], within: [f32; 4]) -> Blob {
        let (mut s, mut n) = ([0f32; 3], 0f32);
        each(f, sample, 1, |_, _, p| { for i in 0..3 { s[i] += p[i] as f32 } n += 1.0; });
        let mut b = Blob { rgb: s.map(|v| v / n.max(1.0)), within, least: 0.0 };
        // A road is large and a ball is small, so what counts as lost depends on the size at the start.
        b.least = (b.count(f).2 * 0.15).max(5.0);
        b
    }
    pub fn step(&self, f: &Frame) -> Spot {
        let (sx, sy, n, all) = self.count(f);
        Spot { x: sx / n.max(1.0), y: sy / n.max(1.0), sure: n / all.max(1.0), size: 1.0, seen: n >= self.least }
    }
    /// Sums of the places with this color, how many there are, and how many were looked at.
    fn count(&self, f: &Frame) -> (f32, f32, f32, f32) {
        let (mut sx, mut sy, mut n, mut all) = (0f32, 0f32, 0f32, 0f32);
        let light = |p: [f32; 3]| (p[0] + p[1] + p[2]).max(30.0);
        let own = light(self.rgb);
        each(f, self.within, 2, |x, y, p| {
            all += 1.0;
            let q = [p[0] as f32, p[1] as f32, p[2] as f32];
            let l = light(q);
            // The hue must fit closely, the brightness only roughly, because of shadows.
            let hue: f32 = (0..3).map(|i| (q[i] / l - self.rgb[i] / own).abs()).sum();
            if hue < 0.07 && l > own * 0.55 && l < own * 1.6 { sx += x; sy += y; n += 1.0; }
        });
        (sx, sy, n, all)
    }
}
fn each(f: &Frame, r: [f32; 4], step: usize, mut go: impl FnMut(f32, f32, &[u8])) {
    for y in ((r[1] as i32).max(0)..((r[1] + r[3]) as i32).min(f.h)).step_by(step) {
        for x in ((r[0] as i32).max(0)..((r[0] + r[2]) as i32).min(f.w)).step_by(step) {
            go(x as f32, y as f32, &f.px[((y * f.w + x) * 4) as usize..]);
        }
    }
}

enum Seer { Track(Box<Tracker>), Color(Blob) }
impl Seer { fn step(&mut self, f: &Frame) -> Spot { match self { Seer::Track(t) => t.step(f), Seer::Color(b) => b.step(f) } } }

// ---- steering ----

/// Turns the camera towards a point. It learns by itself how far the picture moves for each mouse step, and how late.
pub struct Aimer { sent: VecDeque<f32>, up: VecDeque<f32>, moved: VecDeque<f32>, last: Option<f32>, per: f32, late: usize, sure: bool, rest: [f32; 2] }
impl Aimer {
    pub fn new() -> Aimer { Aimer { sent: VecDeque::new(), up: VecDeque::new(), moved: VecDeque::new(), last: None, per: 6.0, late: 4, sure: false, rest: [0.0; 2] } }
    /// Takes the error in pixels and gives mouse steps for this frame.
    pub fn step(&mut self, x: f32, ex: f32, ey: f32) -> (i32, i32) {
        if let Some(l) = self.last { self.moved.push_back(x - l); if self.moved.len() > 90 { self.moved.pop_front(); self.sent.pop_front(); self.up.pop_front(); } }
        self.last = Some(x);
        self.learn();
        // Until it has learned the speed, it moves carefully.
        let k = if self.sure { 0.16 } else { 0.08 } / self.per;
        // Steps already on their way have not shown up in the picture yet, so count them as done.
        let coming = |q: &VecDeque<f32>| q.iter().rev().take(self.late).sum::<f32>() * self.per;
        let left = [ex + coming(&self.sent), ey + coming(&self.up)];
        let mut out = [0; 2];
        for (i, e) in left.into_iter().enumerate() {
            let want = if e.abs() < 1.5 { 0.0 } else { (e * k).clamp(-80.0, 80.0) } + self.rest[i];
            out[i] = want.round() as i32;
            self.rest[i] = (want - out[i] as f32).clamp(-1.0, 1.0);
        }
        self.sent.push_back(-out[0] as f32); // turning right moves the picture left
        self.up.push_back(-out[1] as f32);
        (out[0], out[1])
    }
    /// The thing is out of sight, so what was measured no longer fits together.
    fn pause(&mut self) { self.last = None; self.sent.clear(); self.up.clear(); self.moved.clear(); }
    fn learn(&mut self) {
        let n = self.moved.len();
        if n < 12 { return }
        let mut best = (0.0f32, self.late, self.per);
        for d in 0..9usize {
            let (mut sm, mut ss, mut mm) = (0f32, 0f32, 0f32);
            // moved[i] is the movement one frame after sent[i].
            for i in d..n { let (s, m) = (self.sent[i - d], self.moved[i]); sm += s * m; ss += s * s; mm += m * m; }
            if ss < 25.0 { continue }
            let fit = sm / (ss * mm).sqrt().max(0.001);
            if fit > best.0 { best = (fit, d, sm / ss) }
        }
        if best.0 > 0.6 { self.sure = true; self.late = best.1; self.per += (best.2.clamp(0.05, 60.0) - self.per) * 0.3; }
    }
}

/// Decides for keys that only know on and off: far away means hold, close means short taps.
fn tap(err: f32, tol: f32, t: f32) -> i8 {
    if err.abs() <= tol { return 0 }
    let share = ((err.abs() - tol) / 160.0 + 0.25).min(1.0);
    if (t / 0.12).fract() < share { if err > 0.0 { 1 } else { -1 } } else { 0 }
}

// ---- the loop ----

struct Shared { next: Option<(Plan, Vec<(String, Seer)>)>, on: bool, hands: bool, spots: Vec<(String, Spot)>, news: Vec<String>, woke: bool, loops: u32, delay: Vec<f32>, from: Option<Instant> }
static S: Mutex<Shared> = Mutex::new(Shared { next: None, on: false, hands: false, spots: vec![], news: vec![], woke: false, loops: 0, delay: vec![], from: None });
static WAKE: Condvar = Condvar::new();
static BUSY: AtomicBool = AtomicBool::new(false);
/// The small version of the picture that Claude saw last.
static SHOWN: Mutex<Option<Arc<Frame>>> = Mutex::new(None);

/// Remembers which picture Claude's next coordinates refer to.
pub fn shown(f: &Frame) { *SHOWN.lock().unwrap() = Some(Arc::new(eye::shrink(&f.px, f.w, f.h, f.at))); }
pub fn running() -> bool { S.lock().unwrap().on }

fn zoom(f: &Frame) -> f32 { f.w as f32 / eye::view().0 as f32 }
fn scaled(r: [i32; 4], k: f32) -> [f32; 4] { r.map(|v| v as f32 * k) }

/// Finds the things in the picture Claude saw and follows them up to now.
fn seers(p: &Plan, shown: &Frame, since: &[Arc<Frame>]) -> R<Vec<(String, Seer)>> {
    let k = zoom(shown);
    let mut out = vec![];
    for (n, e) in &p.eyes {
        let s = match e {
            Eye::Keep => continue,
            Eye::Color(a, b) => Seer::Color(Blob::new(shown, scaled(*a, k), scaled(*b, k))),
            Eye::Track(r) => {
                let mut t = Tracker::new(shown, scaled(*r, k)).map_err(|e| format!("track {n}: {e}"))?;
                for f in since { t.step(f); }
                Seer::Track(Box::new(t))
            }
        };
        out.push((n.clone(), s));
    }
    Ok(out)
}

/// Starts a plan or swaps the running one.
pub fn fly(p: Plan) -> R<()> {
    eye::FAST.store(true, SeqCst);
    let shown = match SHOWN.lock().unwrap().clone() { Some(f) if f.at.elapsed() < Duration::from_secs(20) => f, _ => eye::small_since(Instant::now())? };
    let past = eye::past_since(shown.at);
    let ready = seers(&p, &shown, &past)?;
    let (on, hands) = { let s = S.lock().unwrap(); (s.on, s.hands) };
    // A plan that only watched has no permission to press anything, so a new one starts.
    if !on || (p.touches() && !hands) {
        // An act script or an old plan ends here.
        let run = RUN.fetch_add(1, SeqCst) + 1;
        let t = Instant::now();
        while running() && t.elapsed() < Duration::from_secs(1) { thread::sleep(Duration::from_millis(2)); }
        eye::FAST.store(true, SeqCst);
        let desk = if p.touches() { Desk::begin(&p.acts(), run)?.quick() } else { Desk::watcher(run)? };
        let mut s = S.lock().unwrap();
        s.hands = p.touches();
        (s.on, s.next, s.from, s.loops) = (true, Some((p, ready)), Some(Instant::now()), 0);
        s.delay.clear();
        drop(s);
        thread::spawn(move || {
            let r = run_loop(Arc::new(desk));
            eye::FAST.store(false, SeqCst);
            let mut s = S.lock().unwrap();
            s.on = false;
            s.woke = true;
            s.news.push(match r { Ok(m) => m, Err(e) => format!("autopilot ended: {e}") });
            drop(s);
            WAKE.notify_all();
            ui::state(ui::State::Looking);
        });
    } else {
        for a in p.acts() { if let Act::Click(..) | Act::Drag(..) = a { guard::permit_point(&a)?; } }
        S.lock().unwrap().next = Some((p, ready));
    }
    Ok(())
}

struct Keys(Vec<u16>);
impl Keys {
    fn set(&mut self, want: &[u16], desk: &Desk) -> R<()> {
        for k in self.0.clone() { if !want.contains(&k) { input::key(k, false)?; self.0.retain(|x| *x != k); } }
        for k in want { if !self.0.contains(k) { desk.typing()?; self.0.push(*k); input::key(*k, true)?; } }
        Ok(())
    }
}
impl Drop for Keys { fn drop(&mut self) { for k in &self.0 { let _ = input::key(*k, false); } } }

fn run_loop(desk: Arc<Desk>) -> R<String> {
    let mut keys = Keys(vec![]);
    let (mut plan, mut eyes): (Plan, Vec<(String, Seer)>) = (Plan::default(), vec![]);
    let (mut began, mut last) = (Instant::now(), Instant::now());
    let mut armed: Vec<bool> = vec![];
    let mut base: Vec<Option<Vec<u8>>> = vec![];
    let mut aimer = Aimer::new();
    loop {
        if let Some((p, mut new)) = S.lock().unwrap().next.take() {
            for (n, e) in &p.eyes {
                if *e == Eye::Keep { if let Some(i) = eyes.iter().position(|x| x.0 == *n) { new.push(eyes.remove(i)); } }
            }
            let missing: Vec<_> = p.eyes.iter().filter(|e| !new.iter().any(|n| n.0 == e.0)).map(|e| e.0.clone()).collect();
            if !missing.is_empty() { return Err(format!("nothing to keep for {}", missing.join(", "))) }
            armed = vec![true; p.rules.len()];
            base = vec![None; p.rules.len()];
            (plan, eyes, began) = (p, new, Instant::now());
        }
        desk.check()?;
        if began.elapsed() > Duration::from_millis(plan.ms) { return Ok("the plan ran out of time, all keys are released".into()) }
        ui::active();
        let f = eye::small_since(last + Duration::from_micros(1))?;
        last = f.at;
        let k = 1.0 / zoom(&f);
        let spots: Vec<(String, Spot)> = eyes.iter_mut().map(|(n, e)| { let s = e.step(&f); (n.clone(), Spot { x: s.x * k, y: s.y * k, ..s }) }).collect();
        let spot = |n: &str| spots.iter().find(|s| s.0 == n).map(|s| s.1).unwrap_or_default();

        let mut want = plan.hold.clone();
        for h in &plan.hands {
            match h {
                Hand::Aim(n, x, y) => {
                    let s = spot(n);
                    if s.seen { let (dx, dy) = aimer.step(s.x, s.x - x, s.y - y); if (dx, dy) != (0, 0) { input::turn(dx, dy)?; } } else { aimer.pause() }
                }
                Hand::Steer(n, x, l, r, tol) => {
                    let s = spot(n);
                    match if s.seen { tap(s.x - x, *tol, began.elapsed().as_secs_f32()) } else { 0 } { 1 => want.push(*r), -1 => want.push(*l), _ => {} }
                }
                Hand::Pointer(n) => { let s = spot(n); if s.seen { if let Ok((x, y)) = desk.to_screen(s.x as i32, s.y as i32) { input::point(x, y)?; } } }
            }
        }
        keys.set(&want, &desk)?;
        let delay = f.at.elapsed().as_secs_f32() * 1000.0;

        let mut news = vec![];
        for (i, (c, d)) in plan.rules.iter().enumerate() {
            let is = match c {
                Cond::Lost(n) => !spot(n).seen,
                Cond::Found(n) => spot(n).seen,
                Cond::Near(n, [x, y, r]) => { let s = spot(n); s.seen && (s.x - x).hypot(s.y - y) <= *r }
                Cond::Side(n, w, v) => { let s = spot(n); s.seen && match w { 0 => s.x < *v, 1 => s.x > *v, 2 => s.y < *v, _ => s.y > *v } }
                Cond::Bigger(n, v) => { let s = spot(n); s.seen && s.size >= *v }
                Cond::After(ms) => began.elapsed() >= Duration::from_millis(*ms),
                Cond::Change(r) => {
                    let r = scaled(*r, 1.0 / k).map(|v| v as i32);
                    let r = [r[0], r[1], r[2].clamp(1, f.w - r[0]), r[3].clamp(1, f.h - r[1])];
                    match &base[i] { None => { base[i] = Some(f.px.clone()); false } Some(b) => { let m = eye::diff(&f.px, b, f.w, r) > 0.03; if m { base[i] = Some(f.px.clone()); } m } }
                }
                Cond::Color(r, c, on) => {
                    let mut any = false;
                    each(&f, scaled(*r, 1.0 / k), 1, |_, _, p| any |= (0..3).all(|j| p[j].abs_diff((c >> (8 * j)) as u8) <= 28));
                    any == *on
                }
            };
            let fire = is && armed[i];
            armed[i] = !is && !matches!(c, Cond::After(_)) || armed[i] && !is;
            if !fire { continue }
            match d {
                Do::Tell(t) => news.push(t.clone()),
                Do::End => return Ok(format!("ended by the rule {c:?}")),
                Do::Script(a) => {
                    // One script at a time; steering goes on next to it.
                    if BUSY.swap(true, SeqCst) { armed[i] = true; continue }
                    let (a, desk) = (a.clone(), desk.clone());
                    thread::spawn(move || {
                        let r = input::play(&*desk, &a);
                        BUSY.store(false, SeqCst);
                        if let Err(e) = r { S.lock().unwrap().news.push(format!("script: {e}")); }
                    });
                    news.push(format!("did a script {} ms into the plan", began.elapsed().as_millis()));
                }
            }
        }
        let told = plan.rules.iter().any(|r| matches!(&r.1, Do::Tell(t) if news.contains(t)));
        let mut s = S.lock().unwrap();
        s.spots = spots;
        s.loops += 1;
        if s.delay.len() < 5000 { s.delay.push(delay); }
        let room = 20usize.saturating_sub(s.news.len());
        s.news.extend(news.into_iter().take(room));
        if told { s.woke = true; drop(s); WAKE.notify_all(); }
    }
}

/// Waits for news or until the time is up, then says what the autopilot is doing.
pub fn report(wait: u64) -> String {
    let end = Instant::now() + Duration::from_millis(wait);
    let mut s = S.lock().unwrap();
    while !s.woke && s.on {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { break }
        s = WAKE.wait_timeout(s, left).unwrap().0;
    }
    s.woke = false;
    let mut out = vec![if s.on { "autopilot is running".to_string() } else { "autopilot is off, no keys are held".into() }];
    if s.on { out.extend(s.spots.iter().map(|(n, p)| format!("{n}: {} at {:.0} {:.0}, size {:.0}%, sure {:.2}", if p.seen { "seen" } else { "LOST, last" }, p.x, p.y, p.size * 100.0, p.sure))); }
    out.extend(s.news.drain(..).map(|n| format!("- {n}")));
    let mut d = s.delay.clone();
    if d.len() > 5 {
        d.sort_by(f32::total_cmp);
        let secs = s.from.map_or(1.0, |f| f.elapsed().as_secs_f32()).max(0.1);
        if s.on { out.push(format!("{:.0} frames per second, from picture to steering {:.0} ms, slowest 5% {:.0} ms", s.loops as f32 / secs, d[d.len() / 2], d[d.len() * 95 / 100])); }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world with soft random spots, seen through a camera that can turn.
    fn world(cam: [f32; 2], light: f32, at: Instant) -> Frame {
        let (w, h) = (640, 360);
        let v = |x: i32, y: i32| { let n = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) as u32; let n = (n ^ n >> 13).wrapping_mul(1274126177); (n >> 24) as f32 };
        let mut px = Vec::with_capacity(640 * 360 * 4);
        for y in 0..h { for x in 0..w {
            let (fx, fy) = ((x as f32 + cam[0]) / 9.0 + 1000.0, (y as f32 + cam[1]) / 9.0 + 1000.0);
            let (ix, iy, tx, ty) = (fx as i32, fy as i32, fx.fract(), fy.fract());
            let g = (v(ix, iy) * (1.0 - tx) + v(ix + 1, iy) * tx) * (1.0 - ty) + (v(ix, iy + 1) * (1.0 - tx) + v(ix + 1, iy + 1) * tx) * ty;
            let g = (g * light) as u8;
            px.extend([g, g, g, 0]);
        } }
        Frame { w, h, px, at }
    }

    #[test]
    fn plans() {
        let p = parse("track a 100 100 40 40\nhold w+shift\nsteer a 640 a d 30\nwhen lost a do tell weg\nwhen near a 640 360 20 do key e; wait 100\nfor 2000").unwrap();
        assert_eq!((p.eyes.len(), p.hold.len(), p.rules.len(), p.ms), (1, 2, 2, 2000));
        assert_eq!(p.rules[0].1, Do::Tell("weg".into()));
        for bad in ["track a 1 2 3", "aim b 1 2", "color a 1 1 9 9 on 1 1 9 9", "when lost do end", "fly", "hold", "when after 5 end", "track a 0 0 5000 5"] { assert!(parse(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn follows_through_motion_and_light() {
        let t0 = Instant::now();
        let mut t = Tracker::new(&world([0.0, 0.0], 1.0, t0), [300.0, 160.0, 40.0, 40.0]).unwrap();
        for i in 1..90 {
            let cam = [i as f32 * 4.0 - (i as f32 / 8.0).sin() * 20.0, (i as f32 / 10.0).sin() * 25.0];
            if cam[0] > 280.0 { break }
            let s = t.step(&world(cam, 1.0 - i as f32 * 0.004, t0 + Duration::from_millis(16 * i)));
            assert!(s.seen && (s.x - (320.0 - cam[0])).abs() < 2.5 && (s.y - (180.0 - cam[1])).abs() < 2.5, "frame {i}: {s:?} cam {cam:?}");
        }
    }

    #[test]
    fn says_when_it_is_lost_and_finds_it_again() {
        let t0 = Instant::now();
        let at = |i: u32| t0 + Duration::from_millis(16 * i as u64);
        let mut t = Tracker::new(&world([0.0, 0.0], 1.0, t0), [300.0, 160.0, 40.0, 40.0]).unwrap();
        for i in 1..10 { let s = t.step(&world([5000.0, 900.0], 1.0, at(i))); assert!(!s.seen, "{i}: {s:?}"); }
        let s = (10..25).map(|i| t.step(&world([-60.0, 20.0], 1.0, at(i)))).last().unwrap();
        assert!(s.seen && (s.x - 380.0).abs() < 3.0, "{s:?}");
    }

    /// The camera answers late and by an amount the aimer does not know.
    #[test]
    fn aims_with_unknown_speed_and_delay() {
        for (per, late) in [(0.6f32, 2usize), (2.4, 3), (2.4, 6), (9.0, 3)] {
            let (mut a, mut x) = (Aimer::new(), 400.0f32);
            let mut way: VecDeque<f32> = vec![0.0; late].into();
            let mut worst = 0f32;
            let mut settled = 0;
            for i in 0..240 {
                way.push_back(a.step(x, x, 0.0).0 as f32);
                x -= way.pop_front().unwrap() * per;
                if x.abs() > 12.0 { settled = i + 1 }
                if i > 60 { worst = worst.max(x.abs()) }
            }
            println!("per {per} late {late}: within 12 px after {settled} frames, worst after 1 s {worst:.0} px");
            assert!(settled < 120, "per {per} late {late}: {settled}");
        }
    }

    /// A small sign with thin lines, as it comes out of the shrunken screen, while the camera swings.
    #[test]
    fn tracks_a_small_sharp_sign() {
        let t0 = Instant::now();
        let view = |cx: f32, cy: f32, at| {
            let mut px = vec![];
            for y in 0..360 { for x in 0..640 {
                let mut s = [0u32; 3];
                for j in 0..3 { for i in 0..3 {
                    let (u, v) = ((x * 3 + i) as f32 - cx, (y * 3 + j) as f32 - cy);
                    let c = if u.abs() > 32.0 || v.abs() > 32.0 { let (a, b) = ((u / 150.0).floor() as i32, (v / 120.0).floor() as i32); if u.rem_euclid(150.0) < 50.0 && v.rem_euclid(120.0) < 50.0 && (a, b) != (0, 0) { [90, 110 + ((a * 31 + b * 17).rem_euclid(70)) as u32, 70] } else { [106, 138, 122] } }
                        else if u.abs() > 28.0 || v.abs() > 28.0 { [255; 3] } else if (u - 15.0).hypot(v + 15.0) < 10.0 { [192, 48, 16] } else if (u - v).abs() < 6.0 { [0, 224, 255] } else { [32, 48, 192] };
                    for n in 0..3 { s[n] += c[n]; }
                } }
                px.extend([(s[0] / 9) as u8, (s[1] / 9) as u8, (s[2] / 9) as u8, 0]);
            } }
            Frame { w: 640, h: 360, px, at }
        };
        let mut t = Tracker::new(&view(1200.0, 420.0, t0), [389.5, 129.5, 21.0, 21.0]).unwrap();
        let (mut slow, mut x, mut y) = (Duration::ZERO, 1200.0f32, 420.0f32);
        for i in 1..160 {
            let v = if i < 60 { 26.0 } else { 9.0 };
            x += (i as f32 * 0.11).cos() * v;
            y += (i as f32 * 0.07).sin() * v * 0.4;
            let f = view(x, y, t0 + Duration::from_millis(17 * i));
            let go = Instant::now();
            let s = t.step(&f);
            slow = slow.max(go.elapsed());
            assert!(s.seen && (s.x * 3.0 - x).abs() < 9.0 && (s.y * 3.0 - y).abs() < 9.0, "{i}: {s:?} is at {} {}", x / 3.0, y / 3.0);
        }
        for i in 0..40 { t.step(&view(-900.0, 100.0, t0 + Duration::from_millis(3000 + 17 * i))); }
        let f = view(700.0, 500.0, t0 + Duration::from_millis(4000));
        let go = Instant::now();
        let s = t.step(&f);
        println!("sign: slowest {slow:?}, searching everywhere {:?}", go.elapsed());
        assert!(s.seen && (s.x * 3.0 - 700.0).abs() < 9.0, "found again: {s:?}");
    }

    #[test]
    fn follows_a_small_ball_by_color() {
        let t0 = Instant::now();
        let desk = |cx: f32, cy: f32| {
            let mut px = vec![];
            for y in 0..360 { for x in 0..640 { let on = (x as f32 - cx).hypot(y as f32 - cy) < 9.0; px.extend(if on { [32, 32, 224, 0] } else { [255, 255, 255, 0] }); } }
            Frame { w: 640, h: 360, px, at: t0 }
        };
        let b = Blob::new(&desk(200.0, 150.0), [197.0, 147.0, 6.0, 6.0], [70.0, 75.0, 360.0, 195.0]);
        for i in 0..100 {
            let (x, y) = (250.0 + (i as f32 * 0.1).sin() * 120.0, 170.0 + (i as f32 * 0.13).cos() * 70.0);
            let s = b.step(&desk(x, y));
            assert!(s.seen && (s.x - x).abs() < 1.5 && (s.y - y).abs() < 1.5, "{i}: {s:?} {x} {y}");
        }
        assert!(!b.step(&desk(-50.0, 0.0)).seen);
    }

    #[test]
    fn follows_a_road_with_keys() {
        // The road bends; keys turn the car, which moves the road in the picture.
        let (mut off, mut turn, mut sum) = (0.0f32, 0.0f32, 0.0f32);
        let t0 = Instant::now();
        let road = |c: f32, at| {
            let mut px = vec![];
            for y in 0..360 { for x in 0..640 { let on = (x as f32 - c).abs() < 20.0 + y as f32 * 0.2; let s = ((x * 7 + y * 13) % 17) as u8; px.extend(if on { [90 + s, 140 + s, 180 + s, 0] } else { [50 + s, 130 + s, 60 + s, 0] }); } }
            Frame { w: 640, h: 360, px, at }
        };
        let b = Blob::new(&road(320.0, t0), [310.0, 200.0, 20.0, 20.0], [0.0, 180.0, 640.0, 120.0]);
        for i in 0..400 {
            let s = b.step(&road(320.0 + off, t0));
            let key = tap((s.x - 320.0) * 2.0, 25.0, i as f32 / 60.0) as f32;
            turn += (key * 5.0 - turn) * 0.15;
            off += (i as f32 / 70.0).sin() * 1.8 - turn;
            sum += off.abs();
            assert!(s.seen && off.abs() < 90.0, "frame {i}: off by {off}");
        }
        println!("road: on average {:.0} of 640 px off", sum / 400.0);
    }

    #[test]
    fn catches_up_with_old_pictures() {
        // Claude's picture is 1.1 s old, the camera turned by 200 px since.
        let t0 = Instant::now();
        let past: Vec<_> = (1..25).map(|i| Arc::new(world([i as f32 * 8.3, 0.0], 1.0, t0 + Duration::from_millis(45 * i)))).collect();
        let old = world([0.0, 0.0], 1.0, t0);
        let (vw, _) = eye::view();
        let k = vw as f32 / 640.0;
        let p = Plan { eyes: vec![("a".into(), Eye::Track([400.0, 160.0, 40.0, 40.0].map(|v| (v * k) as i32)))], ..Plan::default() };
        let t = Instant::now();
        let mut s = seers(&p, &old, &past).unwrap();
        println!("caught up over {} pictures in {} ms", past.len(), t.elapsed().as_millis());
        let now = s[0].1.step(&world([24.0 * 8.3, 0.0], 1.0, t0 + Duration::from_millis(1100)));
        assert!(now.seen && (now.x - (420.0 - 24.0 * 8.3)).abs() < 3.0, "{now:?}");
    }
}
