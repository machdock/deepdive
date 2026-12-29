//! What the user sees while Claude works: status pill, drawings and questions. Also watches for real user input.
use crate::{ffi::*, gfx::Dib, guard::{self, now}, look, win::*, R};
use std::{ptr::{null, null_mut}, sync::{atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering::SeqCst}, mpsc, Mutex, Once}, time::Duration};

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum State { Looking, Acting, Waiting, Asking }
static STATE: AtomicU8 = AtomicU8::new(0);
static ACTIVE: AtomicU64 = AtomicU64::new(0);
static HOST: AtomicUsize = AtomicUsize::new(0);
/// How long the pill and the input hooks stay after the last action.
const AWAKE_MS: u64 = 10_000;

/// Shapes in real pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape { Ring(f32, f32, f32, u32), Box([f32; 4], u32), Arrow([f32; 2], [f32; 2], u32), Text(f32, f32, u32, String) }
static SHAPES: Mutex<Vec<Shape>> = Mutex::new(vec![]);
static SHAPES_END: AtomicU64 = AtomicU64::new(0);

struct Ask { title: String, body: String, buttons: Vec<String>, tx: mpsc::Sender<usize> }
static ASK: Mutex<Option<Ask>> = Mutex::new(None);
/// Time of the last mouse press that came from a real mouse.
static REAL_CLICK: AtomicU64 = AtomicU64::new(0);

const WM_DRAW: u32 = 0x8001;
const WM_ASK: u32 = 0x8002;
const WM_HOOKS: u32 = 0x8003;
const ASK_W: i32 = 520;

fn post(m: u32) { unsafe { PostMessageW(HOST.load(SeqCst) as H, m, 0, 0) }; }
pub fn state(s: State) { STATE.store(s as u8, SeqCst); guard::tell(s as u8); }
/// Shows that Claude is active and keeps the input hooks alive.
pub fn active() {
    ACTIVE.store(now(), SeqCst);
    guard::used();
    start();
    post(WM_HOOKS); // installs the hooks at once if they are off
}
/// Where the cloud and its pill sit on the screen, with some room around them.
fn badge_area() -> [i32; 4] { [(screen().0 - BADGE_W) / 2, 0, BADGE_W, 96] }
const BADGE_W: i32 = 300;

// ---- the pointer ----

static POINTER: AtomicU8 = AtomicU8::new(0);
/// Arrow, text, wait, cross, busy arrow, hand and the sizing pointers.
const POINTERS: [u32; 11] = [32512, 32513, 32514, 32515, 32650, 32649, 32642, 32643, 32644, 32645, 32646];
/// While Deepdive moves the mouse, the pointer is a dark dart with a light rim. It is drawn here, not copied from anywhere.
fn pointer(on: bool) {
    // 2 means the tools are ending: the dart never comes back in this process.
    if POINTER.load(SeqCst) == 2 { return }
    if on || POINTER.load(SeqCst) == 1 { guard::dart(on); }
    if POINTER.swap(on as u8, SeqCst) == on as u8 { return }
    if !on { unsafe { SystemParametersInfoW(0x57, 0, null_mut(), 0) }; return }
    dart_pointers();
}
// ---- the flight ----

static FLY: AtomicUsize = AtomicUsize::new(0);
/// Sets one picture for all system pointers. `None` is an invisible one, for the time the flying dart is drawn by us.
fn pointers(n: i32, picture: Option<&Dib>, hot: (u32, u32)) {
    let all = vec![0xFFu8; ((n as usize + 15) / 16 * 2) * n as usize];
    let empty = vec![0u8; (n * n * 4) as usize];
    for id in POINTERS {
        unsafe {
            let color = CreateBitmap(n, n, 1, 32, picture.map_or(empty.as_ptr(), |d| d.bytes().as_ptr()) as *const _);
            let mask = CreateBitmap(n, n, 1, 1, if picture.is_some() { null() } else { all.as_ptr() as *const _ });
            let cur = CreateIconIndirect(&IconInfo { icon: 0, x: hot.0, y: hot.1, mask, color });
            DeleteObject(color);
            DeleteObject(mask);
            if !cur.is_null() { SetSystemCursor(cur, id); }
        }
    }
}
fn dart_size() -> i32 { (unsafe { GetSystemMetrics(13) }.max(32) as f32 * 1.25) as i32 }
fn dart_pointers() {
    let n = dart_size();
    let Ok(mut d) = Dib::new(n, n) else { return };
    let c = d.canvas();
    c.clear(0);
    c.dart(n as f32 * 0.16, n as f32 * 0.14, n as f32 * 0.56, 0xFF0A0A0C, Some(0xFFFFFFFF));
    drop(c);
    // The tip of the dart is where the click goes.
    pointers(n, Some(&d), ((n as f32 * 0.13) as u32, (n as f32 * 0.11) as u32));
}
/// Flies the pointer to a place: in a low arc, slow at both ends, leaning into the way it goes, with a tail of fading dots.
/// The real pointer goes along, so programs see it move. `check` runs for every picture and ends the flight on a stop.
pub fn flight(from: (i32, i32), to: (i32, i32), check: &dyn Fn() -> R<()>) -> R<()> {
    let (dx, dy) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
    let far = dx.hypot(dy);
    if far < 24.0 { return Ok(()) }
    let win = FLY.load(SeqCst) as H;
    let secs = (far / 900.0).clamp(0.45, 1.0);
    // The arc bends towards the top of the screen.
    let bend = ((from.0 + to.0) as f32 / 2.0, (from.1 + to.1) as f32 / 2.0 - (far * 0.22).min(110.0));
    let at = |t: f32| {
        let p = (t / secs).clamp(0.0, 1.0);
        let e = if p < 0.5 { 4.0 * p * p * p } else { 1.0 - (-2.0 * p + 2.0).powi(3) / 2.0 };
        let q = 1.0 - e;
        (q * q * from.0 as f32 + 2.0 * q * e * bend.0 + e * e * to.0 as f32, q * q * from.1 as f32 + 2.0 * q * e * bend.1 + e * e * to.1 as f32)
    };
    // The dart is ours to draw only while the system pointer is the dart. Otherwise the user's own pointer stays as it is.
    let ours = POINTER.load(SeqCst) == 1 && !win.is_null();
    let n = dart_size();
    if ours { pointers(n, None, (0, 0)); }
    let size = n as f32 * 0.56;
    let tint = look::TINTS[guard::GEMINI.load(SeqCst) as usize][1] & 0xFFFFFF;
    let start = std::time::Instant::now();
    let mut result = Ok(());
    loop {
        let t = start.elapsed().as_secs_f32();
        if t >= secs { break }
        if let Err(e) = check() { result = Err(e); break }
        let (x, y) = at(t);
        if let Err(e) = crate::input::point(x.round() as i32, y.round() as i32) { result = Err(e); break }
        if ours {
            let p = t / secs;
            let wave = (std::f32::consts::PI * p).sin();
            // The dart points up and to the left by itself. It leans towards where it flies, at most 40 degrees.
            let (ax, ay) = at(t + 0.016);
            let mut lean = (ay - y).atan2(ax - x) - (-0.75 * std::f32::consts::PI);
            while lean > std::f32::consts::PI { lean -= std::f32::consts::TAU; }
            while lean < -std::f32::consts::PI { lean += std::f32::consts::TAU; }
            let lean = lean.clamp(-0.7, 0.7) * wave;
            let dots: Vec<(f32, f32)> = (1..=12).map(|i| at(t - i as f32 * 0.022)).collect();
            let room = size * 1.6 + 12.0;
            let (mut l, mut tp, mut r, mut b) = (x - 12.0, y - 12.0, x + room, y + room);
            for d in &dots { l = l.min(d.0 - 6.0); tp = tp.min(d.1 - 6.0); r = r.max(d.0 + size); b = b.max(d.1 + size); }
            let (ox, oy) = (l.floor() as i32 - 8, tp.floor() as i32 - 8);
            if let Ok(mut d) = Dib::new((r - l) as i32 + 24, (b - tp) as i32 + 24) {
                let c = d.canvas();
                c.clear(0);
                for (i, dot) in dots.iter().enumerate() {
                    if t - (i + 1) as f32 * 0.022 < 0.0 { break }
                    let f = i as f32 / 11.0;
                    let a = ((0.45 * (1.0 - f)) * 255.0) as u32;
                    c.disc(a << 24 | tint, dot.0 - ox as f32 + size * 0.42, dot.1 - oy as f32 + size * 0.42, (7.0 - 6.0 * f) / 2.0 * (n as f32 / 40.0).max(1.0));
                }
                c.dart_at(x - ox as f32 + 1.0, y - oy as f32 + 1.0, size * (1.0 + 0.12 * wave), lean, 0xFF0A0A0C, Some(0xFFFFFFFF));
                drop(c);
                show(win, &d, ox, oy);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    if ours {
        unsafe { ShowWindow(win, 0) };
        // If the dart was taken away meanwhile, the user's own pointers are back already and stay.
        if POINTER.load(SeqCst) == 1 { dart_pointers(); } else { own_pointers(); }
    }
    result
}

/// At the end of the tools: the dart must not stay.
pub fn pointers_back() { if POINTER.swap(2, SeqCst) == 1 { guard::dart(false); unsafe { SystemParametersInfoW(0x57, 0, null_mut(), 0) }; } }
/// Gives the user's own mouse pointers back. Windows reads them again from the user's settings, so this is always safe.
pub fn own_pointers() { unsafe { SystemParametersInfoW(0x57, 0, null_mut(), 0) }; }

fn start() {
    // Measuring on a picture instead of the screen shows nothing on the screen.
    if std::env::var_os("DEEPDIVE_SCENE").is_some() { return }
    static START: Once = Once::new();
    START.call_once(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || run(tx));
        let _ = rx.recv_timeout(Duration::from_secs(5));
    });
}

pub fn draw(shapes: Vec<Shape>, secs: u64) {
    active();
    *SHAPES.lock().unwrap() = shapes;
    SHAPES_END.store(now() + secs * 1000, SeqCst);
    post(WM_DRAW);
}

/// Shows a question. Only a real mouse or keyboard can answer it, never Claude's own input.
pub fn ask(title: &str, body: &str, buttons: &[&str]) -> R<usize> {
    active();
    let (tx, rx) = mpsc::channel();
    *ASK.lock().unwrap() = Some(Ask { title: title.into(), body: body.into(), buttons: buttons.iter().map(|s| s.to_string()).collect(), tx });
    state(State::Asking);
    post(WM_ASK);
    let mut got = Err("the user did not answer the question on the screen. Ask in the chat instead.".to_string());
    for _ in 0..450 {
        ACTIVE.store(now(), SeqCst);
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(i) => { got = Ok(i); break }
            Err(_) if guard::stopped() && title != crate::lang::t("Gestoppt") => { got = Err("STOPPED by the user. Wait until the user writes.".into()); break }
            Err(_) => {}
        }
    }
    *ASK.lock().unwrap() = None;
    post(WM_ASK);
    state(State::Looking);
    guard::USER_AT.store(0, SeqCst); // the answer itself is not a takeover
    got
}
fn answer(i: usize) {
    if let Some(a) = &*ASK.lock().unwrap() { if i < a.buttons.len() { let _ = a.tx.send(i); } }
}

// ---- hooks ----

thread_local! {
    static HOOKS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
    static MOVED: std::cell::Cell<(i32, u64)> = const { std::cell::Cell::new((0, 0)) };
    static ESC: std::cell::Cell<(u64, bool)> = const { std::cell::Cell::new((0, false)) };
}

extern "system" fn on_mouse(n: i32, w: usize, l: isize) -> isize {
    let m = unsafe { &*(l as *const MouseHook) };
    if n == 0 && m.flags & 3 == 0 {
        if w == 0x200 {
            // Ignore the tiny jitter of a mouse that nobody touches.
            let mut p = Point::default();
            unsafe { GetCursorPos(&mut p) };
            let (sum, from) = MOVED.get();
            let sum = if now() > from + 400 { 0 } else { sum } + (m.pt.x - p.x).abs() + (m.pt.y - p.y).abs();
            MOVED.set((sum, if sum == 0 || now() > from + 400 { now() } else { from }));
            if sum >= 25 { guard::USER_AT.store(now(), SeqCst); }
        } else {
            guard::USER_AT.store(now(), SeqCst);
            if w == 0x201 {
                REAL_CLICK.store(now(), SeqCst);
                // Clicks go through the cloud while Deepdive steers. A real click on it means stop, and the program below never gets it.
                let [x, y, bw, bh] = badge_area();
                let steering = if guard::PANEL.load(SeqCst) { guard::steering() } else { now() < ACTIVE.load(SeqCst) + AWAKE_MS && ASK.lock().unwrap().is_none() };
                if steering && m.pt.x >= x + 60 && m.pt.x < x + bw - 60 && m.pt.y >= y && m.pt.y < y + bh - 14 { guard::stop(); return 1 }
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), n, w, l) }
}
extern "system" fn on_key(n: i32, w: usize, l: isize) -> isize {
    let k = unsafe { &*(l as *const KeyHook) };
    if n == 0 && k.flags & 0x12 == 0 {
        let down = w == 0x100 || w == 0x104;
        guard::USER_AT.store(now(), SeqCst);
        if k.vk == 0x13 && down { guard::stop(); }
        if k.vk == 0x1B {
            let (last, held) = ESC.get();
            if down && !held {
                if now() < last + 500 { guard::stop(); }
                ESC.set((now(), true));
            } else if !down { ESC.set((last, false)); }
        }
        if (0x78..=0x7A).contains(&k.vk) && ASK.lock().unwrap().as_ref().is_some_and(|a| (k.vk - 0x78) < a.buttons.len() as u32) {
            if down { answer(k.vk as usize - 0x78); }
            return 1; // the program behind does not get this key
        }
    }
    unsafe { CallNextHookEx(null_mut(), n, w, l) }
}
fn hooks(on: bool) {
    let h = HOOKS.get();
    unsafe {
        if on && h[0] == 0 {
            let m = GetModuleHandleW(null());
            HOOKS.set([SetWindowsHookExW(14, on_mouse, m, 0) as usize, SetWindowsHookExW(13, on_key, m, 0) as usize]);
        } else if !on && h[0] != 0 {
            for x in h { UnhookWindowsHookEx(x as H); }
            HOOKS.set([0; 2]);
        }
    }
}

// ---- windows ----

struct Wins { pill: H, board: H, ask: H, tick: u64, last: (u8, bool), hits: Vec<[f32; 4]> }
static WINS: Mutex<Option<Wins>> = Mutex::new(None);
unsafe impl Send for Wins {}

/// Puts a picture with transparency on the screen.
fn show(h: H, d: &Dib, x: i32, y: i32) {
    unsafe {
        GdiFlush();
        UpdateLayeredWindow(h, null_mut(), &Point { x, y }, &Point { x: d.w, y: d.h }, d.dc, &Point::default(), 0, &[0, 0, 255, 1], 2);
        ShowWindow(h, 8); // without taking the focus
        SetWindowPos(h, -1, 0, 0, 0, 0, 0x13);
    }
}

fn pill(w: &mut Wins) {
    let on = now() < ACTIVE.load(SeqCst) + AWAKE_MS;
    hooks(on);
    let s = STATE.load(SeqCst);
    let stopped = guard::stopped();
    let panel = guard::PANEL.load(SeqCst);
    // The dart shows only while Deepdive really has the mouse, never while the user moves it or is asked something.
    pointer(on && !stopped && s < 2 && (!panel || guard::steering()) && now() > guard::USER_AT.load(SeqCst) + 1200);
    // With the small window, its own cloud shows what goes on.
    if !on || panel {
        if w.last.0 != 255 { unsafe { ShowWindow(w.pill, 0) }; w.last.0 = 255; }
        return
    }
    w.tick += 1;
    w.last = (s, stopped);
    let text = match s {
        _ if stopped => crate::lang::t("Gestoppt"),
        1 => crate::lang::t("Arbeitet"),
        2 => crate::lang::t("Du bist dran"),
        3 => crate::lang::t("Frage an dich"),
        _ => crate::lang::t("Schaut zu"),
    };
    let [x, y, bw, bh] = badge_area();
    let Ok(mut d) = Dib::new(bw, bh) else { return };
    let c = d.canvas();
    c.clear(0);
    look::badge(&c, bw as f32 / 2.0, 10.0, text, guard::GEMINI.load(SeqCst) as usize, if stopped || s >= 2 { 0.15 } else { 1.0 }, (w.tick % 40) as f32 / 40.0, s == 1 && !stopped, 1.0, look::v2());
    drop(c);
    show(w.pill, &d, x, y);
}

fn board(w: &Wins) {
    let s = SHAPES.lock().unwrap().clone();
    if s.is_empty() { unsafe { ShowWindow(w.board, 0) }; return }
    let (sw, sh) = screen();
    let Ok(mut d) = Dib::new(sw, sh) else { return };
    let c = d.canvas();
    c.clear(0);
    for x in &s {
        match x {
            Shape::Ring(x, y, r, k) => { c.ring(0x60000000, *x, *y, *r, 8.0); c.ring(*k, *x, *y, *r, 4.5); }
            Shape::Box(r, k) => { c.frame(0x60000000, *r, 8.0, 8.0); c.frame(*k, *r, 8.0, 4.5); }
            Shape::Arrow(a, b, k) => { c.line(0x60000000, *a, *b, 9.0, true); c.line(*k, *a, *b, 5.5, true); }
            Shape::Text(x, y, k, t) => {
                let room = (sw as f32 - x - 24.0).clamp(80.0, 520.0);
                let (tw, th) = c.text(0, [0.0, 0.0, room, 900.0], 20.0, false, t);
                c.fill(0xF41E1E20, [*x, *y, tw + 24.0, th + 16.0], 10.0);
                c.fill(*k, [*x, *y + 8.0, 4.0, th], 2.0);
                c.text(0xFFF4F6F8, [x + 12.0, y + 8.0, tw + 4.0, th + 4.0], 20.0, false, t);
            }
        }
    }
    drop(c);
    show(w.board, &d, 0, 0);
}

fn question(w: &mut Wins) {
    let a = ASK.lock().unwrap();
    let Some(a) = &*a else { unsafe { ShowWindow(w.ask, 0) }; return };
    let width = ASK_W as f32;
    let need = Dib::new(8, 8).map(|mut d| d.canvas().text(0, [0.0, 0.0, width - 56.0, 900.0], 15.0, false, &a.body).1).unwrap_or(60.0).min(320.0);
    let hh = need + 150.0;
    let Ok(mut d) = Dib::new(ASK_W, hh as i32) else { return };
    let c = d.canvas();
    c.clear(0);
    c.fill(0xFC1E1E20, [4.0, 4.0, width - 8.0, hh - 8.0], 16.0);
    c.frame(0x40FFFFFF, [4.0, 4.0, width - 8.0, hh - 8.0], 16.0, 1.0);
    if look::v2() { c.orb(36.0, 34.0, 15.0, look::TINTS[guard::GEMINI.load(SeqCst) as usize], 0.3, 0.3) } else { c.cloud(36.0, 34.0, 13.0, look::TINTS[guard::GEMINI.load(SeqCst) as usize], 1.0, 0.3) }
    c.text(0xFFFFFFFF, [56.0, 21.0, width - 80.0, 30.0], 18.0, true, &a.title);
    c.text(0xFFD5DBE2, [26.0, 60.0, width - 52.0, need + 6.0], 15.0, false, &a.body);
    let n = a.buttons.len() as f32;
    let bw = (width - 52.0 - (n - 1.0) * 10.0) / n;
    w.hits.clear();
    for (i, b) in a.buttons.iter().enumerate() {
        let r = [26.0 + i as f32 * (bw + 10.0), hh - 68.0, bw, 42.0];
        let v2 = look::v2();
        c.fill(if !v2 { if i == 0 { 0xFF0A6FE8 } else { 0xFF48484C } } else if i == 0 { 0xFFF3F3F3 } else { 0xFF2C2C30 }, r, if v2 { 21.0 } else { 10.0 });
        let t = format!("{b}  (F{})", 9 + i);
        let (tw, th) = c.text(0, [0.0, 0.0, 400.0, 40.0], 14.0, true, &t);
        c.text(if v2 && i == 0 { 0xFF0D0D0D } else { 0xFFFFFFFF }, [r[0] + (bw - tw) / 2.0, r[1] + (42.0 - th) / 2.0, tw + 6.0, th + 2.0], 14.0, true, &t);
        w.hits.push(r);
    }
    drop(c);
    show(w.ask, &d, (screen().0 - ASK_W) / 2, 104);
}

extern "system" fn proc_(h: H, m: u32, wp: usize, l: isize) -> isize {
    let with = |f: &dyn Fn(&mut Wins)| if let Ok(mut g) = WINS.try_lock() { if let Some(w) = &mut *g { f(w) } };
    match m {
        0x113 => with(&|w| {
            pill(w);
            let e = SHAPES_END.load(SeqCst);
            if e != 0 && now() > e { SHAPES_END.store(0, SeqCst); SHAPES.lock().unwrap().clear(); board(w); }
        }),
        0x8001 => with(&|w| board(w)),
        0x8002 => with(&|w| question(w)),
        0x8003 => hooks(true),
        0x21 => return 3, // a click does not take the focus from the program
        0x201 => {
            let (x, y) = ((l & 0xFFFF) as i16 as f32, (l >> 16 & 0xFFFF) as i16 as f32);
            // Claude's own clicks never answer a question.
            if now() < REAL_CLICK.load(SeqCst) + 300 {
                with(&|w| if h == w.ask { if let Some(i) = w.hits.iter().position(|r| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]) { answer(i) } });
            }
        }
        _ => return unsafe { DefWindowProcW(h, m, wp, l) },
    }
    0
}

fn run(ready: mpsc::Sender<()>) {
    unsafe {
        let (inst, name) = (GetModuleHandleW(null()), wide("DeepdiveOverlay"));
        RegisterClassW(&WndClass { style: 0, proc_, cls_extra: 0, wnd_extra: 0, inst, icon: null_mut(), cursor: LoadCursorW(null_mut(), 32512), brush: null_mut(), menu: null(), name: name.as_ptr() });
        // Layered, topmost, no taskbar button, never focused; the first two also let clicks through.
        let make = |through: u32| {
            let h = CreateWindowExW(0x08080088 | through, name.as_ptr(), wide(crate::NAME).as_ptr(), 0x80000000, 0, 0, 10, 10, null_mut(), null_mut(), inst, null());
            // Claude does not see its own overlay. The variable is for taking pictures of it while testing.
            if std::env::var_os("DEEPDIVE_SHOW_OVERLAY").is_none() { SetWindowDisplayAffinity(h, 0x11); }
            h
        };
        FLY.store(make(0x20) as usize, SeqCst);
        let w = Wins { pill: make(0x20), board: make(0x20), ask: make(0), tick: 0, last: (255, false), hits: vec![] };
        HOST.store(w.pill as usize, SeqCst);
        SetTimer(w.pill, 1, 50, null());
        *WINS.lock().unwrap() = Some(w);
        let _ = ready.send(());
        let mut m: Msg = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
    }
}

#[cfg(test)]
mod flying {
    use super::*;
    /// Flies the real pointer over the screen a few times, to look at it. Only by hand: cargo test flies -- --ignored
    #[test]
    #[ignore]
    fn flies() {
        start();
        std::thread::sleep(Duration::from_millis(400));
        POINTER.store(1, SeqCst);
        dart_pointers();
        let mut at = (400, 800);
        crate::input::point(at.0, at.1).unwrap();
        for to in [(1500, 700), (900, 150), (300, 300), (360, 340), (1000, 560)] {
            let t = std::time::Instant::now();
            flight(at, to, &|| Ok(())).unwrap();
            println!("{at:?} -> {to:?} in {} ms", t.elapsed().as_millis());
            at = to;
            std::thread::sleep(Duration::from_millis(350));
        }
        POINTER.store(0, SeqCst);
        own_pointers();
    }
}
