//! Hand-written Win32 bindings, so the build needs no external crates.
#![allow(non_snake_case)]
use std::ffi::c_void;

pub type H = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect { pub l: i32, pub t: i32, pub r: i32, pub b: i32 }
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Point { pub x: i32, pub y: i32 }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MouseInput { pub dx: i32, pub dy: i32, pub data: i32, pub flags: u32, pub time: u32, pub extra: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KeyInput { pub vk: u16, pub scan: u16, pub flags: u32, pub time: u32, pub extra: usize }
#[repr(C)]
pub union InputUnion { pub mouse: MouseInput, pub key: KeyInput }
#[repr(C)]
pub struct Input { pub kind: u32, pub u: InputUnion }

#[repr(C)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);
#[repr(C)]
pub struct GdiplusStartupInput { pub version: u32, pub callback: *const c_void, pub no_thread: i32, pub no_codecs: i32 }

#[link(name = "user32")]
extern "system" {
    pub fn EnumWindows(cb: extern "system" fn(H, isize) -> i32, l: isize) -> i32;
    pub fn IsWindowVisible(h: H) -> i32;
    pub fn IsIconic(h: H) -> i32;
    pub fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
    pub fn GetWindowTextW(h: H, buf: *mut u16, n: i32) -> i32;
    pub fn GetClientRect(h: H, r: *mut Rect) -> i32;
    pub fn ClientToScreen(h: H, p: *mut Point) -> i32;
    pub fn GetForegroundWindow() -> H;
    pub fn SetForegroundWindow(h: H) -> i32;
    pub fn BringWindowToTop(h: H) -> i32;
    pub fn ShowWindow(h: H, cmd: i32) -> i32;
    pub fn AttachThreadInput(a: u32, b: u32, on: i32) -> i32;
    pub fn PostMessageW(h: H, msg: u32, w: usize, l: isize) -> i32;
    pub fn GetDC(h: H) -> H;
    pub fn ReleaseDC(h: H, dc: H) -> i32;
    pub fn PrintWindow(h: H, dc: H, flags: u32) -> i32;
    pub fn SendInput(n: u32, i: *const Input, size: i32) -> u32;
    pub fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    pub fn GetSystemMetrics(i: i32) -> i32;
    pub fn GetCursorPos(p: *mut Point) -> i32;
    pub fn GetAsyncKeyState(vk: i32) -> i16;
    pub fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(dc: H) -> H;
    pub fn CreateCompatibleBitmap(dc: H, w: i32, h: i32) -> H;
    pub fn SelectObject(dc: H, o: H) -> H;
    pub fn DeleteObject(o: H) -> i32;
    pub fn DeleteDC(dc: H) -> i32;
    pub fn BitBlt(d: H, x: i32, y: i32, w: i32, h: i32, s: H, sx: i32, sy: i32, rop: u32) -> i32;
    pub fn StretchBlt(d: H, x: i32, y: i32, w: i32, h: i32, s: H, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32;
    pub fn SetStretchBltMode(dc: H, mode: i32) -> i32;
    pub fn GetPixel(dc: H, x: i32, y: i32) -> u32;
}
// The small Rust toolchain has no import library for GDI+, so it is loaded at run time.
macro_rules! gdiplus {
    ($($name:ident($($a:ident: $t:ty),*);)*) => { $(
        pub unsafe fn $name($($a: $t),*) -> i32 {
            let f = GetProcAddress(LoadLibraryW(wide("gdiplus.dll").as_ptr()), concat!(stringify!($name), "\0").as_ptr());
            if f.is_null() { return -1 }
            std::mem::transmute::<H, extern "system" fn($($t),*) -> i32>(f)($($a),*)
        }
    )* };
}
gdiplus! {
    GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, out: *mut c_void);
    GdipCreateBitmapFromHBITMAP(bmp: H, pal: H, out: *mut H);
    GdipSaveImageToFile(img: H, path: *const u16, clsid: *const Guid, params: *const c_void);
    GdipDisposeImage(img: H);
}
#[link(name = "kernel32")]
extern "system" {
    pub fn LoadLibraryW(name: *const u16) -> H;
    pub fn GetProcAddress(m: H, name: *const u8) -> H;
    pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> H;
    pub fn CloseHandle(h: H) -> i32;
    pub fn QueryFullProcessImageNameW(h: H, flags: u32, buf: *mut u16, n: *mut u32) -> i32;
    pub fn GetCurrentThreadId() -> u32;
}
#[link(name = "advapi32")]
extern "system" {
    pub fn RegGetValueW(key: isize, sub: *const u16, val: *const u16, flags: u32, ty: *mut u32, data: *mut u16, n: *mut u32) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() }
