//! The buttons, links and fields of the window in front, read from Windows itself (UI Automation), so a click can go to a thing by its number instead of to a guessed place.
//! Only names and places are read, never what stands in a field.
use crate::{ffi::*, gfx::release, win::*, R};
use std::{mem::transmute, ptr::null_mut, sync::mpsc, thread, time::Duration};

#[link(name = "oleaut32")]
extern "system" { fn SysFreeString(s: *mut u16); }

#[derive(Debug, Clone)]
pub struct Thing { pub kind: &'static str, pub name: String, pub at: [i32; 4] }

fn kind(t: i32) -> Option<&'static str> {
    Some(match t { 50000 | 50031 => "button", 50002 => "checkbox", 50003 => "dropdown", 50004 => "field", 50005 => "link", 50007 => "item", 50011 => "menu", 50013 => "radio", 50019 => "tab", 50024 => "item", _ => return None })
}
/// No list when the user has switched it off with a file next to the program.
pub fn off() -> bool { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_no_list.txt").is_file())).unwrap_or(false) }

/// The things of the window in front, from top to bottom. Gives up after a moment, since some programs answer slowly.
pub fn list(ms: u64) -> Vec<Thing> {
    if off() { return vec![] }
    // The small window hands the keyboard back to the program the user had before. That takes a moment.
    let mut w = 0;
    for _ in 0..40 {
        w = unsafe { GetForegroundWindow() } as usize;
        let mut name = [0u16; 32];
        let n = unsafe { GetClassNameW(GetAncestor(w as H, 3), name.as_mut_ptr(), 32) }.max(0) as usize;
        if !String::from_utf16_lossy(&name[..n]).starts_with("Deepdive") { break }
        w = 0;
        thread::sleep(Duration::from_millis(15));
    }
    if w == 0 || crate::guard::private_window(w as H) { return vec![] }
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || { let _ = tx.send(unsafe { read(w as H) }.unwrap_or_default()); });
    rx.recv_timeout(Duration::from_millis(ms)).unwrap_or_default()
}

unsafe fn slot(o: H, i: usize) -> usize { *(*(o as *const *const usize)).add(i) }

unsafe fn read(w: H) -> R<Vec<Thing>> {
    CoInitializeEx(null_mut(), 0);
    let (mut uia, mut el, mut cache, mut cond, mut all) = (null_mut(), null_mut(), null_mut(), null_mut(), null_mut());
    if CoCreateInstance(&Guid(0xFF48DBA4, 0x60EF, 0x4201, [0xAA, 0x87, 0x54, 0x10, 0x3E, 0xEF, 0x59, 0x4E]), null_mut(), 23, &Guid(0x30CBE57D, 0xD9D0, 0x452A, [0xAB, 0x13, 0x7A, 0xC5, 0xAC, 0x48, 0x25, 0xEE]), &mut uia) != 0 { return Err("no UI Automation".into()) }
    let mut out = vec![];
    let mut win = Rect::default();
    GetWindowRect(w, &mut win);
    let (sw, sh) = screen();
    let r = (|| -> R<()> {
        let get = |o: H, i: usize, to: &mut H| transmute::<usize, extern "system" fn(H, *mut H) -> i32>(slot(o, i))(o, to) == 0 && !to.is_null();
        if !get(uia, 20, &mut cache) || !get(uia, 18, &mut cond) { return Err("no list".into()) }
        for p in [30001, 30003, 30005, 30010, 30022] { transmute::<usize, extern "system" fn(H, i32) -> i32>(slot(cache, 3))(cache, p); }
        if transmute::<usize, extern "system" fn(H, H, *mut H) -> i32>(slot(uia, 6))(uia, w, &mut el) != 0 || el.is_null() { return Err("no window".into()) }
        if transmute::<usize, extern "system" fn(H, i32, H, H, *mut H) -> i32>(slot(el, 8))(el, 4, cond, cache, &mut all) != 0 || all.is_null() { return Err("no things".into()) }
        let mut n = 0i32;
        transmute::<usize, extern "system" fn(H, *mut i32) -> i32>(slot(all, 3))(all, &mut n);
        for i in 0..n.min(6000) {
            let mut e = null_mut();
            if transmute::<usize, extern "system" fn(H, i32, *mut H) -> i32>(slot(all, 4))(all, i, &mut e) != 0 || e.is_null() { continue }
            let int = |at: usize| { let mut v = 0i32; transmute::<usize, extern "system" fn(H, *mut i32) -> i32>(slot(e, at))(e, &mut v); v };
            let (ty, enabled, away) = (int(53), int(60), int(70));
            let mut r = Rect::default();
            transmute::<usize, extern "system" fn(H, *mut Rect) -> i32>(slot(e, 75))(e, &mut r);
            let seen = r.r - r.l >= 6 && r.b - r.t >= 6 && r.l >= win.l.max(0) - 2 && r.t >= win.t.max(0) - 2 && r.r <= win.r.min(sw) + 2 && r.b <= win.b.min(sh) + 2;
            if let (Some(k), true, true, true) = (kind(ty), enabled != 0, away == 0, seen) {
                let mut s = null_mut::<u16>();
                transmute::<usize, extern "system" fn(H, *mut *mut u16) -> i32>(slot(e, 55))(e, &mut s);
                let mut name = String::new();
                if !s.is_null() { let mut len = 0; while *s.add(len) != 0 && len < 400 { len += 1; } name = String::from_utf16_lossy(std::slice::from_raw_parts(s, len)); SysFreeString(s); }
                let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
                // Names that are only a sign from a symbol font say nothing.
                let name = if name.chars().all(|c| ('\u{e000}'..='\u{f8ff}').contains(&c)) { String::new() } else { name };
                // The buttons of the window's own frame stay out: a wrong number there would close the program.
                if r.b - r.t <= 26 && r.t - win.t < 12 && ["Schließen", "Schliessen", "Close", "Minimieren", "Minimize", "Maximieren", "Maximize", "Wiederherstellen", "Restore", "Systemmenü", "System"].contains(&name.as_str()) { release(e); continue }
                // A thing without a name is only worth listing when it takes text.
                if !name.is_empty() || k == "field" || k == "dropdown" { out.push(Thing { kind: k, name, at: [r.l, r.t, r.r - r.l, r.b - r.t] }); }
            }
            release(e);
        }
        Ok(())
    })();
    for o in [all, el, cond, cache, uia] { if !o.is_null() { release(o); } }
    r?;
    // A link around a picture and its text are often there twice at one place.
    out.sort_by_key(|t| (t.at[1] / 12, t.at[0]));
    out.dedup_by(|a, b| a.at == b.at || a.name == b.name && a.kind == b.kind && (a.at[0] - b.at[0]).abs() < 8 && (a.at[1] - b.at[1]).abs() < 8);
    out.truncate(160);
    Ok(out)
}

/// The list as text for the brain.
pub fn words(t: &[Thing]) -> String {
    t.iter().enumerate().map(|(i, t)| format!("{} {} {}", i + 1, t.kind, t.name)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    /// Run by hand: lists the window in front after three seconds.
    #[test]
    #[ignore]
    fn lists_the_front() {
        std::thread::sleep(std::time::Duration::from_secs(3));
        let t = std::time::Instant::now();
        let l = super::list(8000);
        println!("{} things in {} ms", l.len(), t.elapsed().as_millis());
        for (i, t) in l.iter().enumerate().take(200) { println!("{} {} {:?} {:?}", i + 1, t.kind, t.name, t.at); }
    }
}
