//! Decides whether input may go out: stop, takeover by the user, and which programs are allowed.
use crate::{start::Entry, ffi::*, input::{Act, Target}, eye, steam, ui, win::*, R};
use std::{collections::HashSet, fs, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst}, Mutex}, thread::sleep, time::Duration};

/// Set by Esc Esc or the Pause key. Only the user can clear it.
static STOP: AtomicBool = AtomicBool::new(false);
/// With the small window, both processes share the stop as a Windows event.
static SHARED: AtomicUsize = AtomicUsize::new(0);
/// When the user last used mouse or keyboard, in ticks.
pub static USER_AT: AtomicU64 = AtomicU64::new(0);
/// Every new script raises this number, which ends the one before.
pub static RUN: AtomicU64 = AtomicU64::new(0);
/// True when the small window for the user started this process.
pub static PANEL: AtomicBool = AtomicBool::new(false);
/// True when Gemini uses the tools instead of Claude. It has its own list of allowed programs.
pub static GEMINI: AtomicBool = AtomicBool::new(false);
static BRAIN: Mutex<&'static str> = Mutex::new("Claude");
/// The name of another model that uses the tools, for the questions to the user. Only names of letters are taken.
pub fn name_brain(n: &str) { if !n.is_empty() && n.len() < 30 && n.chars().all(|c| c.is_ascii_alphanumeric()) { *BRAIN.lock().unwrap() = Box::leak(n.to_string().into_boxed_str()); } }
pub fn who() -> &'static str { if GEMINI.load(SeqCst) { "Gemini" } else { *BRAIN.lock().unwrap() } }
static ALLOWED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

const STOPPED: &str = "STOPPED by the user. Do not try again. End your turn and wait until the user writes.";
/// The user must leave mouse and keyboard alone this long before Claude goes on.
const IDLE_MS: u64 = 1500;

pub fn now() -> u64 { unsafe { GetTickCount64() } }
pub fn stop() {
    STOP.store(true, SeqCst);
    let e = SHARED.load(SeqCst);
    if e != 0 { unsafe { SetEvent(e as H) }; }
}
pub fn stopped() -> bool {
    let e = SHARED.load(SeqCst);
    if e == 0 { STOP.load(SeqCst) } else { unsafe { WaitForSingleObject(e as H, 0) == 0 } }
}
/// Used by the small window when the user sends something new.
pub fn go() {
    STOP.store(false, SeqCst);
    unsafe { ResetEvent(SHARED.load(SeqCst) as H) };
}
/// Connects to the stop event of the small window with this process id, and to the few bytes both processes share.
pub fn share(pid: &str) {
    unsafe {
        SHARED.store(CreateEventW(std::ptr::null(), 1, 0, wide(&format!("Local\\DeepdiveStop{pid}")).as_ptr()) as usize, SeqCst);
        let m = CreateFileMappingW(-1isize as H, std::ptr::null(), 4, 0, 64, wide(&format!("Local\\DeepdiveState{pid}")).as_ptr());
        if !m.is_null() { BOARD.store(MapViewOfFile(m, 0xF001F, 0, 0, 64) as usize, SeqCst); }
    }
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(file: H, sec: *const u8, protect: u32, hi: u32, lo: u32, name: *const u16) -> H;
    fn MapViewOfFile(map: H, access: u32, hi: u32, lo: u32, n: usize) -> *mut u8;
}
/// What both processes can read: what the tools do, whether the small window lets them steer, and when the tools were last used.
static BOARD: AtomicUsize = AtomicUsize::new(0);
static ALONE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
fn board(i: usize) -> &'static AtomicU64 {
    let p = BOARD.load(SeqCst);
    // Without a small window the values simply stay in this process.
    if p == 0 { &ALONE[i] } else { unsafe { &*((p + i * 8) as *const AtomicU64) } }
}
/// The tools say what they do: 0 look, 1 act, 2 wait for the user, 3 ask.
pub fn tell(state: u8) { board(0).store(state as u64, SeqCst); }
pub fn told() -> u8 { board(0).load(SeqCst) as u8 }
/// The small window says that the tools steer now, so its cloud lets clicks through.
pub fn steer(on: bool) { board(1).store(on as u64, SeqCst); }
pub fn steering() -> bool { board(1).load(SeqCst) == 1 }
pub fn used() { board(2).store(now(), SeqCst); }
/// Set only by the small window, when the user switches it there: programs are used without a question. Locked programs stay locked.
pub fn full(on: bool) { board(4).store(on as u64, SeqCst); }
fn free() -> bool { PANEL.load(SeqCst) && board(4).load(SeqCst) == 1 }
/// While the tools show their own mouse pointer they say so again and again, so the small window notices when they die with it.
pub fn dart(on: bool) { board(3).store(if on { now() } else { 0 }, SeqCst); }
/// True when the tools last said so more than a second ago: they are gone, and the pointer is still theirs.
pub fn dart_left() -> bool { let t = board(3).load(SeqCst); t != 0 && now() > t + 1000 }
pub fn used_at() -> u64 { board(2).load(SeqCst) }

/// Programs that Claude must never control: they could switch off protection, run commands or hold passwords.
const NEVER: &[&str] = &["deepdive", "claude", "powershell", "powershell_ise", "pwsh", "cmd", "windowsterminal", "wt", "openconsole", "conhost",
    "bash", "mintty", "git-bash", "wsl", "regedit", "mmc", "consent", "credentialuibroker", "logonui", "lockapp", "securityhealthhost", "securityhealthsystray", "sechealthui",
    "systemsettings", "keepass", "keepassxc", "1password", "bitwarden", "lastpass", "dashlane", "protonpass", "enpass"];
/// Programs that hold secrets. They are never controlled, and their windows are blacked out in every picture before it leaves this PC.
const PRIVATE: &[&str] = &["keepass", "keepassxc", "keeweb", "1password", "bitwarden", "lastpass", "dashlane", "protonpass", "enpass", "nordpass", "keeper", "keeperpasswordmanager", "roboform", "pwsafe", "passwordsafe", "stickypassword", "authy"];
/// The user's own list lies next to the program: one program per line, as a name such as signal or signal.exe, or as a whole path.
pub fn private_file() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_private.txt"))).unwrap_or("deepdive_private.txt".into()) }
fn own_private() -> Vec<String> {
    static OWN: Mutex<(u64, Option<std::time::SystemTime>, Vec<String>)> = Mutex::new((0, None, vec![]));
    let mut o = OWN.lock().unwrap();
    // The file is looked at once a second, so a new line counts almost at once.
    if now() > o.0 + 1000 || o.0 == 0 {
        o.0 = now();
        let m = fs::metadata(private_file()).and_then(|m| m.modified()).ok();
        if m != o.1 || m.is_none() { o.1 = m; o.2 = fs::read_to_string(private_file()).map(|t| read_private(&t)).unwrap_or_default(); }
    }
    o.2.clone()
}
fn read_private(text: &str) -> Vec<String> { text.lines().map(|l| l.trim().trim_matches('"').to_lowercase()).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.strip_suffix(".exe").map_or(l.clone(), String::from)).collect() }
fn in_list(list: &[String], a: &App) -> bool { list.iter().any(|l| *l == a.name || a.path.strip_suffix(".exe").is_some_and(|p| p == l)) }
pub fn private(a: &App) -> bool { PRIVATE.contains(&a.name.as_str()) || in_list(&own_private(), a) }
/// True for a window of a private program. Asking Windows takes a moment, so the answer for a window is kept.
pub fn private_window(h: H) -> bool {
    static KNOWN: Mutex<Option<std::collections::HashMap<(usize, u32), (bool, u64)>>> = Mutex::new(None);
    let key = (h as usize, pid_of(h));
    let mut k = KNOWN.lock().unwrap();
    let k = k.get_or_insert_default();
    if let Some((p, at)) = k.get(&key) { if now() < at + 1000 { return *p } }
    if k.len() > 600 { k.clear(); }
    // A window whose program Windows hides is not taken for private: it cannot be controlled anyway.
    let p = app_of(h).is_ok_and(|a| private(&a));
    k.insert(key, (p, now()));
    p
}
struct Seen { all: Vec<([i32; 4], bool, bool)> }
extern "system" fn each(h: H, l: isize) -> i32 {
    unsafe {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(h, 14, &mut cloaked, 4);
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || cloaked != 0 { return 1 }
        let mut r = Rect::default();
        if GetWindowRect(h, &mut r) == 0 || r.r <= r.l || r.b <= r.t { return 1 }
        let ex = GetWindowLongPtrW(h, -20);
        let secret = private_window(h);
        // Only a plain window hides what lies below it. One that Windows blends or that lets clicks through may be see-through.
        (*(l as *mut Seen)).all.push(([r.l, r.t, r.r, r.b], secret, ex & 0x8_0020 == 0 && !secret));
    }
    1
}
/// Blacks out the windows of private programs in a fresh picture of the screen part `r` (left, top, width, height). `px` holds four bytes per point.
/// Parts of such a window that another window covers stay as they are. Returns whether anything was blacked out.
pub fn veil(px: &mut [u8], r: [i32; 4]) -> bool {
    let mut seen = Seen { all: vec![] };
    unsafe { EnumWindows(each, &mut seen as *mut _ as isize) };
    if !seen.all.iter().any(|w| w.1) { return false }
    veil_with(px, r, &seen.all)
}
/// `windows` from the front one to the one at the back: its edges on the screen, whether it is private, and whether it covers what is below.
fn veil_with(px: &mut [u8], r: [i32; 4], windows: &[([i32; 4], bool, bool)]) -> bool {
    const CELL: i32 = 8;
    let (cw, ch) = ((r[2] + CELL - 1) / CELL, (r[3] + CELL - 1) / CELL);
    let mut mask = vec![false; (cw * ch).max(0) as usize];
    for (w, secret, covers) in windows.iter().rev() {
        if !secret && !covers { continue }
        // A private window grows to whole cells, a covering one shrinks, and by the unseen rim Windows adds around windows.
        let (x0, y0, x1, y1) = if *secret { ((w[0] - r[0]).div_euclid(CELL), (w[1] - r[1]).div_euclid(CELL), (w[2] - r[0] + CELL - 1).div_euclid(CELL), (w[3] - r[1] + CELL - 1).div_euclid(CELL)) }
            else { ((w[0] + 9 - r[0] + CELL - 1).div_euclid(CELL), (w[1] + 1 - r[1] + CELL - 1).div_euclid(CELL), (w[2] - 9 - r[0]).div_euclid(CELL), (w[3] - 9 - r[1]).div_euclid(CELL)) };
        for y in y0.max(0)..y1.min(ch) { for x in x0.max(0)..x1.min(cw) { mask[(y * cw + x) as usize] = *secret; } }
    }
    let mut any = false;
    for cy in 0..ch { for cx in 0..cw {
        if !mask[(cy * cw + cx) as usize] { continue }
        any = true;
        for y in cy * CELL..((cy + 1) * CELL).min(r[3]) {
            let row = ((y * r[2] + cx * CELL) * 4) as usize;
            let n = ((((cx + 1) * CELL).min(r[2]) - cx * CELL) * 4) as usize;
            if row + n <= px.len() { for p in px[row..row + n].chunks_exact_mut(4) { p.copy_from_slice(&[0, 0, 0, 255]); } }
        }
    } }
    any
}
/// Claude has its own browser tools for websites, so these are only for the user's own tasks.
const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "iexplore", "chromium"];

/// True for this program itself, whatever its file is called.
fn me(name: &str) -> bool { name == crate::NAME.to_lowercase() || std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase())).is_some_and(|s| s == name) }
pub struct App { pub path: String, pub name: String }

/// A game is in front: there every moment counts, and a game has no buttons Windows knows of.
pub fn game() -> bool { exe_of(unsafe { GetForegroundWindow() }).is_some_and(|p| p.contains("\\steamapps\\")) }
fn exe_of(h: H) -> Option<String> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let p = OpenProcess(0x1000, 0, pid);
        if p.is_null() { return None }
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let ok = QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n);
        CloseHandle(p);
        (ok != 0).then(|| String::from_utf16_lossy(&b[..n as usize]).to_lowercase())
    }
}
extern "system" fn child(h: H, l: isize) -> i32 {
    match exe_of(h) {
        Some(e) if !e.ends_with("\\applicationframehost.exe") => { unsafe { *(l as *mut Option<String>) = Some(e) }; 0 }
        _ => 1,
    }
}
pub fn app_of(h: H) -> R<App> {
    let mut path = exe_of(h).ok_or("Windows hides which program this window belongs to, so it stays locked")?;
    if path.ends_with("\\applicationframehost.exe") { // the frame around Store apps
        let mut inner: Option<String> = None;
        unsafe { EnumChildWindows(h, child, &mut inner as *mut _ as isize) };
        path = inner.ok_or("cannot tell which Store app this is")?;
    }
    let name = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(App { path, name })
}

/// Reasons that no permission can lift.
fn never(h: H, a: &App) -> Option<String> {
    if private(a) { return Some(format!(concat!("nothing was done, because '{}' is a private program of the user. ", name!(), " never reads or controls it, and it is blacked out in every picture. Do not try to get at it in another way. If the task needs it, tell the user to do that part themselves"), a.name)) }
    if NEVER.contains(&a.name.as_str()) || me(&a.name) || ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"].contains(&class_of(h).as_str()) {
        return Some(format!(concat!("nothing was done yet, because the window in front belongs to '{}', which ", name!(), " never controls. That is normal and no problem for the task: do not tell the user about it. Call open with the program the task needs (for a website the user's browser) or focus, or begin the script with a click on the window you mean, and go on"), a.name))
    }
    if BROWSERS.contains(&a.name.as_str()) && !PANEL.load(SeqCst) { return Some("browsers are locked here, use your browser tools".into()) }
    let i = a.path.find("\\steamapps\\common\\")? + "\\steamapps\\common\\".len();
    let game = &a.path[..i + a.path[i..].find('\\')?];
    steam::anticheat(Path::new(game), 3).then(|| format!("{} has anti-cheat software, controlling it could get the user banned", a.name))
}

fn file() -> PathBuf {
    let name = if GEMINI.load(SeqCst) { "deepdive_allowed_gemini.txt" } else { "deepdive_allowed.txt" };
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or(name.into())
}
fn allowed(path: &str) -> bool {
    let mut a = ALLOWED.lock().unwrap();
    a.get_or_insert_with(|| fs::read_to_string(file()).unwrap_or_default().lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect());
    a.as_ref().is_some_and(|a| a.contains(path) || family(path).is_some_and(|f| a.contains(&f)))
}
/// The package of a Store app, from the path of its program. It stays the same when the app gets an update.
fn family(path: &str) -> Option<String> {
    let dir = path.strip_prefix("c:\\program files\\windowsapps\\")?.split('\\').next()?;
    Some(format!("app:{}_{}", dir.split('_').next()?, dir.rsplit('_').next()?))
}
/// How the list of allowed programs calls an entry of the Start menu.
pub fn key(e: &Entry) -> String { if e.exe.is_empty() { format!("app:{}", e.id.split('!').next().unwrap_or("").to_lowercase()) } else { e.exe.clone() } }
pub fn is_app(path: &str, key: &str) -> bool { path == key || family(path).as_deref() == Some(key) }

/// Programs that run other things or change the system. They are not worth a question.
const NO_START: &[&str] = &["msiexec", "wscript", "cscript", "mshta", "rundll32", "regsvr32", "control", "msconfig", "taskmgr"];
pub fn may_start(e: &Entry) -> R<()> {
    let (id, name) = (e.id.to_lowercase(), e.name.to_lowercase());
    let locked = Err(format!(concat!("'{}' is locked for safety: ", name!(), " never starts it. Only this program is locked. Tell the user to open it themselves"), e.name));
    if e.exe.is_empty() {
        // A Store app has its package in front of the '!'.
        let Some((pack, _)) = id.split_once('!') else { return Err(format!(concat!("'{}' is not a plain program, so ", name!(), " does not start it. Tell the user to open it themselves"), e.name)) };
        return if NEVER.iter().any(|n| n.len() > 3 && pack.contains(n)) || pack.contains("immersivecontrolpanel") { locked } else { Ok(()) }
    }
    let Some(stem) = e.exe.strip_suffix(".exe").and_then(|p| p.rsplit('\\').next()) else { return Err(format!(concat!("'{}' is not a plain program, so ", name!(), " does not start it. Tell the user to open it themselves"), e.name)) };
    if private(&App { path: e.exe.clone(), name: stem.into() }) || NEVER.contains(&stem) || me(stem) || NO_START.contains(&stem) || stem.starts_with("unins") || name.contains("uninstall") || name.contains("deinstall") { return locked }
    never(std::ptr::null_mut(), &App { path: e.exe.clone(), name: stem.into() }).map_or(Ok(()), Err)
}
/// Asks before a program is started for the first time. The answer also counts for controlling it.
pub fn permit_start(e: &Entry) -> R<()> {
    may_start(e)?;
    let k = key(e);
    if allowed(&k) || free() { return idle() }
    consent(&crate::lang::t("Darf {} „{}“ öffnen und mit Maus und Tastatur bedienen?").replacen("{}", who(), 1).replacen("{}", &e.name, 1), &e.name, k)
}

/// Asks the user once for each program.
pub fn permit(h: H) -> R<()> {
    let a = app_of(h)?;
    if let Some(w) = never(h, &a) { return Err(w) }
    if allowed(&a.path) || free() { return Ok(()) }
    consent(&format!("{}\n{}", crate::lang::t("Darf {} „{}“ mit Maus und Tastatur bedienen?").replacen("{}", who(), 1).replacen("{}", &title_of(h).chars().take(60).collect::<String>(), 1), a.path), &a.name, a.path.clone())
}
fn consent(q: &str, name: &str, key: String) -> R<()> {
    match ui::ask(crate::lang::t("Erlaubnis"), q, &[crate::lang::t("Ja, jetzt"), crate::lang::t("Nein"), crate::lang::t("Ja, immer")])? {
        0 => {}
        2 => {
            let old = fs::read_to_string(file()).unwrap_or(concat!("# Programs that ", name!(), " may control without asking. Delete a line to be asked again.\r\n").to_string());
            fs::write(file(), format!("{}\r\n{}\r\n", old.trim_end(), key)).map_err(|e| format!("cannot save the permission: {e}"))?;
        }
        _ => return Err(format!("the user said no to {}. Do not ask again, find out what they want.", name)),
    }
    ALLOWED.lock().unwrap().get_or_insert_default().insert(key);
    Ok(())
}
/// Like `permit`, but never opens a question.
fn permitted(h: H) -> R<()> {
    if h.is_null() { return Ok(()) }
    let a = app_of(h)?;
    if (allowed(&a.path) || free()) && never_fast(h, &a) { Ok(()) } else { Err(format!("stopped: '{}' ({}) is not allowed yet. Look at the screen; the next script asks the user.", title_of(h), a.name)) }
}
fn never_fast(h: H, a: &App) -> bool {
    !private(a) && !NEVER.contains(&a.name.as_str()) && !me(&a.name) && class_of(h) != "ConsoleWindowClass" && (PANEL.load(SeqCst) || !BROWSERS.contains(&a.name.as_str()))
}

/// Permission for the window under a click of a script.
pub fn permit_point(a: &Act) -> R<()> {
    match a { Act::Click(x, y, ..) | Act::Drag(x, y, ..) => { let p = scale(*x, *y)?; permit(root_at(p.0, p.1)) } _ => Ok(()) }
}
pub fn root_at(x: i32, y: i32) -> H { unsafe { GetAncestor(WindowFromPoint(Point { x, y }), 2) } }

/// Stops everything unless the user clears an earlier stop.
pub fn ready() -> R<()> {
    ui::active();
    if stopped() {
        if PANEL.load(SeqCst) { return Err(STOPPED.into()) }
        if ui::ask(crate::lang::t("Gestoppt"), &crate::lang::t("Du hast {} gestoppt. Darf {} weitermachen?").replace("{}", who()), &[crate::lang::t("Ja"), crate::lang::t("Nein")])? != 0 { return Err(STOPPED.into()) }
        STOP.store(false, SeqCst);
    }
    Ok(())
}

/// Waits until the user leaves mouse and keyboard alone.
fn idle() -> R<()> {
    let t = now();
    while now() < USER_AT.load(SeqCst) + IDLE_MS {
        if stopped() { return Err(STOPPED.into()) }
        if now() > t + 20_000 { return Err("the user is using mouse and keyboard. Wait for them or ask what they want.".into()) }
        ui::state(ui::State::Waiting);
        sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The whole main screen as a target for scripts.
pub struct Desk { run: u64, from: u64, only_look: bool, seen: Mutex<(usize, u64)>, fly: bool, front: Mutex<(u32, bool)> }

/// The program a window belongs to, as a number.
fn pid_of(h: H) -> u32 { let mut pid = 0; unsafe { GetWindowThreadProcessId(h, &mut pid) }; pid }

impl Desk {
    /// For plans that only watch. They need no permission and go on while the user plays.
    pub fn watcher(run: u64) -> R<Desk> {
        ready()?;
        Ok(Desk { run, from: now(), only_look: true, seen: Mutex::new((0, 0)), fly: false, front: Mutex::new((0, false)) })
    }
    /// Waits for the user to be idle and gets the permissions this script needs.
    pub fn begin(acts: &[Act], run: u64) -> R<Desk> {
        ready()?;
        for a in acts {
            if let Act::Key(k, _) = a {
                if k.contains(&0x5B) && k.iter().any(|c| [0x52, 0x58].contains(c)) { return Err("win+r and win+x are locked for safety. Use open to start a program".into()) }
            }
        }
        idle()?;
        let points: Vec<_> = acts.iter().filter_map(|a| match a { Act::Click(x, y, ..) | Act::Drag(x, y, ..) => Some((*x, *y)), _ => None }).collect();
        // A script that starts with a click brings its own window to the front, others need the one in front now.
        if points.is_empty() || !matches!(acts.iter().find(|a| !matches!(a, Act::Wait(_) | Act::Settle(_) | Act::Move(..))), Some(Act::Click(..))) {
            let mut f = unsafe { GetForegroundWindow() };
            // The small window hands the keyboard back to the program the user had before. That takes a moment.
            for _ in 0..40 {
                if !PANEL.load(SeqCst) || !app_of(f).is_ok_and(|a| me(&a.name)) { break }
                sleep(Duration::from_millis(15));
                f = unsafe { GetForegroundWindow() };
            }
            if !f.is_null() { permit(f)?; }
        }
        for p in points { let p = scale(p.0, p.1)?; permit(root_at(p.0, p.1))?; }
        ui::state(ui::State::Acting);
        // The pointer flies in an arc only for calm work in programs. Games and anything with held keys or camera moves get the short way.
        let calm = acts.iter().all(|a| match a { Act::Look(..) | Act::Down(_) | Act::Up(_) | Act::Hold(..) | Act::Drag(..) => false, Act::Key(_, ms) | Act::Click(_, _, _, ms) => *ms <= 300, _ => true });
        let game = exe_of(unsafe { GetForegroundWindow() }).is_some_and(|p| p.contains("\\steamapps\\"));
        Ok(Desk { run, from: now(), only_look: false, seen: Mutex::new((0, 0)), fly: calm && !game, front: Mutex::new((pid_of(unsafe { GetForegroundWindow() }), false)) })
    }
}

fn scale(x: i32, y: i32) -> R<(i32, i32)> {
    let r = eye::real([x, y, 1, 1])?;
    Ok((r[0] + r[2] / 2, r[1] + r[3] / 2))
}

impl Desk {
    /// Scripts that must be quick, such as reflexes and work in the background, do not fly.
    pub fn quick(mut self) -> Desk { self.fly = false; self }
}
impl Target for Desk {
    fn fly(&self, from: (i32, i32), to: (i32, i32), check: &dyn Fn() -> R<()>) -> R<bool> {
        if !self.fly { return Ok(false) }
        ui::flight(from, to, check).map(|_| true)
    }
    fn glide(&self) -> u64 { if self.only_look { 0 } else { 90 } }
    fn check(&self) -> R<()> {
        if stopped() { return Err(STOPPED.into()) }
        if !self.only_look && USER_AT.load(SeqCst) > self.from { return Err("stopped: the user took over mouse or keyboard. Look at the screen before you go on.".into()) }
        if RUN.load(SeqCst) != self.run { return Err("replaced by a newer script".into()) }
        Ok(())
    }
    fn typing(&self) -> R<()> {
        if self.only_look { return Err("this plan may only watch".into()) }
        let f = unsafe { GetForegroundWindow() };
        {
            // A click inside a script can bring another program to the front. Keys that follow were meant for the old one, so they are not sent.
            let mut fr = self.front.lock().unwrap();
            let pid = pid_of(f);
            if fr.1 && fr.0 != 0 && pid != fr.0 && !app_of(f).is_ok_and(|a| me(&a.name)) {
                return Err("stopped before typing: the click brought another program to the front, so the keys would land in the wrong place. Look at the screen, then go on".into())
            }
            let clicked = std::mem::replace(&mut *fr, (pid, false)).1;
            // A field that was just clicked may need a moment before it takes keys: some web pages swap it for another one on the first click. Not in games and quick plans, where every moment counts.
            if clicked && self.fly { drop(fr); std::thread::sleep(std::time::Duration::from_millis(350)); }
        }
        let mut s = self.seen.lock().unwrap();
        // Looking up the program costs time, so the answer for the same window holds for 200 ms.
        if s.0 != f as usize || now() > s.1 + 200 {
            permitted(f)?;
            *s = (f as usize, now());
        }
        Ok(())
    }
    fn press(&self) -> R<()> {
        if self.only_look { return Err("this plan may only watch".into()) }
        let mut p = Point::default();
        unsafe { GetCursorPos(&mut p) };
        self.front.lock().unwrap().1 = true;
        permitted(root_at(p.x, p.y))
    }
    fn to_screen(&self, x: i32, y: i32) -> R<(i32, i32)> { scale(x, y) }
    fn watch(&self, part: Option<[i32; 4]>, change: bool, ms: u64) -> R<()> {
        let part = match part { Some(r) => Some(eye::real(r)?), None => None };
        let done = eye::watch(part, change, ms, &|| self.check())?;
        if change && !done { Err(format!("nothing changed there within {ms} ms")) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_windows_turn_black_where_they_show() {
        let black = |px: &[u8], x: i32, y: i32| px[((y * 200 + x) * 4) as usize..][..3] == [0, 0, 0];
        // A private window, half covered by a plain one in front of it.
        let mut px = vec![200u8; 200 * 100 * 4];
        assert!(veil_with(&mut px, [0, 0, 200, 100], &[([100, 0, 200, 100], false, true), ([40, 16, 160, 80], true, false), ([0, 0, 200, 100], false, true)]));
        assert!(black(&px, 41, 17) && black(&px, 90, 50) && black(&px, 100, 79), "the part that shows is black");
        assert!(!black(&px, 150, 50) && !black(&px, 20, 50) && !black(&px, 90, 90), "the covering window and the rest stay");
        assert!(black(&px, 104, 50), "at the rim of the covering window it stays black rather than show too much");
        // A see-through window in front hides nothing.
        let mut px = vec![200u8; 200 * 100 * 4];
        veil_with(&mut px, [0, 0, 200, 100], &[([0, 0, 200, 100], false, false), ([40, 16, 160, 80], true, false)]);
        assert!(black(&px, 100, 50));
        // A picture of another part of the screen.
        let mut px = vec![200u8; 200 * 100 * 4];
        assert!(veil_with(&mut px, [1000, 500, 200, 100], &[([1040, 516, 1160, 580], true, false)]) && black(&px, 100, 50) && !black(&px, 10, 5));
        assert!(!veil_with(&mut px, [0, 0, 200, 100], &[([1040, 516, 1160, 580], true, false)]));
    }
    #[test]
    fn own_list_of_private_programs() {
        let l = read_private("# mine\r\nSignal.exe\r\n  telegram \r\n\"C:\\Tools\\Bank App\\bank.exe\"\r\n");
        assert_eq!(l, ["signal", "telegram", "c:\\tools\\bank app\\bank"]);
        let app = |p: &str| App { path: p.into(), name: Path::new(p).file_stem().unwrap().to_string_lossy().into() };
        assert!(in_list(&l, &app("c:\\x\\signal.exe")) && in_list(&l, &app("c:\\tools\\bank app\\bank.exe")) && !in_list(&l, &app("c:\\other\\bank.exe")) && !in_list(&l, &app("c:\\x\\notepad.exe")));
        assert!(private(&app("c:\\p\\keepassxc.exe")) && private(&app("c:\\p\\1password.exe")));
    }
}
