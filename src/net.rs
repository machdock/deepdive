//! A web socket through Windows' own WinHTTP, and the protected place for the API key.
use crate::{ffi::*, R};
use std::{ffi::c_void, mem::transmute, path::PathBuf, ptr::{null, null_mut}, sync::atomic::{AtomicBool, AtomicPtr, Ordering::SeqCst}};

unsafe fn api(dll: &str, name: &str) -> usize { GetProcAddress(LoadLibraryW(wide(dll).as_ptr()), format!("{name}\0").as_ptr()) as usize }
macro_rules! call {
    ($dll:literal $name:literal ($($t:ty),*) -> $r:ty; $($a:expr),*) => {{
        let f = api($dll, $name);
        if f == 0 { return Err(concat!($name, " fehlt in Windows").into()) }
        transmute::<usize, extern "system" fn($($t),*) -> $r>(f)($($a),*)
    }};
}

/// One thread may send while another one receives.
pub struct Socket { all: [H; 2], ws: AtomicPtr<c_void>, closed: AtomicBool }
unsafe impl Send for Socket {}
unsafe impl Sync for Socket {}

impl Socket {
    pub fn open(host: &str, port: u16, path: &str, secure: bool) -> R<Socket> {
        unsafe {
            let s = call!("winhttp.dll" "WinHttpOpen" (*const u16, u32, *const u16, *const u16, u32) -> H; wide(crate::NAME).as_ptr(), 4, null(), null(), 0);
            let mut me = Socket { all: [s, null_mut()], ws: AtomicPtr::new(null_mut()), closed: AtomicBool::new(false) };
            call!("winhttp.dll" "WinHttpSetTimeouts" (H, i32, i32, i32, i32) -> i32; s, 8000, 8000, 15000, 15000);
            me.all[1] = call!("winhttp.dll" "WinHttpConnect" (H, *const u16, u16, u32) -> H; s, wide(host).as_ptr(), port, 0);
            let q = call!("winhttp.dll" "WinHttpOpenRequest" (H, *const u16, *const u16, *const u16, *const u16, *const c_void, u32) -> H; me.all[1], wide("GET").as_ptr(), wide(path).as_ptr(), null(), null(), null(), if secure { 0x0080_0000 } else { 0 });
            if q.is_null() { return Err("Windows baut keine Verbindung auf.".into()) }
            let ok = call!("winhttp.dll" "WinHttpSetOption" (H, u32, *const c_void, u32) -> i32; q, 114, null(), 0) != 0
                && call!("winhttp.dll" "WinHttpSendRequest" (H, *const u16, u32, *const c_void, u32, u32, usize) -> i32; q, null(), 0, null(), 0, 0, 0) != 0
                && call!("winhttp.dll" "WinHttpReceiveResponse" (H, *mut c_void) -> i32; q, null_mut()) != 0;
            if !ok { close(q); return Err("Keine Verbindung zu Google. Ist das Internet da?".into()) }
            let (mut code, mut n) = (0u32, 4u32);
            call!("winhttp.dll" "WinHttpQueryHeaders" (H, u32, *const u16, *mut u32, *mut u32, *mut u32) -> i32; q, 19 | 0x2000_0000, null(), &mut code, &mut n, null_mut());
            if code == 101 { me.ws.store(call!("winhttp.dll" "WinHttpWebSocketCompleteUpgrade" (H, usize) -> H; q, 0), SeqCst); }
            close(q);
            if me.ws().is_null() { return Err(format!("status {code}")) }
            // Nothing may come for minutes while nobody talks.
            call!("winhttp.dll" "WinHttpSetOption" (H, u32, *const u32, u32) -> i32; me.ws(), 6, &u32::MAX, 4);
            Ok(me)
        }
    }
    fn ws(&self) -> H { self.ws.load(SeqCst) }
    /// Hangs up without waiting, which also ends a thread that reads.
    pub fn kill(&self) { close(self.ws.swap(null_mut(), SeqCst)); }
    pub fn send(&self, t: &str) -> R<()> {
        let rc = unsafe { call!("winhttp.dll" "WinHttpWebSocketSend" (H, u32, *const u8, u32) -> u32; self.ws(), 2, t.as_ptr(), t.len() as u32) };
        if rc == 0 { Ok(()) } else { Err(format!("error {rc}")) }
    }
    /// The next message, or why the other side hung up: its code and words.
    pub fn read(&self) -> Result<Vec<u8>, (u16, String)> {
        let lost = |e: String| (0, e);
        let mut out = vec![];
        let mut part = vec![0u8; 65536];
        loop {
            let (mut n, mut kind) = (0u32, 0u32);
            let rc = (|| -> R<u32> { Ok(unsafe { call!("winhttp.dll" "WinHttpWebSocketReceive" (H, *mut u8, u32, *mut u32, *mut u32) -> u32; self.ws(), part.as_mut_ptr(), part.len() as u32, &mut n, &mut kind) }) })().map_err(lost)?;
            if rc != 0 { return Err((0, format!("error {rc}"))) }
            out.extend(&part[..n as usize]);
            match kind {
                0 | 2 => return Ok(out),
                1 | 3 => {}
                _ => {
                    let (mut code, mut why, mut n) = (0u16, [0u8; 124], 0u32);
                    let _ = (|| -> R<u32> { Ok(unsafe { call!("winhttp.dll" "WinHttpWebSocketQueryCloseStatus" (H, *mut u16, *mut u8, u32, *mut u32) -> u32; self.ws(), &mut code, why.as_mut_ptr(), 123, &mut n) }) })();
                    return Err((code, String::from_utf8_lossy(&why[..n.min(123) as usize]).into()))
                }
            }
        }
    }
    /// Says goodbye. The reading thread then gets the end of the connection.
    pub fn end(&self) { if !self.closed.swap(true, SeqCst) { let _ = (|| -> R<u32> { Ok(unsafe { call!("winhttp.dll" "WinHttpWebSocketShutdown" (H, u16, *const u8, u32) -> u32; self.ws(), 1000, null(), 0) }) })(); } }
}
impl Drop for Socket { fn drop(&mut self) { self.kill(); for h in [self.all[1], self.all[0]] { close(h); } } }
fn close(h: H) { if !h.is_null() { let _ = (|| -> R<i32> { Ok(unsafe { call!("winhttp.dll" "WinHttpCloseHandle" (H) -> i32; h) }) })(); } }

/// One question to a server, with the answer as text.
pub fn post(host: &str, path: &str, body: &str) -> R<String> {
    unsafe {
        let s = call!("winhttp.dll" "WinHttpOpen" (*const u16, u32, *const u16, *const u16, u32) -> H; wide(crate::NAME).as_ptr(), 4, null(), null(), 0);
        call!("winhttp.dll" "WinHttpSetTimeouts" (H, i32, i32, i32, i32) -> i32; s, 8000, 8000, 15000, 20000);
        let c = call!("winhttp.dll" "WinHttpConnect" (H, *const u16, u16, u32) -> H; s, wide(host).as_ptr(), 443, 0);
        let q = call!("winhttp.dll" "WinHttpOpenRequest" (H, *const u16, *const u16, *const u16, *const u16, *const c_void, u32) -> H; c, wide("POST").as_ptr(), wide(path).as_ptr(), null(), null(), null(), 0x0080_0000);
        let r = (|| -> R<String> {
            if q.is_null() { return Err("no connection".into()) }
            let head = wide("Content-Type: application/json\r\n");
            let ok = call!("winhttp.dll" "WinHttpSendRequest" (H, *const u16, u32, *const c_void, u32, u32, usize) -> i32; q, head.as_ptr(), u32::MAX, body.as_ptr() as *const c_void, body.len() as u32, body.len() as u32, 0) != 0
                && call!("winhttp.dll" "WinHttpReceiveResponse" (H, *mut c_void) -> i32; q, null_mut()) != 0;
            if !ok { return Err("no connection".into()) }
            let (mut code, mut n) = (0u32, 4u32);
            call!("winhttp.dll" "WinHttpQueryHeaders" (H, u32, *const u16, *mut u32, *mut u32, *mut u32) -> i32; q, 19 | 0x2000_0000, null(), &mut code, &mut n, null_mut());
            let (mut out, mut part) = (vec![], vec![0u8; 16384]);
            loop {
                let mut got = 0u32;
                if call!("winhttp.dll" "WinHttpReadData" (H, *mut u8, u32, *mut u32) -> i32; q, part.as_mut_ptr(), part.len() as u32, &mut got) == 0 || got == 0 { break }
                out.extend(&part[..got as usize]);
                if out.len() > 2_000_000 { break }
            }
            let t = String::from_utf8_lossy(&out).into_owned();
            if code == 200 { Ok(t) } else { Err(format!("status {code}")) }
        })();
        for h in [q, c, s] { close(h); }
        r
    }
}

/// Opens a page in the user's own browser.
pub fn browse(url: &str) { unsafe { crate::win::ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), 1) }; }

// ---- the key, encrypted by Windows for this user on this PC ----

#[repr(C)]
struct Blob { n: u32, p: *mut u8 }
#[link(name = "kernel32")]
extern "system" { fn LocalFree(h: H) -> H; }

fn seal(d: &[u8], open: bool) -> R<Vec<u8>> {
    let (from, extra) = (Blob { n: d.len() as u32, p: d.as_ptr() as *mut u8 }, Blob { n: 12, p: b"Deepdive key".as_ptr() as *mut u8 });
    let mut to = Blob { n: 0, p: null_mut() };
    // Never shows a window of its own.
    let ok = unsafe {
        if open { call!("crypt32.dll" "CryptUnprotectData" (*const Blob, *mut H, *const Blob, H, H, u32, *mut Blob) -> i32; &from, null_mut(), &extra, null_mut(), null_mut(), 1, &mut to) }
        else { call!("crypt32.dll" "CryptProtectData" (*const Blob, *const u16, *const Blob, H, H, u32, *mut Blob) -> i32; &from, null(), &extra, null_mut(), null_mut(), 1, &mut to) }
    };
    if ok == 0 || to.p.is_null() { return Err("Windows kann den Key nicht schützen.".into()) }
    unsafe {
        let v = std::slice::from_raw_parts(to.p, to.n as usize).to_vec();
        std::ptr::write_bytes(to.p, 0, to.n as usize);
        LocalFree(to.p as H);
        Ok(v)
    }
}
thread_local! { static WHO: std::cell::Cell<&'static str> = const { std::cell::Cell::new("gemini") }; }
fn file() -> PathBuf { let n = format!("deepdive_{}.key", WHO.with(|w| w.get())); std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(&n))).unwrap_or(n.into()) }
/// On a USB stick the key also lies in a second file that every PC can read, because Windows' own protection only opens for this user on this PC.
/// That file is only scrambled, not safe: whoever holds the stick can get the key out of it.
fn stick_file() -> PathBuf { file().with_file_name(format!("deepdive_{}_stick.key", WHO.with(|w| w.get()))) }
extern "system" { fn GetDriveTypeW(root: *const u16) -> u32; }
fn on_stick() -> bool {
    let Ok(p) = std::env::current_exe() else { return false };
    let root: Vec<u16> = p.to_string_lossy().chars().take(3).collect::<String>().encode_utf16().chain([0]).collect();
    unsafe { GetDriveTypeW(root.as_ptr()) == 2 }
}
fn scramble(d: &[u8]) -> Vec<u8> { d.iter().enumerate().map(|(i, b)| b ^ b"Deepdive auf dem Stick"[i % 22] ^ (i as u8).wrapping_mul(31)).collect() }
/// The same key functions for another maker: "gemini", "openai" or "openrouter".
pub fn of<T>(who: &'static str, f: impl FnOnce() -> T) -> T { let old = WHO.with(|w| w.replace(who)); let r = f(); WHO.with(|w| w.set(old)); r }
pub fn load_key() -> Option<String> {
    let own = std::fs::read(file()).ok().and_then(|d| seal(&d, true).ok()).and_then(|d| String::from_utf8(d).ok());
    if let Some(k) = &own { if on_stick() && !stick_file().is_file() { let _ = std::fs::write(stick_file(), scramble(k.as_bytes())); } }
    own.or_else(|| String::from_utf8(scramble(&std::fs::read(stick_file()).ok()?)).ok().filter(|k| k.len() >= 20 && k.chars().all(|c| c.is_ascii_graphic())))
}
/// At the start on a stick: writes the file every PC can read, if this PC can open the key.
pub fn carry() { for w in ["gemini", "openai", "openrouter"] { of(w, || if on_stick() && !stick_file().is_file() { let _ = load_key(); }) } }
pub fn has_key() -> bool { file().is_file() || stick_file().is_file() }
pub fn save_key(k: &str) -> R<()> {
    let k = k.trim();
    if k.len() < 20 || k.len() > 300 || !k.chars().all(|c| c.is_ascii_graphic()) { return Err("Das sieht nicht wie ein API-Key aus. Kopier ihn ganz heraus und füg ihn hier ein.".into()) }
    if on_stick() { let _ = std::fs::write(stick_file(), scramble(k.as_bytes())); }
    std::fs::write(file(), seal(k.as_bytes(), false)?).map_err(|e| format!("Der Key lässt sich nicht speichern: {e}"))
}
pub fn forget_key() { let _ = std::fs::remove_file(file()); let _ = std::fs::remove_file(stick_file()); }

/// One question to any server that speaks HTTP, with a key if it wants one. The answer of a refusal comes back with its number.
pub fn ask(url: &str, key: Option<&str>, body: &str) -> Result<String, (u32, String)> {
    let (secure, rest) = match url.strip_prefix("https://") { Some(r) => (true, r), None => (false, url.strip_prefix("http://").ok_or((0, "the address must begin with http:// or https://".to_string()))?) };
    let (at, path) = rest.split_once('/').map_or((rest, String::from("/")), |(a, p)| (a, format!("/{p}")));
    let (host, port) = match at.rsplit_once(':') { Some((h, p)) => (h, p.parse::<u16>().map_err(|_| (0, "the port in the address is not a number".to_string()))?), None => (at, if secure { 443 } else { 80 }) };
    if host.is_empty() { return Err((0, "the address has no server".into())) }
    send(secure, host, port, &path, key, body).unwrap_or_else(|e| Err((0, e)))
}
fn send(secure: bool, host: &str, port: u16, path: &str, key: Option<&str>, body: &str) -> R<Result<String, (u32, String)>> {
    unsafe {
        let s = call!("winhttp.dll" "WinHttpOpen" (*const u16, u32, *const u16, *const u16, u32) -> H; wide(crate::NAME).as_ptr(), 4, null(), null(), 0);
        call!("winhttp.dll" "WinHttpSetTimeouts" (H, i32, i32, i32, i32) -> i32; s, 8000, 8000, 60000, 300000);
        let c = call!("winhttp.dll" "WinHttpConnect" (H, *const u16, u16, u32) -> H; s, wide(host).as_ptr(), port, 0);
        let q = call!("winhttp.dll" "WinHttpOpenRequest" (H, *const u16, *const u16, *const u16, *const u16, *const c_void, u32) -> H; c, wide("POST").as_ptr(), wide(path).as_ptr(), null(), null(), null(), if secure { 0x0080_0000 } else { 0 });
        let r = (|| -> R<Result<String, (u32, String)>> {
            let none = || (0u32, "no connection".to_string());
            if q.is_null() { return Ok(Err(none())) }
            let head = wide(&format!("Content-Type: application/json\r\n{}", key.map_or(String::new(), |k| format!("Authorization: Bearer {k}\r\nX-Title: Deepdive\r\n"))));
            let ok = call!("winhttp.dll" "WinHttpSendRequest" (H, *const u16, u32, *const c_void, u32, u32, usize) -> i32; q, head.as_ptr(), u32::MAX, body.as_ptr() as *const c_void, body.len() as u32, body.len() as u32, 0) != 0
                && call!("winhttp.dll" "WinHttpReceiveResponse" (H, *mut c_void) -> i32; q, null_mut()) != 0;
            if !ok { return Ok(Err(none())) }
            let (mut code, mut n) = (0u32, 4u32);
            call!("winhttp.dll" "WinHttpQueryHeaders" (H, u32, *const u16, *mut u32, *mut u32, *mut u32) -> i32; q, 19 | 0x2000_0000, null(), &mut code, &mut n, null_mut());
            let (mut out, mut part) = (vec![], vec![0u8; 16384]);
            loop {
                let mut got = 0u32;
                if call!("winhttp.dll" "WinHttpReadData" (H, *mut u8, u32, *mut u32) -> i32; q, part.as_mut_ptr(), part.len() as u32, &mut got) == 0 || got == 0 { break }
                out.extend(&part[..got as usize]);
                if out.len() > 4_000_000 { break }
            }
            let t = String::from_utf8_lossy(&out).into_owned();
            Ok(if code == 200 { Ok(t) } else { Err((code, t.chars().take(400).collect())) })
        })();
        for h in [q, c, s] { close(h); }
        r
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn scramble_goes_both_ways() { let k = b"only-a-test-text-and-not-a-key-1234"; assert_ne!(super::scramble(k), k); assert_eq!(super::scramble(&super::scramble(k)), k); }
    use super::*;
    #[test]
    fn key_is_sealed() {
        let s = seal(b"AQ.test-only-not-a-key-123456", false).unwrap();
        assert!(!s.windows(9).any(|w| w == b"test-only"));
        assert_eq!(seal(&s, true).unwrap(), b"AQ.test-only-not-a-key-123456");
        assert!(seal(&s[1..], true).is_err() && save_key("kurz").is_err() && save_key("mit leerzeichen drin aber lang genug").is_err());
    }
}
