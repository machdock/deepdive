//! Starts programs from the Start menu directly, without keyboard or mouse. So it also works while a locked program is in front.
use crate::{ffi::*, guard, win::*, R};
use std::{collections::HashSet, mem::transmute, ptr::{null, null_mut}, thread, time::{Duration, Instant}};

/// One entry of the Start menu. `id` is how Windows calls it, `exe` the program behind it, if it is no Store app.
#[derive(Clone, Debug)]
pub struct Entry { pub name: String, pub id: String, pub exe: String }

unsafe fn method(o: H, i: usize) -> usize { *(*(o as *const *const usize)).add(i) }
unsafe fn free(o: H) { transmute::<usize, extern "system" fn(H) -> u32>(method(o, 2))(o); }
unsafe fn taken(p: *mut u16) -> String {
    if p.is_null() { return String::new() }
    let n = (0..).take_while(|i| *p.add(*i) != 0).count();
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
    CoTaskMemFree(p as H);
    s
}

/// Everything the Start menu shows under "all apps". Needs COM on this thread.
unsafe fn entries() -> R<Vec<Entry>> {
    let item2 = Guid(0x7E9FB0D3, 0x919F, 0x4307, [0xAB, 0x2E, 0x9B, 0x18, 0x60, 0x31, 0x0C, 0x93]);
    let kids = Guid(0x94F60519, 0x2850, 0x4924, [0xAA, 0x5A, 0xD1, 0x5E, 0x84, 0x86, 0x80, 0x39]);
    let list = Guid(0x70629033, 0xE363, 0x4A28, [0xA5, 0x67, 0x0D, 0xB7, 0x80, 0x06, 0xE6, 0xD7]);
    let target = (Guid(0xB9B4B3FC, 0x2B51, 0x4A42, [0xB5, 0xD8, 0x32, 0x41, 0x46, 0xAF, 0xCF, 0x25]), 2u32);
    let (mut dir, mut all, mut out) = (null_mut(), null_mut(), vec![]);
    if SHCreateItemFromParsingName(wide("shell:AppsFolder").as_ptr(), null_mut(), &item2, &mut dir) < 0 { return Err("Windows does not show the Start menu".into()) }
    let rc = transmute::<usize, extern "system" fn(H, H, *const Guid, *const Guid, *mut H) -> i32>(method(dir, 3))(dir, null_mut(), &kids, &list, &mut all);
    free(dir);
    if rc < 0 { return Err("Windows does not list the Start menu".into()) }
    let next = transmute::<usize, extern "system" fn(H, u32, *mut H, *mut u32) -> i32>(method(all, 3));
    let (mut one, mut n) = (null_mut(), 0);
    while next(all, 1, &mut one, &mut n) == 0 && n == 1 {
        let name = |kind: u32| { let mut p = null_mut(); transmute::<usize, extern "system" fn(H, u32, *mut *mut u16) -> i32>(method(one, 5))(one, kind, &mut p); taken(p) };
        let (title, id, mut exe) = (name(0), name(0x8001_8001), String::new());
        let mut more = null_mut();
        if transmute::<usize, extern "system" fn(H, *const Guid, *mut H) -> i32>(method(one, 0))(one, &item2, &mut more) >= 0 {
            let mut p = null_mut();
            transmute::<usize, extern "system" fn(H, *const (Guid, u32), *mut *mut u16) -> i32>(method(more, 17))(more, &target, &mut p);
            exe = taken(p).to_lowercase();
            free(more);
        }
        free(one);
        if id == "Microsoft.Windows.Explorer" { exe = std::env::var("windir").unwrap_or("c:\\windows".into()).to_lowercase() + "\\explorer.exe"; }
        out.push(Entry { name: title, id, exe });
    }
    free(all);
    Ok(out)
}
/// Runs something that needs COM on a thread of its own.
fn com<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    thread::spawn(move || { unsafe { CoInitializeEx(null_mut(), 2) }; f() }).join().map_err(|_| "looking into the Start menu failed".to_string())?
}
pub fn all() -> R<Vec<Entry>> { com(|| unsafe { entries() }) }

/// The one entry that is meant, or an error with the names to choose from.
pub fn pick<'a>(all: &'a [Entry], q: &str) -> R<&'a Entry> {
    let low = q.trim().to_lowercase();
    if low.is_empty() { return Err("say which program".into()) }
    let names = |v: &[&Entry]| v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ");
    for test in [|n: &str, q: &str| n == q, |n: &str, q: &str| n.starts_with(q), |n: &str, q: &str| n.contains(q)] {
        let hit: Vec<&Entry> = all.iter().filter(|e| test(&e.name.to_lowercase(), &low)).collect();
        let kinds: HashSet<&str> = hit.iter().map(|e| e.id.as_str()).collect();
        if kinds.len() == 1 { return Ok(hit[0]) }
        if kinds.len() > 1 { return Err(format!("several programs fit, call open again with the exact name: {}", names(&hit))) }
    }
    Err(format!("there is no '{q}' in the Start menu. This is the whole list, so searching with the Windows key or win+r finds nothing more. If an entry below is the same program under another name (names can be in the user's language), open that. Else end your turn: tell the user that it is not installed on this PC, and offer one entry that could do the job, if there is one. The list: {}", names(&all.iter().filter(|e| guard::may_start(e).is_ok()).collect::<Vec<_>>())))
}

/// Tells Windows to start the entry.
fn launch(id: &str) -> R<()> {
    let id = wide(&format!("shell:AppsFolder\\{id}"));
    com(move || if unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), id.as_ptr(), null(), null(), 1) } > 32 { Ok(()) } else { Err("Windows did not start it".into()) })
}

/// Asks if needed, starts the program and waits for its window. `windows` lists the open windows, `front` brings one to the front.
pub fn open(q: &str, windows: fn() -> Vec<H>, front: fn(H) -> R<String>) -> R<String> {
    let list = all()?;
    let e = pick(&list, q)?.clone();
    guard::permit_start(&e)?;
    run(&e, windows, front)
}
fn run(e: &Entry, windows: fn() -> Vec<H>, front: fn(H) -> R<String>) -> R<String> {
    let key = guard::key(e);
    let mine = |h: &H| guard::app_of(*h).is_ok_and(|a| guard::is_app(&a.path, &key));
    let before: Vec<H> = windows().into_iter().filter(|h| mine(h)).collect();
    // A program that runs already is used as it is. A second start would open another window or lose what the user has there.
    if let Some(h) = before.first() { return front(*h).map(|s| format!("{} was already running and is not started again, {s}. Go on in this window", e.name)) }
    launch(&e.id)?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(8) {
        thread::sleep(Duration::from_millis(60));
        if guard::stopped() { return Err("STOPPED by the user. Wait until the user writes.".into()) }
        // A new window, or after a moment also one that was there before.
        let old = t.elapsed() > Duration::from_millis(2500);
        if let Some(h) = windows().into_iter().find(|h| mine(h) && (old || !before.contains(h))) { return front(h).map(|s| format!("{} is open, {s}", e.name)) }
    }
    Ok(format!("{} was started, but no window of it is there yet. Look at the picture.", e.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(name: &str, id: &str, exe: &str) -> Entry { Entry { name: name.into(), id: id.into(), exe: exe.into() } }
    #[test]
    fn picks_the_meant_program() {
        let v = [e("Rechner", "calc!App", ""), e("Paint", "p!App", ""), e("Paint 3D", "p3!App", ""), e("Word", "w", "c:\\w.exe"), e("Wordpad", "wp", "c:\\wp.exe")];
        assert_eq!(pick(&v, " rechner").unwrap().id, "calc!App");
        assert_eq!(pick(&v, "Paint").unwrap().id, "p!App");
        assert!(pick(&v, "wor").unwrap_err().contains("Word, Wordpad"));
        assert!(pick(&v, "Excel").unwrap_err().contains("Rechner, Paint"));
        assert!(pick(&v, " ").is_err());
    }
    #[test]
    fn dangerous_programs_stay_locked() {
        for x in [e("Terminal", "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", ""), e("Claude", "Claude_pzs8sxrjxfjjc!Claude", ""), e("Einstellungen", "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", ""), e("cmd", "x", "c:\\windows\\system32\\cmd.exe"),
            e("Entfernen", "x", "c:\\windows\\system32\\msiexec.exe"), e("Uninstall Foo", "x", "c:\\foo\\unins000.exe"), e("Spiel", "x", ""), e("Hilfe", "x", "c:\\foo\\help.chm"), e("Steuerung", "x", "c:\\windows\\system32\\control.exe")] { assert!(guard::may_start(&x).is_err(), "{x:?}"); }
        for x in [e("Rechner", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""), e("Steam", "x", "c:\\program files (x86)\\steam\\steam.exe")] { assert!(guard::may_start(&x).is_ok(), "{x:?}"); }
        let k = guard::key(&e("Rechner", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""));
        assert!(guard::is_app("c:\\program files\\windowsapps\\microsoft.windowscalculator_11.2502.2.0_x64__8wekyb3d8bbwe\\calculatorapp.exe", &k));
        for other in ["c:\\users\\x\\windowsapps\\microsoft.windowscalculator_1_x64__8wekyb3d8bbwe\\a.exe", "c:\\program files\\windowsapps\\microsoft.windowscalculator_1_x64__other\\a.exe"] { assert!(!guard::is_app(other, &k)); }
    }
    /// Starts two harmless programs for a moment and closes only the windows that are new.
    #[test]
    #[ignore]
    fn starts_real_programs() {
        for q in ["Zeichentabelle", "Medienwiedergabe"] {
            let before = crate::serve::windows();
            let e = pick(&all().unwrap(), q).unwrap().clone();
            guard::may_start(&e).unwrap();
            let t = Instant::now();
            println!("start: {:?} after {} ms", run(&e, crate::serve::windows, |h| Ok(format!("window '{}'", title_of(h)))), t.elapsed().as_millis());
            for h in crate::serve::windows() { if !before.contains(&h) && guard::app_of(h).is_ok_and(|a| guard::is_app(&a.path, &guard::key(&e))) { println!("start: closed '{}'", title_of(h)); unsafe { PostMessageW(h, 0x10, 0, 0) }; } }
        }
    }
    /// Real Start menu, starts nothing.
    #[test]
    #[ignore]
    fn reads_the_start_menu() {
        let v = all().unwrap();
        println!("{} entries, {} can be started", v.len(), v.iter().filter(|e| guard::may_start(e).is_ok()).count());
        for q in ["Rechner", "Firefox", "Explorer", "Editor", "Steam", "Paint"] { println!("{q}: {:?}", pick(&v, q).map(|e| (e, guard::may_start(e)))); }
    }
}
