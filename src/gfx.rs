//! Drawing in memory with GDI+, and JPEG pictures that never touch the disk.
use crate::{ffi::*, win::*, R};
use std::{ptr::{null, null_mut}, sync::OnceLock};

/// A 32 bit picture in memory that both GDI and GDI+ can draw on.
pub struct Dib { pub dc: H, bmp: H, old: H, pub bits: *mut u8, pub w: i32, pub h: i32 }

impl Dib {
    pub fn new(w: i32, h: i32) -> R<Dib> {
        let i = BitmapInfo { size: 40, w, h: -h, planes: 1, bits: 32, comp: 0, image: 0, xppm: 0, yppm: 0, used: 0, important: 0, colors: [0; 3] };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &i, 0, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() { DeleteDC(dc); return Err("Windows has no memory for a picture".into()) }
            Ok(Dib { dc, bmp, old: SelectObject(dc, bmp), bits, w, h })
        }
    }
    pub fn len(&self) -> usize { (self.w * self.h * 4) as usize }
    pub fn bytes(&self) -> &[u8] { unsafe { GdiFlush(); std::slice::from_raw_parts(self.bits, self.len()) } }
    pub fn bytes_mut(&mut self) -> &mut [u8] { unsafe { GdiFlush(); std::slice::from_raw_parts_mut(self.bits, self.len()) } }
    /// Copies a part of another picture, scaled smoothly.
    pub fn paste(&mut self, src: &Dib, from: [i32; 4], to: [i32; 4]) {
        unsafe {
            SetStretchBltMode(self.dc, 4);
            StretchBlt(self.dc, to[0], to[1], to[2], to[3], src.dc, from[0], from[1], from[2], from[3], 0x00CC0020);
        }
    }
    pub fn jpeg(&self) -> R<Vec<u8>> {
        start()?;
        let fail = |w: &str| format!("cannot make a picture ({w})");
        let clsid = Guid(0x557CF401, 0x1A04, 0x11D3, [0x9A, 0x73, 0, 0, 0xF8, 0x1E, 0xF3, 0x2E]);
        unsafe {
            GdiFlush();
            let (mut img, mut s, mut g) = (null_mut(), null_mut(), null_mut());
            if GdipCreateBitmapFromScan0(self.w, self.h, self.w * 4, 0x22009, self.bits, &mut img) != 0 { return Err(fail("bitmap")) }
            CreateStreamOnHGlobal(null_mut(), 1, &mut s);
            let ok = !s.is_null() && GdipSaveImageToStream(img, s, &clsid, null()) == 0 && GetHGlobalFromStream(s, &mut g) == 0;
            GdipDisposeImage(img);
            let out = if ok {
                let p = GlobalLock(g);
                let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
                GlobalUnlock(g);
                // The memory block can be longer than the file, so cut after the end marker.
                let end = v.windows(2).rposition(|x| x == [0xFF, 0xD9]).map_or(v.len(), |i| i + 2);
                Ok(v[..end].to_vec())
            } else { Err(fail("jpeg")) };
            release(s);
            out
        }
    }
    pub fn canvas(&mut self) -> Canvas {
        let _ = start();
        let (mut img, mut g) = (null_mut(), null_mut());
        unsafe {
            GdipCreateBitmapFromScan0(self.w, self.h, self.w * 4, 0xE200B, self.bits, &mut img);
            GdipGetImageGraphicsContext(img, &mut g);
            GdipSetSmoothingMode(g, 4);
            GdipSetTextRenderingHint(g, 4);
        }
        Canvas { img, g }
    }
}
impl Drop for Dib {
    fn drop(&mut self) { unsafe { SelectObject(self.dc, self.old); DeleteObject(self.bmp); DeleteDC(self.dc); } }
}

/// Calls IUnknown::Release.
pub unsafe fn release(o: H) {
    if o.is_null() { return }
    let vt = *(o as *const *const usize);
    std::mem::transmute::<usize, extern "system" fn(H) -> u32>(*vt.add(2))(o);
}

fn start() -> R<()> {
    static RC: OnceLock<i32> = OnceLock::new();
    let rc = *RC.get_or_init(|| unsafe {
        let mut t = 0;
        GdiplusStartup(&mut t, &GdiplusStartupInput { version: 1, callback: null(), no_thread: 0, no_codecs: 0 }, null_mut())
    });
    if rc == 0 { Ok(()) } else { Err(format!("GDI+ does not start ({rc})")) }
}

/// Colors are 0xAARRGGBB.
pub struct Canvas { img: H, g: H }
impl Drop for Canvas { fn drop(&mut self) { unsafe { GdipDeleteGraphics(self.g); GdipDisposeImage(self.img); } } }
impl Canvas {
    fn brush(&self, c: u32, f: impl Fn(H)) { unsafe { let mut b = null_mut(); GdipCreateSolidFill(c, &mut b); f(b); GdipDeleteBrush(b); } }
    fn pen(&self, c: u32, w: f32, f: impl Fn(H)) { unsafe { let mut p = null_mut(); GdipCreatePen1(c, w, 2, &mut p); f(p); GdipDeletePen(p); } }
    fn path(&self, r: [f32; 4], rad: f32, f: impl Fn(H)) {
        let ([x, y, w, h], d) = (r, (rad * 2.0).max(0.1));
        unsafe {
            let mut p = null_mut();
            GdipCreatePath(0, &mut p);
            GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
            f(p);
            GdipDeletePath(p);
        }
    }
    /// Everything after this is drawn `k` times as large.
    pub fn zoom(&self, k: f32) { unsafe { GdipScaleWorldTransform(self.g, k, k, 0); } }
    /// Fills a shape and forgets what was below it.
    pub fn replace(&self, c: u32, r: [f32; 4], rad: f32) { unsafe { GdipSetCompositingMode(self.g, 1); } self.fill(c, r, rad); unsafe { GdipSetCompositingMode(self.g, 0); } }
    pub fn clip(&self, r: Option<[f32; 4]>) { unsafe { match r { Some([x, y, w, h]) => GdipSetClipRect(self.g, x, y, w, h, 0), None => GdipResetClip(self.g) }; } }
    /// A line through several points with round ends.
    pub fn strokes(&self, c: u32, w: f32, pts: &[[f32; 2]]) {
        self.pen(c, w, |p| unsafe { GdipSetPenStartCap(p, 2); GdipSetPenEndCap(p, 2); for q in pts.windows(2) { GdipDrawLine(self.g, p, q[0][0], q[0][1], q[1][0], q[1][1]); } })
    }
    pub fn arc(&self, c: u32, w: f32, x: f32, y: f32, r: f32, from: f32, sweep: f32) { self.pen(c, w, |p| unsafe { GdipDrawArc(self.g, p, x - r, y - r, r * 2.0, r * 2.0, from, sweep); }) }
    pub fn clear(&self, c: u32) { unsafe { GdipGraphicsClear(self.g, c); } }
    pub fn disc(&self, c: u32, x: f32, y: f32, r: f32) { self.brush(c, |b| unsafe { GdipFillEllipse(self.g, b, x - r, y - r, r * 2.0, r * 2.0); }) }
    pub fn ring(&self, c: u32, x: f32, y: f32, r: f32, w: f32) { self.pen(c, w, |p| unsafe { GdipDrawEllipse(self.g, p, x - r, y - r, r * 2.0, r * 2.0); }) }
    pub fn line(&self, c: u32, a: [f32; 2], b: [f32; 2], w: f32, arrow: bool) {
        self.pen(c, w, |p| unsafe { GdipSetPenEndCap(p, if arrow { 0x14 } else { 2 }); GdipDrawLine(self.g, p, a[0], a[1], b[0], b[1]); })
    }
    pub fn fill(&self, c: u32, r: [f32; 4], rad: f32) { self.path(r, rad, |p| self.brush(c, |b| unsafe { GdipFillPath(self.g, b, p); })) }
    pub fn frame(&self, c: u32, r: [f32; 4], rad: f32, w: f32) { self.path(r, rad, |p| self.pen(c, w, |q| unsafe { GdipDrawPath(self.g, q, p); })) }
    /// Draws text wrapped into the box and returns the size it needs. Color 0 only measures.
    pub fn text(&self, c: u32, r: [f32; 4], size: f32, bold: bool, s: &str) -> (f32, f32) {
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut out = [0f32; 4];
        unsafe {
            let (mut fam, mut font, mut a, mut n) = (null_mut(), null_mut(), 0, 0);
            GdipCreateFontFamilyFromName(wide("Segoe UI").as_ptr(), null_mut(), &mut fam);
            GdipCreateFont(fam, size, bold as i32, 2, &mut font);
            GdipMeasureString(self.g, t.as_ptr(), t.len() as i32, font, &r, null_mut(), &mut out, &mut a, &mut n);
            if c != 0 { self.brush(c, |b| { GdipDrawString(self.g, t.as_ptr(), t.len() as i32, font, &r, null_mut(), b); }) }
            GdipDeleteFont(font);
            GdipDeleteFontFamily(fam);
        }
        (out[2], out[3])
    }
    /// A pointer with round corners. Its tip is at the top left, at x and y. An outline makes it readable on every background.
    pub fn dart(&self, x: f32, y: f32, size: f32, fill: u32, outline: Option<u32>) { self.dart_at(x, y, size, 0.0, fill, outline) }
    /// The same pointer, turned around its tip by `turn` (in radians, clockwise).
    pub fn dart_at(&self, x: f32, y: f32, size: f32, turn: f32, fill: u32, outline: Option<u32>) {
        let (sin, cos) = turn.sin_cos();
        let at = |dx: f32, dy: f32, u: f32, v: f32| [x + dx + (u * cos - v * sin) * size, y + dy + (u * sin + v * cos) * size];
        let shape = |c: u32, w: f32, dx: f32, dy: f32| {
            let p = [at(dx, dy, 0.0, 0.0), at(dx, dy, 0.92, 0.37), at(dx, dy, 0.5, 0.5), at(dx, dy, 0.37, 0.92)];
            self.brush(c, |b| unsafe { GdipFillPolygon(self.g, b, p.as_ptr(), 4, 0); });
            self.pen(c, w * size, |q| unsafe { GdipSetPenLineJoin(q, 2); GdipDrawPolygon(self.g, q, p.as_ptr(), 4); });
        };
        if let Some(o) = outline {
            for i in 0..4 { shape(0x12000000, 0.42 + i as f32 * 0.06, 0.0, size * 0.07); }
            shape(o, 0.40, 0.0, 0.0);
        }
        shape(fill, 0.17, 0.0, 0.0);
    }
    /// The sign of the program: a dark disc with a light rim and the pointer in it, like the dart itself. A soft glow in the brain's
    /// color breathes around it, and two arcs run around it while something is going on.
    pub fn orb(&self, x: f32, y: f32, r: f32, tint: [u32; 3], lively: f32, t: f32) {
        let l = lively.clamp(0.0, 1.0);
        let b = r * 0.74 * (1.0 + 0.025 * (t * std::f32::consts::TAU).sin() * l);
        for i in 0..7 { self.disc(((4.0 + 9.0 * l) as u32) << 24 | tint[1] & 0xFFFFFF, x, y, b * (1.05 + 0.07 * i as f32 * (0.5 + l))); }
        self.disc(0xFF0C0C0E, x, y, b);
        self.ring(0xFFFFFFFF, x, y, b, r * 0.065);
        if l > 0.5 {
            for (k, a) in [(0.0, 0xFF000000u32), (180.0, 0x90000000)] { self.arc(a | tint[1] & 0xFFFFFF, r * 0.1, x, y, b + r * 0.2, t * 360.0 + k, 100.0); }
        } else { self.ring((((0.25 + l) * 160.0) as u32) << 24 | tint[1] & 0xFFFFFF, x, y, b + r * 0.2, r * 0.06); }
        self.dart(x - b * 0.3, y - b * 0.33, b * 0.72, 0xFFFFFFFF, None);
    }
    /// The soft cloud that stands for Deepdive: six round lobes, light at the rim and deeper inside, with the pointer in its middle.
    /// `lively` goes from 0 (gray, resting) to 1 (full color), `t` runs from 0 to 1 and lets it breathe.
    pub fn cloud(&self, x: f32, y: f32, r: f32, tint: [u32; 3], lively: f32, t: f32) {
        let rest = [0xD9DFE8u32, 0xA3B3C6, 0x7E92AD];
        let part = |c: u32, i: u32| (c >> (16 - 8 * i) & 255) as f32;
        let blend = |a: u32, b: u32, f: f32| (0..3).fold(0xFF000000u32, |o, i| o | ((part(a, i) + (part(b, i) - part(a, i)) * f.clamp(0.0, 1.0)) as u32) << (16 - 8 * i));
        let pal: Vec<u32> = (0..3).map(|i| blend(rest[i], tint[i], lively)).collect();
        let shape = |c: u32, cy: f32, s: f32| {
            self.disc(c, x, cy, r * 0.6 * s);
            for i in 0..6 {
                let a = (30.0 + 60.0 * i as f32).to_radians();
                let wave = 1.0 + 0.05 * ((t + i as f32 / 6.0) * std::f32::consts::TAU).sin() * (0.4 + 0.6 * lively);
                self.disc(c, x + a.cos() * r * 0.5 * s, cy + a.sin() * r * 0.5 * s, r * 0.44 * s * wave);
            }
        };
        for i in 0..7 { self.disc(0x0A000000 | pal[1] & 0xFFFFFF, x, y, r * (1.0 + 0.05 * i as f32 * (0.6 + lively))); }
        shape(0x20000000 | pal[2] & 0xFFFFFF, y + r * 0.05, 1.04);
        let n = 16;
        for j in 0..n {
            let f = j as f32 / (n - 1) as f32;
            let c = if f < 0.4 { blend(pal[0], pal[1], f / 0.4) } else { blend(pal[1], pal[2], (f - 0.4) / 0.6) };
            shape(c, y + r * 0.13 * f, 1.0 - 0.7 * f);
        }
        self.dart(x - r * 0.25, y - r * 0.28, r * 0.6, blend(0xFF22344A, 0xFF0B3466, lively), None);
    }
}
