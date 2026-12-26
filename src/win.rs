//! More Win32 bindings, for windows, hooks and drawing.
#![allow(non_snake_case)]
use crate::ffi::*;
use std::{ffi::c_void, sync::OnceLock};

pub type Proc = extern "system" fn(H, u32, usize, isize) -> isize;
#[repr(C)]
pub struct WndClass { pub style: u32, pub proc_: Proc, pub cls_extra: i32, pub wnd_extra: i32, pub inst: H, pub icon: H, pub cursor: H, pub brush: H, pub menu: *const u16, pub name: *const u16 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Msg { pub h: H, pub msg: u32, pub w: usize, pub l: isize, pub time: u32, pub pt: Point }
#[repr(C)]
pub struct MouseHook { pub pt: Point, pub data: u32, pub flags: u32, pub time: u32, pub extra: usize }
#[repr(C)]
pub struct KeyHook { pub vk: u32, pub scan: u32, pub flags: u32, pub time: u32, pub extra: usize }
#[repr(C)]
pub struct BitmapInfo { pub size: u32, pub w: i32, pub h: i32, pub planes: u16, pub bits: u16, pub comp: u32, pub image: u32, pub xppm: i32, pub yppm: i32, pub used: u32, pub important: u32, pub colors: [u32; 3] }
#[repr(C)]
pub struct IconInfo { pub icon: i32, pub x: u32, pub y: u32, pub mask: H, pub color: H }

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassW(c: *const WndClass) -> u16;
    pub fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: H, menu: H, inst: H, param: *const c_void) -> H;
    pub fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    pub fn GetMessageW(m: *mut Msg, h: H, a: u32, b: u32) -> i32;
    pub fn TranslateMessage(m: *const Msg) -> i32;
    pub fn DispatchMessageW(m: *const Msg) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SendMessageW(h: H, m: u32, w: usize, l: isize) -> isize;
    pub fn SetTimer(h: H, id: usize, ms: u32, f: *const c_void) -> usize;
    pub fn KillTimer(h: H, id: usize) -> i32;
    pub fn SetWindowsHookExW(id: i32, f: extern "system" fn(i32, usize, isize) -> isize, inst: H, thread: u32) -> H;
    pub fn UnhookWindowsHookEx(h: H) -> i32;
    pub fn CallNextHookEx(h: H, n: i32, w: usize, l: isize) -> isize;
    pub fn UpdateLayeredWindow(h: H, dst: H, pos: *const Point, size: *const Point, src: H, at: *const Point, key: u32, blend: *const [u8; 4], flags: u32) -> i32;
    pub fn SetWindowDisplayAffinity(h: H, a: u32) -> i32;
    pub fn SetWindowPos(h: H, after: isize, x: i32, y: i32, w: i32, hh: i32, flags: u32) -> i32;
    pub fn WindowFromPoint(p: Point) -> H;
    pub fn GetAncestor(h: H, flags: u32) -> H;
    pub fn GetClassNameW(h: H, buf: *mut u16, n: i32) -> i32;
    pub fn EnumChildWindows(h: H, cb: extern "system" fn(H, isize) -> i32, l: isize) -> i32;
    pub fn GetWindowTextLengthW(h: H) -> i32;
    pub fn SetWindowTextW(h: H, t: *const u16) -> i32;
    pub fn SetFocus(h: H) -> H;
    pub fn RedrawWindow(h: H, r: *const Rect, region: H, flags: u32) -> i32;
    pub fn InvalidateRect(h: H, r: *const Rect, erase: i32) -> i32;
    pub fn LoadCursorW(inst: H, id: usize) -> H;
    pub fn RegisterHotKey(h: H, id: i32, mods: u32, vk: u32) -> i32;
    pub fn CreateIconIndirect(i: *const IconInfo) -> H;
    pub fn SetSystemCursor(cursor: H, id: u32) -> i32;
    pub fn GetTopWindow(h: H) -> H;
    pub fn DestroyWindow(h: H) -> i32;
    pub fn GetWindow(h: H, cmd: u32) -> H;
    pub fn SystemParametersInfoW(a: u32, b: u32, p: *mut Rect, c: u32) -> i32;
    pub fn GetDpiForSystem() -> u32;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn GetWindowLongPtrW(h: H, i: i32) -> isize;
    pub fn SetWindowLongPtrW(h: H, i: i32, v: isize) -> isize;
    pub fn CallWindowProcW(f: isize, h: H, m: u32, w: usize, l: isize) -> isize;
    pub fn GetWindowRect(h: H, r: *mut Rect) -> i32;
    pub fn OpenClipboard(h: H) -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(f: u32, h: H) -> H;
    pub fn CloseClipboard() -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    pub fn CreateDIBSection(dc: H, i: *const BitmapInfo, usage: u32, bits: *mut *mut u8, sec: H, off: u32) -> H;
    pub fn CreateSolidBrush(c: u32) -> H;
    pub fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const c_void) -> H;
    pub fn CreateFontW(h: i32, w: i32, esc: i32, ori: i32, weight: i32, it: u32, un: u32, st: u32, cs: u32, op: u32, cp: u32, q: u32, pf: u32, face: *const u16) -> H;
    pub fn SetTextColor(dc: H, c: u32) -> u32;
    pub fn SetBkColor(dc: H, c: u32) -> u32;
    pub fn SetBkMode(dc: H, m: i32) -> i32;
    pub fn TextOutW(dc: H, x: i32, y: i32, t: *const u16, n: i32) -> i32;
    pub fn GdiFlush() -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(n: *const u16) -> H;
    pub fn CreateEventW(s: *const c_void, manual: i32, init: i32, name: *const u16) -> H;
    pub fn SetEvent(h: H) -> i32;
    pub fn WaitForSingleObject(h: H, ms: u32) -> u32;
    pub fn GlobalAlloc(flags: u32, n: usize) -> H;
    pub fn GlobalLock(h: H) -> *mut u8;
    pub fn GlobalUnlock(h: H) -> i32;
    pub fn GlobalSize(h: H) -> usize;
    pub fn ResetEvent(h: H) -> i32;
    pub fn GetTickCount64() -> u64;
}
#[link(name = "ole32")]
extern "system" {
    pub fn CreateStreamOnHGlobal(g: H, del: i32, out: *mut H) -> i32;
    pub fn GetHGlobalFromStream(s: H, g: *mut H) -> i32;
    pub fn CoInitializeEx(r: H, f: u32) -> i32;
    pub fn CoTaskMemFree(p: H);
    pub fn CoCreateInstance(c: *const Guid, outer: H, ctx: u32, iid: *const Guid, out: *mut H) -> i32;
}

/// Loads functions at run time, because the small Rust toolchain has no import library for them.
macro_rules! dynamic {
    ($dll:literal: $($name:ident($($a:ident: $t:ty),*);)*) => { $(
        pub unsafe fn $name($($a: $t),*) -> i32 {
            static F: OnceLock<usize> = OnceLock::new();
            let f = *F.get_or_init(|| GetProcAddress(LoadLibraryW(wide($dll).as_ptr()), concat!(stringify!($name), "\0").as_ptr()) as usize);
            if f == 0 { return -1 }
            std::mem::transmute::<usize, extern "system" fn($($t),*) -> i32>(f)($($a),*)
        }
    )* };
}
dynamic! { "shell32.dll":
    SHCreateItemFromParsingName(name: *const u16, bind: H, iid: *const Guid, out: *mut H);
    ShellExecuteW(h: H, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32);
}
dynamic! { "gdiplus.dll":
    GdipCreateBitmapFromScan0(w: i32, h: i32, stride: i32, fmt: i32, bits: *mut u8, out: *mut H);
    GdipGetImageGraphicsContext(img: H, g: *mut H);
    GdipSaveImageToStream(img: H, s: H, clsid: *const Guid, params: *const c_void);
    GdipDeleteGraphics(g: H);
    GdipSetSmoothingMode(g: H, m: i32);
    GdipSetTextRenderingHint(g: H, m: i32);
    GdipGraphicsClear(g: H, c: u32);
    GdipCreateSolidFill(c: u32, b: *mut H);
    GdipDeleteBrush(b: H);
    GdipFillEllipse(g: H, b: H, x: f32, y: f32, w: f32, h: f32);
    GdipCreatePen1(c: u32, w: f32, unit: i32, p: *mut H);
    GdipSetPenEndCap(p: H, cap: i32);
    GdipDeletePen(p: H);
    GdipDrawEllipse(g: H, p: H, x: f32, y: f32, w: f32, h: f32);
    GdipDrawLine(g: H, p: H, x1: f32, y1: f32, x2: f32, y2: f32);
    GdipScaleWorldTransform(g: H, x: f32, y: f32, order: i32);
    GdipSetCompositingMode(g: H, m: i32);
    GdipSetClipRect(g: H, x: f32, y: f32, w: f32, h: f32, mode: i32);
    GdipResetClip(g: H);
    GdipSetPenStartCap(p: H, cap: i32);
    GdipDrawArc(g: H, p: H, x: f32, y: f32, w: f32, h: f32, from: f32, sweep: f32);
    GdipCreatePath(mode: i32, p: *mut H);
    GdipAddPathArc(p: H, x: f32, y: f32, w: f32, h: f32, a: f32, s: f32);
    GdipClosePathFigure(p: H);
    GdipDeletePath(p: H);
    GdipFillPath(g: H, b: H, p: H);
    GdipDrawPath(g: H, pen: H, p: H);
    GdipCreateFontFamilyFromName(n: *const u16, coll: H, f: *mut H);
    GdipCreateFont(fam: H, size: f32, style: i32, unit: i32, f: *mut H);
    GdipDeleteFont(f: H);
    GdipDeleteFontFamily(f: H);
    GdipDrawString(g: H, s: *const u16, n: i32, font: H, r: *const [f32; 4], fmt: H, b: H);
    GdipFillPolygon(g: H, b: H, pts: *const [f32; 2], n: i32, mode: i32);
    GdipDrawPolygon(g: H, p: H, pts: *const [f32; 2], n: i32);
    GdipSetPenLineJoin(p: H, join: i32);
    GdipMeasureString(g: H, s: *const u16, n: i32, font: H, r: *const [f32; 4], fmt: H, out: *mut [f32; 4], a: *mut i32, b: *mut i32);
}
dynamic! { "dwmapi.dll":
    DwmGetWindowAttribute(h: H, a: u32, v: *mut u32, n: u32);
}

pub fn screen() -> (i32, i32) { unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) } }
pub fn class_of(h: H) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), 128) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
pub fn title_of(h: H) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), 256) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
