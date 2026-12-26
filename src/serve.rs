//! The tools Claude uses, offered as MCP server over stdin and stdout.
use crate::{eye, ffi::*, guard::{self, Desk, RUN}, input::{self, Act}, json::{b64, quote, J}, pilot, ui::{self, Shape, State}, win::*, R};
use std::{io::{self, BufRead, Write}, sync::{atomic::Ordering::SeqCst, mpsc, Mutex}, thread::{self, JoinHandle}, time::{Duration, Instant}};

const MORE: &str = "\n  settle [ms]                 wait until the picture stands still (default at most 3000)
  change X Y W H [ms]         wait until that box changes, else the script ends (default 5000)
X and Y are pixels in the full screenshot. The user can stop everything at any time.";
/// Scripts running next to Claude's thinking.
static BACK: Mutex<Option<JoinHandle<String>>> = Mutex::new(None);

fn tools() -> String {
    let tool = |name: &str, desc: &str, props: &str, req: &str| format!(
        r#"{{"name":"{name}","description":{},"inputSchema":{{"type":"object","properties":{{{props}}},"required":[{req}]}}}}"#, quote(desc));
    let act = format!("Control mouse and keyboard with a script, then get a fresh screenshot. Put as many safe steps as you can into one script, that is much faster. A picture often comes with a numbered list of the buttons, links and fields in the window in front: for those play press N (N is the number), which hits exactly, and use click X Y only for what is not in the list. After a press that changes the page the numbers are old, so do not press twice from one list. On a chess board never aim yourself: square e4 clicks exactly the middle of that square and slide e2 e4 drags the piece from e2 to e4. The board and the side at the bottom are found by the computer; add white or black as a last word only to say yourself which side is at the bottom. With background=true the call returns at once and the script goes on while you look and think; the next act or reflex replaces it.\n{}{MORE}",
        input::HELP.split("X and Y are").next().unwrap_or("").trim_end());
    let ours = |s: String| if guard::GEMINI.load(SeqCst) { s.replace("X and Y are pixels in the full screenshot", "X goes from 0 to 1000 across the width of the screen and Y from 0 to 1000 across its height") } else { s };
    let act = ours(act);
    let act = if guard::GEMINI.load(SeqCst) { act + "\nIMPORTANT: you cannot aim with numbers, so click, drag and move with numbers are refused. On a chess board play square e4 and slide e2 e4. For things of the numbered list play press N. Everything else: to click a thing play tap and then words that say exactly which thing, with its label and where it is if there are several alike: tap the button Speichern / tap the line of the slider Tempo exactly above the number 40. To drag play pull WHAT -> WHERE: pull the red puzzle piece with the letter B -> the empty slot labelled Platz 3. A helper with sharp eyes finds the things in the picture as it is before the script starts, which takes some seconds. So put all taps and pulls you can into ONE script, as long as nothing they need moves or appears in between." } else { act };
    let look = r#""look":{"type":"string","enum":["full","none"],"description":"Screenshot after the script, default full"}"#;
    let back = r#""background":{"type":"boolean"}"#;
    [
        tool("see", "Look at the main screen. 'box' shows a part in full detail. 'past_ms' instead shows up to 9 moments of the last milliseconds (max 6000) in one picture, to see movement.",
            r#""box":{"type":"string","description":"X Y W H"},"past_ms":{"type":"integer"}"#, ""),
        tool("act", &act, &format!(r#""script":{{"type":"string"}},{look},{back}"#), r#""script""#),
        tool("reflex", "React faster than you could: the computer itself watches a small box and plays the script the moment the condition is true. Conditions: 'change' (box changes), 'still' (box stops moving), 'color RRGGBB' (that color appears in the box), 'gone RRGGBB' (that color is no longer in the box).",
            &format!(r#""box":{{"type":"string","description":"X Y W H, keep it small"}},"when":{{"type":"string"}},"script":{{"type":"string"}},"times":{{"type":"integer","description":"How often, default 1"}},"timeout_ms":{{"type":"integer","description":"Default 10000, max 60000"}},{look},{back}"#), r#""box","when","script""#),
        tool("live", &format!("Fly on autopilot: you give goals, the computer steers in every frame (about 60 times a second) and goes on while you think. Best for games and anything that moves. Call it again and again: each call can change the plan, and always returns what happened plus the newest picture. Without a plan the old one goes on. The plan ends by itself if you go silent.\n{}", if guard::GEMINI.load(SeqCst) { pilot::HELP.replace("X Y are pixels in the screenshot you saw last", "X Y go from 0 to 1000 across the square picture you saw last") } else { pilot::HELP.into() }),
            r#""plan":{"type":"string"},"wait_ms":{"type":"integer","description":"Wait this long before answering, or until a 'tell' rule wakes you. Default: answer at once. Max 10000"},"look":{"type":"string","enum":["full","past","none"],"description":"full: newest picture (default). past: the last second as a series of pictures"}"#, ""),
        tool("windows", "List the open windows.", "", ""),
        tool("open", "Start a program from the Start menu by its name, wait for its window and get a screenshot. The fastest way to start something, and it works even while a locked program is in front. A program that already runs is not started again: its window comes to the front.", r#""name":{"type":"string","description":"As in the Start menu, in the user's language, for example Editor"}"#, r#""name""#),
        tool("focus", "Bring a window to the front.", r#""title":{"type":"string","description":"Part of the title"}"#, r#""title""#),
        tool("draw", "Draw on the user's screen, for example to show where to click. One shape per line, colors are RRGGBB and optional: 'ring X Y R [COLOR]', 'box X Y W H [COLOR]', 'arrow X1 Y1 X2 Y2 [COLOR]', 'text X Y WORDS'. Replaces the old drawing; empty clears it. You do not see drawings in screenshots.",
            r#""shapes":{"type":"string"},"seconds":{"type":"integer","description":"Default 15"}"#, r#""shapes""#),
        tool("watch", "Keep standing orders: things to do every time something happens on the screen, such as 'whenever X appears, do Y' or 'immer wenn'. Give ALL orders that hold from now on as one clear text, each with its condition and what to do. Write them in words, with the names of the windows and things, never with coordinates. While there are orders you are woken with a message that starts with ⟳ each time the screen changed. An empty text ends all orders. The user ends them with Stop.",
            r#""orders":{"type":"string"}"#, r#""orders""#),
        tool("subtitles", "Live subtitles: translates what is said in a video or a call on this PC and shows the text at the bottom of the screen, on and on, until it is switched off. Use it when the user wants spoken words translated live or wants subtitles. language is the code of the language to translate into, such as de or en. It only hears what the PC plays. The sound goes to Google, and so does a picture of the screen every few seconds, to put the text under the person who talks.",
            r#""on":{"type":"boolean"},"language":{"type":"string"}"#, r#""on""#),
        tool("ask", "Ask the user a yes/no question on the screen and wait. Always do this right before you send a message, delete something, buy or pay, publish, install, log in, accept terms or change settings. Say exactly what will happen.",
            r#""question":{"type":"string"}"#, r#""question""#),
    ].join(",")
}

fn text(s: &str) -> String { format!(r#"{{"type":"text","text":{}}}"#, quote(s)) }
fn image(jpg: &[u8]) -> String { format!(r#"{{"type":"image","mimeType":"image/jpeg","data":"{}"}}"#, b64(jpg)) }

fn num(a: &J, k: &str, d: i64, max: i64) -> R<i64> {
    match a.get(k) {
        None | Some(J::Null) => Ok(d),
        Some(J::Num(n)) if *n >= 1.0 && *n <= max as f64 => Ok(*n as i64),
        _ => Err(format!("'{k}' must be a number from 1 to {max}")),
    }
}
fn ints(s: &str, n: usize) -> R<Vec<i32>> {
    let v: Vec<i32> = s.split_whitespace().map(|x| x.parse().map_err(|_| format!("'{x}' is not a whole number"))).collect::<R<_>>()?;
    if v.len() == n { Ok(v) } else { Err(format!("'{s}' needs {n} numbers")) }
}
fn area(s: &str) -> R<[i32; 4]> { let v = ints(s, 4)?; Ok([v[0], v[1], v[2], v[3]]) }
fn color(s: &str) -> R<u32> {
    let h = s.trim_start_matches('#');
    if h.len() != 6 { return Err(format!("'{s}' is not a color like FF8800")) }
    u32::from_str_radix(h, 16).map_err(|_| format!("'{s}' is not a color like FF8800"))
}

pub fn shapes(s: &str) -> R<Vec<Shape>> {
    let ((sw, _), (vw, _)) = (screen(), eye::view());
    let k = sw as f32 / vw as f32;
    s.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| {
        let (kind, rest) = l.split_once(' ').ok_or(format!("'{l}' is not a shape"))?;
        if kind == "text" {
            let mut p = rest.splitn(3, ' ');
            let xy = ints(&format!("{} {}", p.next().unwrap_or(""), p.next().unwrap_or("")), 2)?;
            return Ok(Shape::Text(xy[0] as f32 * k, xy[1] as f32 * k, 0xFFE8743B, p.next().ok_or("the text is missing")?.into()))
        }
        let n = match kind { "ring" => 3, "box" | "arrow" => 4, _ => return Err(format!("unknown shape '{kind}'")) };
        let w: Vec<&str> = rest.split_whitespace().collect();
        let c = 0xFF000000 | if w.len() == n + 1 { color(w[n])? } else { 0xE8743B };
        let v: Vec<f32> = ints(&w[..n.min(w.len())].join(" "), n)?.iter().map(|x| *x as f32 * k).collect();
        if w.len() > n + 1 { return Err(format!("too many values in '{l}'")) }
        Ok(match kind { "ring" => Shape::Ring(v[0], v[1], v[2], c), "box" => Shape::Box([v[0], v[1], v[2], v[3]], c), _ => Shape::Arrow([v[0], v[1]], [v[2], v[3]], c) })
    }).collect()
}

enum When { Change, Still, Color(u32, bool) }
fn when(s: &str) -> R<When> {
    Ok(match s.split_whitespace().collect::<Vec<_>>()[..] {
        ["change"] => When::Change,
        ["still"] => When::Still,
        ["color", c] => When::Color(color(c)?, true),
        ["gone", c] => When::Color(color(c)?, false),
        _ => return Err("'when' must be change, still, color RRGGBB or gone RRGGBB".into()),
    })
}
fn has(px: &[u8], c: u32) -> bool {
    let want = [c as u8, (c >> 8) as u8, (c >> 16) as u8];
    px.chunks_exact(4).any(|p| (0..3).all(|i| p[i].abs_diff(want[i]) <= 28))
}

/// Watches a box as fast as Windows allows and plays the script each time the condition becomes true.
fn reflex(desk: &Desk, r: [i32; 4], w: &When, acts: &[Act], times: i64, ms: u64) -> R<String> {
    use input::Target;
    let end = Instant::now() + Duration::from_millis(ms);
    let (mut done, mut looks) = (0, 0u32);
    let began = Instant::now();
    let mut slowest = Duration::ZERO;
    while done < times {
        let mut base = eye::grab(r)?.bytes().to_vec();
        let mut since = Instant::now();
        // A color must be away once before it counts again.
        let mut armed = done == 0;
        loop {
            desk.check()?;
            if Instant::now() > end { return Ok(format!("time is up: reacted {done} of {times} times")) }
            let t = Instant::now();
            let px = eye::grab(r)?.bytes().to_vec();
            looks += 1;
            let moved = eye::diff(&px, &base, r[2], [0, 0, r[2], r[3]]) > 0.02;
            let hit = match w {
                When::Change => moved,
                When::Still => { if moved { base = px; since = t; armed = true; } armed && t - since > Duration::from_millis(120) }
                When::Color(c, on) => { let is = has(&px, *c) == *on; if !is { armed = true; } is && armed }
            };
            if hit {
                input::play(desk, acts)?;
                slowest = slowest.max(t.elapsed());
                break
            }
            thread::sleep(Duration::from_millis(1));
        }
        done += 1;
    }
    Ok(format!("reacted {done} times, looked {:.0} times per second, longest reaction with script {} ms", looks as f32 / began.elapsed().as_secs_f32().max(0.001), slowest.as_millis()))
}

/// Ends a background script and says how it went.
fn end_back() -> String {
    RUN.fetch_add(1, SeqCst);
    BACK.lock().unwrap().take().and_then(|b| b.join().ok()).map_or(String::new(), |s| format!("Background script before this: {s}\n"))
}

/// Plays something now or in the background, then looks.
fn perform(args: &J, acts: &[Act], quick: bool, job: impl FnOnce(&Desk) -> R<String> + Send + 'static) -> R<String> {
    let old = end_back();
    let desk = Desk::begin(acts, RUN.load(SeqCst)).map_err(|e| format!("{old}{e}"))?;
    let desk = if quick || matches!(args.get("background"), Some(J::Bool(true))) { desk.quick() } else { desk };
    let t = Instant::now();
    let msg = if matches!(args.get("background"), Some(J::Bool(true))) {
        *BACK.lock().unwrap() = Some(thread::spawn(move || {
            let r = job(&desk);
            format!("{} after {} ms", r.unwrap_or_else(|e| e), t.elapsed().as_millis())
        }));
        "running in the background".into()
    } else {
        // Errors also come with a picture, so Claude sees what went wrong.
        let r = job(&desk);
        ui::state(State::Looking);
        if guard::stopped() { return Err(r.err().unwrap_or("STOPPED by the user. Wait until the user writes.".into())) }
        match r { Ok(m) => format!("{m} ({} ms)", t.elapsed().as_millis()), Err(e) => format!("NOT FINISHED: {e}") }
    };
    let out = text(&format!("{old}{msg}"));
    if args.get("look").and_then(J::str) == Some("none") { return Ok(out) }
    let bg = BACK.lock().unwrap().is_some();
    if !bg { eye::watch(None, false, 400, &|| Ok(()))?; }
    Ok(format!("{out},{}", full()?))
}

/// The newest full picture. Claude's next coordinates refer to it.
fn full() -> R<String> {
    let f = eye::since(Instant::now())?;
    pilot::shown(&f);
    let pic = image(&eye::picture(&f, None)?);
    // With the picture comes the list of what Windows knows in the window in front, so a click can go to a thing by its number.
    let list = if guard::game() || pilot::running() || std::env::var_os("DEEPDIVE_SCENE").is_some() { vec![] } else { crate::things::list(900) };
    let ((sw, sh), (vw, vh)) = (crate::win::screen(), eye::view());
    *THINGS.lock().unwrap() = list.iter().map(|t| ((t.at[0] + t.at[2] / 2) * vw / sw, (t.at[1] + t.at[3] / 2) * vh / sh)).collect();
    if list.is_empty() { return Ok(pic) }
    Ok(format!("{pic},{}", text(&format!("Things in the window in front. To click one, play press N in a script: that hits its middle exactly. The numbers hold only for this picture.\n{}", crate::things::words(&list)))))
}
/// Where the things of the last list are, in the coordinates of the picture.
static THINGS: std::sync::Mutex<Vec<(i32, i32)>> = std::sync::Mutex::new(vec![]);
/// On a chess board nothing is aimed by eye: the board is found by its pattern, and square e4 or slide e2 e4 go to the exact middle of the squares.
fn squared(script: &str) -> R<String> {
    if !script.lines().flat_map(|l| l.split(';')).any(|p| p.trim().starts_with("square ") || p.trim().starts_with("slide ")) { return Ok(script.into()) }
    let (sw, sh) = crate::win::screen();
    let shot = eye::grab([0, 0, sw, sh])?;
    let px = shot.bytes();
    let board = crate::grid::find(px, sw, sh).ok_or("no chess board is to be seen on the screen. Look with see")?;
    let seen = crate::grid::turned(px, sw, board);
    let (vw, vh) = eye::view();
    let mut out = vec![];
    for line in script.lines() {
        let mut l = vec![];
        for p in line.split(';') {
            let t: Vec<&str> = p.split_whitespace().collect();
            if !matches!(t.first(), Some(&"square") | Some(&"slide")) { l.push(p.to_string()); continue }
            // The side at the bottom is read from the pieces, unless the script names it.
            let turned = match t.last() { Some(&"black") => true, Some(&"white") => false, _ => seen };
            let names: Vec<&str> = t[1..].iter().copied().filter(|w| !["black", "white"].contains(w)).collect();
            let at = |n: &str| crate::grid::square(n, board, turned).map(|(x, y)| (x * vw / sw, y * vh / sh)).ok_or(format!("'{n}' is no square of a chess board. Squares are named a1 to h8"));
            match (t[0], &names[..]) {
                ("square", [n]) => { let (x, y) = at(n)?; l.push(format!("click {x} {y}")); }
                ("slide", [a, b]) => { let ((x, y), (u, v)) = (at(a)?, at(b)?); l.push(format!("drag {x} {y} {u} {v} 500")); }
                _ => return Err(format!("'{}': write square e4, or slide e2 e4", p.trim())),
            }
        }
        out.push(l.join(";"));
    }
    Ok(out.join("\n"))
}
/// Gemini cannot aim: its numbers miss by far. So in its scripts things are named in words, and a model that can point finds them:
/// tap WORDS clicks the thing, pull WORDS -> WORDS drags from one to the other.
fn pointed(script: &str) -> R<String> {
    if !guard::GEMINI.load(SeqCst) { return Ok(script.into()) }
    if script.contains("<ctrl") || script.len() > 2000 { return Err("your script holds your own thoughts instead of steps. Send only the steps, one per line".into()) }
    let parts: Vec<Vec<&str>> = script.lines().map(|l| l.split(';').collect()).collect();
    let mut what = vec![];
    for p in parts.iter().flatten().map(|p| p.trim()) {
        if let Some(w) = p.strip_prefix("tap ") { what.push(w.trim().to_string()) }
        else if let Some(w) = p.strip_prefix("pull ") {
            let (a, b) = w.split_once("->").ok_or(format!("'{p}': pull needs two things: pull WHAT -> WHERE"))?;
            what.push(a.trim().to_string());
            what.push(b.trim().to_string());
        }
        else if ["click ", "drag ", "move ", "double "].iter().any(|c| p.starts_with(c)) && p.split_whitespace().nth(1).is_some_and(|n| n.parse::<i32>().is_ok()) {
            return Err(format!("'{p}': you cannot aim with numbers, they miss. On a chess board play square e4 or slide e2 e4. Else name the thing in words: tap WHAT, or pull WHAT -> WHERE, or press N for a thing of the list"))
        }
    }
    if what.is_empty() { return Ok(script.into()) }
    let f = eye::since(Instant::now())?;
    let at = crate::point::ask(&eye::picture(&f, None)?, &what)?;
    let mut next = what.iter().zip(at).map(|(w, p)| p.ok_or(format!("'{w}' was not found on the screen. Look with see and describe it in other words")));
    let mut out = vec![];
    for line in parts {
        let mut l = vec![];
        for p in line {
            let t = p.trim();
            if t.starts_with("tap ") { let (x, y) = next.next().unwrap()?; l.push(format!("click {x} {y}")); }
            else if t.starts_with("pull ") { let ((a, b), (c, d)) = (next.next().unwrap()?, next.next().unwrap()?); l.push(format!("drag {a} {b} {c} {d} 600")); }
            else { l.push(p.to_string()) }
        }
        out.push(l.join(";"));
    }
    Ok(out.join("\n"))
}
/// Turns every press N of a script into a click on the middle of thing N.
fn pressed(script: &str) -> R<String> {
    let list = THINGS.lock().unwrap();
    let mut out = String::new();
    for (i, line) in script.lines().enumerate() {
        if i > 0 { out.push('\n'); }
        for (j, part) in line.split(';').enumerate() {
            if j > 0 { out.push(';'); }
            match part.trim().strip_prefix("press ").map(|n| n.trim().parse::<usize>()) {
                Some(Ok(n)) => { let (x, y) = list.get(n.wrapping_sub(1)).ok_or(format!("there is no thing {n} in the last list. Look again with see"))?; out += &format!(" click {x} {y}"); }
                Some(Err(_)) => return Err(format!("'{}': press takes the number of a thing from the list", part.trim())),
                None => out += part,
            }
        }
    }
    Ok(out)
}

extern "system" fn collect(h: H, l: isize) -> i32 {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(h, 14, &mut cloaked, 4);
        // Visible, not hidden by Windows, no tool window.
        if IsWindowVisible(h) != 0 && cloaked == 0 && GetWindowLongPtrW(h, -20) & 0x80 == 0 && !title_of(h).is_empty() { (*(l as *mut Vec<H>)).push(h) }
    }
    1
}
pub fn windows() -> Vec<H> {
    let mut v: Vec<H> = vec![];
    unsafe { EnumWindows(collect, &mut v as *mut _ as isize) };
    v
}
fn focus(q: &str) -> R<String> {
    let low = q.to_lowercase();
    let h = *windows().iter().find(|h| title_of(**h).to_lowercase().contains(&low)).ok_or(format!("no window has '{q}' in its title. If the program is not running, use open."))?;
    guard::permit(h)?;
    front(h)
}
pub fn front(h: H) -> R<String> {
    unsafe {
        if IsIconic(h) != 0 { ShowWindow(h, 9); }
        for _ in 0..6 {
            if GetForegroundWindow() == h { return Ok(format!("'{}' is in front", title_of(h))) }
            let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut()));
            AttachThreadInput(me, other, 1);
            BringWindowToTop(h);
            SetForegroundWindow(h);
            AttachThreadInput(me, other, 0);
            thread::sleep(Duration::from_millis(120));
        }
    }
    Err("Windows did not let this window come to the front. Click it in the taskbar.".into())
}

/// Runs one tool and returns its MCP content items.
pub fn call(name: &str, a: &J) -> R<String> {
    let arg = |k: &str| a.get(k).and_then(J::str).ok_or(format!("'{k}' is missing"));
    if !guard::GEMINI.load(SeqCst) { crate::watch::log(&format!("call {name} {}", a.to_string().chars().take(300).collect::<String>())); }
    // A word that may be left out, but must be text when it is there.
    let word = |k: &str| match a.get(k) { None | Some(J::Null) => Ok(None), Some(J::Str(s)) => Ok(Some(s.as_str())), _ => Err(format!("'{k}' must be text")) };
    guard::ready()?;
    match name {
        "see" => {
            if !pilot::running() && BACK.lock().unwrap().as_ref().is_none_or(|b| b.is_finished()) { ui::state(State::Looking); }
            let past = num(a, "past_ms", 0, 6000)?;
            if past > 0 { return Ok(image(&eye::strip(past as u64)?)) }
            match word("box")? { Some(b) => Ok(image(&eye::picture(&*eye::since(Instant::now())?, Some(area(b)?))?)), None => full() }
        }
        "act" => {
            // Words are turned into places before the squares of a board are, so that the numbers of a square are not taken for the own aiming of the brain.
            let script = pressed(&squared(&pointed(arg("script")?)?)?)?;
            let acts = input::parse(&script)?;
            if acts.is_empty() { return Err("the script is empty".into()) }
            // A place outside the picture is a mistake, also when nothing is played.
            let inside = |x: i32, y: i32| eye::real([x, y, 1, 1]).map(|_| ()).map_err(|e| format!("{x} {y} is not a place in the picture: {e}"));
            for a in &acts { match a { Act::Click(x, y, ..) | Act::Move(x, y) => inside(*x, *y)?, Act::Drag(x, y, x2, y2, _) => { inside(*x, *y)?; inside(*x2, *y2)? } _ => {} } }
            // For measuring: DEEPDIVE_DRY names a file that gets the script as it would be played. Nothing is played then.
            if let Some(f) = std::env::var_os("DEEPDIVE_DRY") {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(f) { let _ = writeln!(f, "{}", script.replace('\n', ";")); }
                return Ok(text(&format!("played {} actions, every one hit. This is a still test picture that never changes: do not repeat a step, go on with the next one", acts.len())))
            }
            let list = acts.clone();
            perform(a, &acts, false, move |d| input::play(d, &list).map(|_| format!("played {} actions", list.len())))
        }
        "reflex" => {
            let (acts, r, w) = (input::parse(arg("script")?)?, eye::real(area(arg("box")?)?)?, when(arg("when")?)?);
            let (times, ms) = (num(a, "times", 1, 1000)?, num(a, "timeout_ms", 10_000, 60_000)? as u64);
            let list = acts.clone();
            perform(a, &acts, true, move |d| reflex(d, r, &w, &list, times, ms))
        }
        "live" => {
            if let Some(p) = word("plan")?.filter(|p| !p.trim().is_empty()) {
                let p = pilot::parse(p)?;
                if !pilot::running() { end_back(); }
                pilot::fly(p)?;
            }
            let r = text(&pilot::report(num(a, "wait_ms", 0, 10_000)? as u64));
            if guard::stopped() { return guard::ready().map(|_| r) }
            Ok(match a.get("look").and_then(J::str) {
                Some("none") => r,
                Some("past") => format!("{r},{}", image(&eye::strip(1000)?)),
                _ => format!("{r},{}", full()?),
            })
        }
        "windows" => {
            let f = unsafe { GetForegroundWindow() };
            Ok(text(&windows().iter().map(|h| format!("{}{} [{}]", if *h == f { "(in front) " } else { "" }, if guard::private_window(*h) { "(private, never read or controlled)".to_string() } else { title_of(*h) }, guard::app_of(*h).map_or("?".into(), |a| a.name))).collect::<Vec<_>>().join("\n")))
        }
        "open" => {
            let old = end_back();
            let s = crate::start::open(arg("name")?, windows, front)?;
            eye::watch(None, false, 1200, &|| Ok(()))?;
            Ok(format!("{},{}", text(&format!("{old}{s}")), full()?))
        }
        "focus" => focus(arg("title")?).map(|s| text(&s)),
        "draw" => { ui::draw(shapes(arg("shapes")?)?, num(a, "seconds", 15, 600)? as u64); Ok(text("drawn")) }
        "watch" => { let o = arg("orders")?; crate::watch::set(o)?; Ok(text(if o.trim().is_empty() { "all standing orders ended" } else { "kept. You will be woken with ⟳ when the screen changes. Tell the user in one short sentence that you keep watching until they say stop" })) }
        "subtitles" => {
            if !matches!(a.get("on"), None | Some(J::Null) | Some(J::Bool(_))) { return Err("'on' must be true or false".into()) }
            if a.get("on") == Some(&J::Bool(false)) { crate::subs::end(); return Ok(text("subtitles are off")) }
            if !crate::net::has_key() { return Err("subtitles need the Gemini API key, which the user has not entered. They can enter it under Gemini Live in the window".into()) }
            crate::subs::want(word("language")?.unwrap_or(&crate::lang::CODES[crate::lang::now()].to_lowercase()))?;
            Ok(text("subtitles are on and stay on until the user says stop. Tell them so in one short sentence"))
        }
        "ask" => Ok(text(if ui::ask(&crate::lang::t("{} fragt").replace("{}", guard::who()), arg("question")?, &[crate::lang::t("Ja"), crate::lang::t("Nein")])? == 0 { "The user said YES to exactly this." } else { "The user said NO. Do not do it." })),
        _ => Err(format!("unknown tool '{name}'")),
    }
}

fn answer(msg: &J) -> Option<String> {
    let id = msg.get("id")?; // notifications get no answer
    let null = J::Null;
    let params = msg.get("params").unwrap_or(&null);
    let result = match msg.get("method").and_then(J::str).unwrap_or("") {
        "initialize" => {
            let v = params.get("protocolVersion").and_then(J::str).unwrap_or("2025-06-18");
            format!(r#"{{"protocolVersion":{},"capabilities":{{"tools":{{}}}},"serverInfo":{{"name":"deepdive","version":"{}"}}}}"#, quote(v), env!("CARGO_PKG_VERSION"))
        }
        "ping" => "{}".into(),
        "tools/list" => format!(r#"{{"tools":[{}]}}"#, tools()),
        "tools/call" => {
            let r = call(params.get("name").and_then(J::str).unwrap_or(""), params.get("arguments").unwrap_or(&null));
            // For the log of a test: what the tool answered, without its pictures.
            if std::env::var_os("DEEPDIVE_LOG").is_some() { crate::watch::log(&match &r { Ok(t) => format!("-> {}", t.split("\"data\"").next().unwrap_or("").chars().take(220).collect::<String>()), Err(e) => format!("-> ERROR {}", e.chars().take(220).collect::<String>()) }); }
            let (body, err) = match r { Ok(b) => (b, false), Err(e) => (text(&e), true) };
            format!(r#"{{"content":[{body}],"isError":{err}}}"#)
        }
        m => return Some(format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":-32601,"message":{}}}}}"#, quote(&format!("unknown method '{m}'")))),
    };
    Some(format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#))
}

pub fn serve() -> R<()> {
    let r = talk();
    // Whatever ended the tools, the user's own mouse pointer comes back.
    ui::pointers_back();
    r
}
fn talk() -> R<()> {
    let (tx, rx) = mpsc::channel::<J>();
    // Reading runs on its own, so a cancel or the end of Claude also ends a running script.
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(m) = J::parse(line.trim_start_matches('\u{feff}').trim()) else { continue };
            if m.get("method").and_then(J::str) == Some("notifications/cancelled") { RUN.fetch_add(1, SeqCst); continue }
            if tx.send(m).is_err() { break }
        }
        RUN.fetch_add(1, SeqCst);
        let _ = BACK.lock().unwrap().take().map(|b| b.join());
    });
    for m in rx {
        if let Some(a) = answer(&m) {
            let mut o = io::stdout().lock();
            writeln!(o, "{a}").and_then(|_| o.flush()).map_err(|e| e.to_string())?;
        }
    }
    let _ = BACK.lock().unwrap().take().map(|b| b.join());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_list_is_json() {
        let r = J::parse(&answer(&J::parse(r#"{"id":1,"method":"tools/list"}"#).unwrap()).unwrap()).unwrap();
        let Some(J::Arr(t)) = r.get("result").unwrap().get("tools") else { panic!() };
        assert_eq!(t.len(), 11);
    }
    #[test]
    fn parsing() {
        assert_eq!(shapes("ring 1 2 3 00FF00\n\ntext 5 6 hallo du").unwrap().len(), 2);
        for bad in ["ring 1 2", "blob 1 2", "text 1 2", "box 1 2 3 4 zzz", "ring 1 2 3 00FF00 4"] { assert!(shapes(bad).is_err(), "{bad}"); }
        assert!(when("color 12345").is_err() && when("jump").is_err() && when("gone #FF0000").is_ok());
    }
    #[test]
    fn colors() {
        assert!(has(&[0, 0, 250, 0], 0xFF0000) && !has(&[250, 0, 0, 0], 0xFF0000));
    }
}
