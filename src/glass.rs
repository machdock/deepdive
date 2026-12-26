//! Glass: shows what is behind the window, bent at the edges and soft in the middle. Small buffers, no graphics card needed.
use crate::{ffi::*, gfx::Dib, R};
use std::ptr::null_mut;

/// A pixel near the edge: where it lies, how far it looks inwards, how soft, how much of it is inside, how much light it catches.
struct Edge { at: u32, dx: i8, dy: i8, soft: u8, cover: u8, light: u8 }

pub struct Glass { src: Dib, soft: Vec<[u8; 3]>, sw: usize, sh: usize, edges: Vec<Edge>, inner: Vec<(u32, u32)>, shape: [i32; 5], sum: u64, pub ready: bool }

const DOWN: usize = 4;

impl Glass {
    pub fn new(w: i32, h: i32) -> R<Glass> {
        let (sw, sh) = (w as usize / DOWN + 1, h as usize / DOWN + 1);
        Ok(Glass { src: Dib::new(w, h)?, soft: vec![[0; 3]; sw * sh], sw, sh, edges: vec![], inner: vec![], shape: [0; 5], sum: 0, ready: false })
    }
    #[cfg(test)]
    pub fn picture(&mut self) -> &mut [u8] { self.src.bytes_mut() }

    /// Takes the picture behind the window. Only `rows` lines are needed while the window is small. Says if anything changed.
    pub fn grab(&mut self, x: i32, y: i32, rows: i32, dark: bool) -> bool {
        let rows = rows.min(self.src.h);
        let ok = unsafe {
            let dc = GetDC(null_mut());
            let ok = BitBlt(self.src.dc, 0, 0, self.src.w, rows, dc, x, y, 0x00CC0020);
            ReleaseDC(null_mut(), dc);
            ok != 0
        };
        if !ok { self.ready = false; return false }
        let used = (self.src.w * rows * 4) as usize;
        let mut sum = rows as u64 ^ (dark as u64) << 40;
        for c in self.src.bytes()[..used].chunks_exact(8) { sum = (sum.rotate_left(5) ^ u64::from_ne_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])).wrapping_mul(0x517C_C1B7_2722_0A95); }
        if sum == self.sum && self.ready { return false }
        self.sum = sum;
        self.soften(rows as usize, dark);
        self.ready = true;
        true
    }
    /// A small, blurred and slightly more colorful copy.
    pub fn soften(&mut self, rows: usize, dark: bool) {
        let (w, sw) = (self.src.w as usize, self.sw);
        let n = (rows / DOWN + 1).min(self.sh);
        let mut a = vec![[0i32; 3]; sw * n];
        let p = self.src.bytes();
        let mut mean = 0i64;
        for y in 0..n { for x in 0..sw {
            let mut s = [0i32; 3];
            for j in 0..DOWN { for i in 0..DOWN {
                let q = ((y * DOWN + j).min(rows - 1) * w + (x * DOWN + i).min(w - 1)) * 4;
                for c in 0..3 { s[c] += p[q + c] as i32; }
            } }
            let s = s.map(|v| v / (DOWN * DOWN) as i32);
            let gray = (s[0] + 2 * s[1] + s[2]) / 4;
            mean += gray as i64;
            a[y * sw + x] = s.map(|v| gray + (v - gray) * 13 / 10);
        } }
        // Three box blurs come close to a round one.
        let mut b = vec![[0i32; 3]; a.len()];
        for _ in 0..3 {
            for (len, count, step, jump) in [(sw, n, 1, sw), (n, sw, sw, 1)] {
                for line in 0..count {
                    let at = |i: isize| line * jump + i.clamp(0, len as isize - 1) as usize * step;
                    let mut s = [0i32; 3];
                    for i in -2..=2 { for c in 0..3 { s[c] += a[at(i)][c]; } }
                    for i in 0..len as isize {
                        b[at(i)] = s.map(|v| v / 5);
                        for c in 0..3 { s[c] += a[at(i + 3)][c] - a[at(i - 2)][c]; }
                    }
                }
                std::mem::swap(&mut a, &mut b);
            }
        }
        // Text has to stay readable: a bright picture gets darker under light text, and the other way round.
        let mean = (mean / a.len() as i64) as i32;
        let far = if dark { mean } else { 255 - mean };
        let gain = (256 * 90 / far.max(90)).min(256);
        for (o, v) in self.soft.iter_mut().zip(&a) { *o = v.map(|v| (if dark { v.max(0) * gain >> 8 } else { 255 - ((255 - v).max(0) * gain >> 8) }).clamp(0, 255) as u8); }
    }

    /// Prepares the edge for a panel of this place, size and roundness, in real pixels.
    pub fn form(&mut self, x: f32, y: f32, w: f32, h: f32, rad: f32, k: f32) {
        let shape = [x, y, w, h, rad].map(|v| (v * 8.0) as i32);
        if shape == self.shape { return }
        self.shape = shape;
        self.edges.clear();
        self.inner.clear();
        let band = (22.0 * k).min(h / 2.0 - 1.0);
        let push = (band * 1.25).min(110.0);
        let (iw, ih) = (self.src.w as usize, self.src.h as usize);
        for py in 0..ih {
            let (mut from, mut to) = (0u32, 0u32);
            let fy = py as f32 + 0.5;
            if fy > y - 1.0 && fy < y + h + 1.0 {
                for px in (x as usize).saturating_sub(1)..((x + w) as usize + 2).min(iw) {
                    let fx = px as f32 + 0.5;
                    // Distance to the edge of a rounded box, and the direction straight out of it.
                    let (qx, qy) = (fx - x - w / 2.0, fy - y - h / 2.0);
                    let (ax, ay) = (qx.abs() - w / 2.0 + rad, qy.abs() - h / 2.0 + rad);
                    let len = (ax.max(0.0).powi(2) + ay.max(0.0).powi(2)).sqrt();
                    let d = rad - len - ax.max(ay).min(0.0);
                    if d <= -0.5 { continue }
                    if d >= band { if to == 0 { from = px as u32; } to = px as u32 + 1; continue }
                    let (mut nx, mut ny) = if len > 0.0 { (ax.max(0.0) / len, ay.max(0.0) / len) } else if ax > ay { (1.0, 0.0) } else { (0.0, 1.0) };
                    nx *= qx.signum();
                    ny *= qy.signum();
                    let t = 1.0 - (d / band).clamp(0.0, 1.0);
                    let bend = push * (1.0 - (1.0 - t * t).max(0.0).sqrt());
                    // The light comes from the upper left, and some of it leaves at the lower right.
                    let facing = -(nx * 0.55 + ny * 0.83);
                    let shine = facing.max(0.0).powi(2) + 0.55 * (-facing).max(0.0).powi(2) + 0.12;
                    let rim = (1.0 - (d - 0.9 * k).abs() / (1.1 * k)).max(0.0) * 150.0 + t.powi(3) * 34.0;
                    self.edges.push(Edge { at: (py * iw + px) as u32, dx: (-nx * bend) as i8, dy: (-ny * bend) as i8, soft: ((1.0 - t) * 1.6 * 255.0 + 40.0).min(255.0) as u8, cover: ((d + 0.5).clamp(0.0, 1.0) * 255.0) as u8, light: (rim * shine).min(255.0) as u8 });
                }
            }
            self.inner.push((from, to));
        }
    }

    /// The soft picture between its points.
    #[inline(always)]
    fn smooth(&self, x: usize, y: usize) -> [i32; 3] {
        let (fx, fy) = ((x * 2 + 1).saturating_sub(DOWN), (y * 2 + 1).saturating_sub(DOWN));
        let (i, j) = (fx / (DOWN * 2), fy / (DOWN * 2));
        let (u, v) = ((fx % (DOWN * 2)) as i32, (fy % (DOWN * 2)) as i32);
        let o = j * self.sw + i;
        let below = if j + 1 < self.sh { self.sw } else { 0 };
        let right = (i + 1 < self.sw) as usize;
        let (a, b, c, d) = (self.soft[o], self.soft[o + right], self.soft[o + below], self.soft[o + below + right]);
        std::array::from_fn(|n| ((a[n] as i32 * (8 - u) + b[n] as i32 * u) * (8 - v) + (c[n] as i32 * (8 - u) + d[n] as i32 * u) * v) >> 6)
    }
    /// Lays the drawn window on the glass.
    pub fn under(&self, top: &[u8], out: &mut [u8]) {
        out.copy_from_slice(top);
        if !self.ready { return }
        let (w, h) = (self.src.w as usize, self.src.h as usize);
        for (y, (from, to)) in self.inner.iter().enumerate() {
            for x in *from as usize..*to as usize {
                let q = (y * w + x) * 4;
                let rest = 255 - out[q + 3] as i32;
                if rest == 0 { continue }
                let g = self.smooth(x, y);
                for c in 0..3 { out[q + c] = (out[q + c] as i32 + (g[c] * rest * 257 >> 16)).min(255) as u8; }
                out[q + 3] = 255;
            }
        }
        let src = self.src.bytes();
        for e in &self.edges {
            let (x, y, q) = (e.at as usize % w, e.at as usize / w, e.at as usize * 4);
            let look = |part: i32| { let (x, y) = ((x as i32 + e.dx as i32 * part / 16).clamp(0, w as i32 - 1), (y as i32 + e.dy as i32 * part / 16).clamp(0, h as i32 - 1)); (x as usize, y as usize) };
            let (gx, gy) = look(16);
            let g = self.smooth(gx, gy);
            let rest = (255 - out[q + 3] as i32) * e.cover as i32 / 255;
            let a = out[q + 3] as i32 + rest;
            for c in 0..3 {
                // Blue bends a little more than red, as in real glass.
                let (sx, sy) = look([18, 16, 14][c]);
                let sharp = src[(sy * w + sx) * 4 + c] as i32;
                let v = (g[c] * e.soft as i32 + sharp * (255 - e.soft as i32)) / 255;
                out[q + c] = (out[q + c] as i32 + v * rest / 255 + e.light as i32 * e.cover as i32 / 255).min(a) as u8;
            }
            out[q + 3] = a as u8;
        }
    }
}
