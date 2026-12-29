//! Deepdive: Claude sees the screen live and controls mouse and keyboard, with the user always in charge.
//! Without arguments it opens a small window for the user, with `mcp` it serves the tools to Claude.
#![windows_subsystem = "windows"]
/// The name the user sees. Change it only here. The files next to the program keep their old names, so nothing saved gets lost.
macro_rules! name { () => { "Deepdive" } }
pub const NAME: &str = name!();
mod watch;
mod credit;
mod grid;
mod point;
mod things;
mod subs;
mod agent;
mod chat;
mod lang;
mod asr;
mod eye;
#[path = "ffi.rs"]
#[allow(dead_code)]
mod ffi;
mod gemini;
mod gfx;
mod glass;
mod guard;
#[path = "input.rs"]
mod input;
#[path = "json.rs"]
mod json;
mod look;
mod panel;
mod net;
mod pilot;
mod serve;
mod start;
#[path = "steam.rs"]
#[allow(dead_code)]
mod steam;
mod ui;
mod voice;
mod win;

pub type R<T> = Result<T, String>;

fn main() {
    unsafe { ffi::SetProcessDpiAwarenessContext(-4) }; // real pixels on scaled displays
    look::choose();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => panel::open(),
        ["mcp"] => serve::serve(),
        ["mcp", "--panel", pid] => {
            guard::PANEL.store(true, std::sync::atomic::Ordering::SeqCst);
            guard::share(pid);
            serve::serve()
        }
        ["mcp", "--panel", pid, "--as", name] => {
            guard::PANEL.store(true, std::sync::atomic::Ordering::SeqCst);
            guard::name_brain(name);
            guard::share(pid);
            serve::serve()
        }
        ["mcp", "--panel", pid, "--gemini"] => {
            guard::PANEL.store(true, std::sync::atomic::Ordering::SeqCst);
            guard::GEMINI.store(true, std::sync::atomic::Ordering::SeqCst);
            guard::share(pid);
            std::thread::spawn(point::warm);
            let r = serve::serve();
            point::cool();
            r
        }
        // For measuring without mouse and screen: finds the things named in a text file on a saved picture.
        ["point", picture, lines, out] => (|| -> R<()> {
            let read = |f: &str| std::fs::read(f).map_err(|e| format!("{f}: {e}"));
            let what: Vec<String> = String::from_utf8_lossy(&read(lines)?).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            let r = point::ask(&read(picture)?, &what);
            let text = match r { Ok(p) => p.iter().map(|p| p.map_or("none".into(), |(x, y)| format!("{x} {y}"))).collect::<Vec<_>>().join("\n"), Err(e) => format!("error {e}") };
            std::fs::write(out, text).map_err(|e| e.to_string())
        })(),
        // For measuring: finds the board in a raw picture (blue, green, red and one more byte per pixel) and writes the middles of the named squares.
        ["grid", raw, w, h, out, squares] => (|| -> R<()> {
            let (px, w, h) = (std::fs::read(raw).map_err(|e| e.to_string())?, w.parse::<i32>().map_err(|_| "width")?, h.parse::<i32>().map_err(|_| "height")?);
            if w < 1 || h < 1 || px.len() as i64 != w as i64 * h as i64 * 4 { return Err("the file is not a raw picture of that width and height".into()) }
            let text = match grid::find(&px, w, h) {
                Some(b) => { let t = grid::turned(&px, w, b); squares.split(',').map(|s| grid::square(s, b, t).map_or("none".into(), |(x, y)| format!("{x} {y}"))).collect::<Vec<_>>().join("\n") + &format!("\nboard {b:?} turned {t}") }
                None => "no board".into(),
            };
            std::fs::write(out, text).map_err(|e| e.to_string())
        })(),
        _ => Err("usage: deepdive [mcp]".into()),
    };
    if let Err(e) = r { eprintln!("{e}"); std::process::exit(1) }
}
