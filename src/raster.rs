//! Pixel-level helpers on premultiplied tiny-skia pixmaps.

use crate::color::Rgba;
use rayon::prelude::*;
use tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapMut, PixmapPaint, PremultipliedColorU8, Transform};

pub fn new_pixmap(w: u32, h: u32) -> Pixmap {
    Pixmap::new(w.max(1), h.max(1)).expect("pixmap allocation")
}

#[cfg(test)]
pub fn filled(w: u32, h: u32, c: Rgba) -> Pixmap {
    let mut p = new_pixmap(w, h);
    p.fill(c.to_skia());
    p
}

/// Integer rectangle helper (x, y, w, h) clamped to a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn from_points(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn inflate(&self, d: i32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2 * d, self.h + 2 * d)
    }
    pub fn clamp_to(&self, w: u32, h: u32) -> Rect {
        self.intersect(&Rect::new(0, 0, w as i32, h as i32))
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

pub fn full_rect(p: &Pixmap) -> Rect {
    Rect::new(0, 0, p.width() as i32, p.height() as i32)
}

/// A pixel as stored in pixmaps: premultiplied RGBA.
pub type Px = PremultipliedColorU8;

/// Pictures up to this many pixels aren't worth spreading over several threads.
const SMALL: usize = 64 * 1024;

/// Call `f` with bands of whole rows of a picture `w` pixels wide, and the first row of each
/// band: on several threads for a big picture, all at once for a small one.
pub fn bands<T: Send>(data: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    if data.len() <= SMALL || w == 0 {
        return f(0, data);
    }
    let rows = (SMALL / 2 / w).max(1);
    data.par_chunks_mut(rows * w).enumerate().for_each(|(i, band)| f(i * rows, band));
}

/// Change every pixel on its own.
fn each_pixel(p: &mut Pixmap, f: impl Fn(Px) -> Px + Sync) {
    let w = p.width() as usize;
    bands(p.pixels_mut(), w, |_, band| band.iter_mut().for_each(|px| *px = f(*px)));
}

/// The columns and rows of `r`, if it has any.
fn rows_of(r: Rect) -> Option<(std::ops::Range<usize>, std::ops::Range<i32>)> {
    (!r.is_empty()).then(|| (r.x as usize..r.right() as usize, r.y..r.bottom()))
}

/// Make a rectangle of `p` fully transparent.
pub fn clear_rect(p: &mut Pixmap, r: Rect) {
    let w = p.width() as usize;
    let Some((cols, rows)) = rows_of(r.clamp_to(p.width(), p.height())) else { return };
    let px = p.pixels_mut();
    for y in rows {
        px[y as usize * w..][cols.clone()].fill(Px::TRANSPARENT);
    }
}

/// Copy a region out of a pixmap. Pixels outside the source are transparent.
pub fn copy_rect(src: &Pixmap, r: Rect) -> Pixmap {
    let mut out = new_pixmap(r.w.max(1) as u32, r.h.max(1) as u32);
    put_rect(&mut out, src, -r.x, -r.y);
    out
}

/// Overwrite a region of `dst` with `src` (no blending) at (x, y).
pub fn put_rect(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    let (dw, sw) = (dst.width() as usize, src.width() as usize);
    let r = Rect::new(x, y, sw as i32, src.height() as i32).clamp_to(dst.width(), dst.height());
    let Some((cols, rows)) = rows_of(r) else { return };
    let (s, d) = (src.pixels(), dst.pixels_mut());
    let sx = (r.x - x) as usize;
    for yy in rows {
        let from = (yy - y) as usize * sw + sx;
        d[yy as usize * dw..][cols.clone()].copy_from_slice(&s[from..from + r.w as usize]);
    }
}

/// Exchange `b` (all of it) with the same-sized area of `a` at (x, y), which must lie inside `a`.
pub fn swap_rect(a: &mut Pixmap, b: &mut Pixmap, x: i32, y: i32) {
    let (aw, bw) = (a.width() as usize, b.width() as usize);
    let (pa, pb) = (a.pixels_mut(), b.pixels_mut());
    for (i, row) in pb.chunks_exact_mut(bw).enumerate() {
        let at = (y as usize + i) * aw + x as usize;
        pa[at..at + bw].swap_with_slice(row);
    }
}

/// `x / 255` rounded to nearest, for `x` up to 255 * 255.
#[inline(always)]
fn div255(x: u16) -> u16 {
    let t = x + 128;
    (t + (t >> 8)) >> 8
}

/// Draw `src` over `dst` (or, with `erase`, cut it out of `dst`), pixel by pixel. The results are
/// the ones tiny-skia's general pipeline gives, which takes ten times as long.
fn blend_row(dst: &mut [Px], src: &[Px], opacity: f32, erase: bool) {
    const ALPHA: u32 = u32::from_ne_bytes([0, 0, 0, 255]);
    let dst: &mut [[u8; 4]] = bytemuck::cast_slice_mut(dst);
    let src: &[[u8; 4]] = bytemuck::cast_slice(src);
    for (d, s) in dst.chunks_mut(16).zip(src.chunks(16)) {
        // Most of a layer or a stroke is empty or solid: look at 16 pixels at a time.
        let (any, all) = s.iter().fold((0, !0), |(o, a), c| {
            let v = u32::from_ne_bytes(*c);
            (o | v, a & v)
        });
        if any == 0 {
            continue;
        }
        if opacity >= 1.0 {
            if all & ALPHA == ALPHA {
                if erase { d.fill([0; 4]) } else { d.copy_from_slice(s) }
                continue;
            }
            for (d, s) in d.iter_mut().zip(s) {
                let ia = 255 - s[3] as u16;
                for (d, s) in d.iter_mut().zip(s) {
                    *d = div255(*d as u16 * ia) as u8 + if erase { 0 } else { *s };
                }
            }
        } else {
            const K: f32 = 1.0 / 255.0;
            // Adding this leaves the number, rounded to nearest, in the low bits.
            const ROUND: f32 = 12582912.0;
            for (d, s) in d.iter_mut().zip(s) {
                let ia = 1.0 - s[3] as f32 * K * opacity;
                for (d, s) in d.iter_mut().zip(s) {
                    let v = *d as f32 * K * ia + if erase { 0.0 } else { *s as f32 * K * opacity };
                    *d = (v * 255.0 + ROUND).to_bits() as u8;
                }
            }
        }
    }
}

/// A picture to blend onto another, with its top left corner at (x, y).
pub struct Ink<'a> {
    pub src: &'a Pixmap,
    pub x: i32,
    pub y: i32,
    pub opacity: f32,
    /// Cut it out instead of drawing it.
    pub erase: bool,
}

impl Ink<'_> {
    /// Blend the part inside `clip` onto `dst`, which holds the pixels of `area`, row by row.
    pub fn blend_into(&self, dst: &mut [Px], area: Rect, clip: Rect) {
        let (dw, sw) = (area.w as usize, self.src.width() as usize);
        let r = Rect::new(self.x, self.y, sw as i32, self.src.height() as i32).intersect(&area).intersect(&clip);
        if r.is_empty() {
            return;
        }
        let (s, n) = (self.src.pixels(), r.w as usize);
        for y in r.y..r.bottom() {
            let to = (y - area.y) as usize * dw + (r.x - area.x) as usize;
            let from = (y - self.y) as usize * sw + (r.x - self.x) as usize;
            blend_row(&mut dst[to..to + n], &s[from..from + n], self.opacity, self.erase);
        }
    }

    /// Blend the part inside `clip` onto `dst`.
    pub fn blend(&self, dst: &mut Pixmap, clip: Rect) {
        let w = dst.width();
        let r = clip.clamp_to(w, dst.height());
        if r.is_empty() {
            return;
        }
        let rows = r.y as usize * w as usize..r.bottom() as usize * w as usize;
        bands(&mut dst.pixels_mut()[rows], w as usize, |y, band| {
            let area = Rect::new(0, r.y + y as i32, w as i32, (band.len() / w as usize) as i32);
            self.blend_into(band, area, r);
        });
    }
}

pub fn draw_over(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    let all = full_rect(dst);
    Ink { src, x, y, opacity: 1.0, erase: false }.blend(dst, all);
}

/// Bounding box of the pixels of `a` that differ from `b`'s, where `a` lies over `b` with its top
/// left corner at (x, y), all inside `b`. In `a`'s coordinates; `None` when they are the same.
pub fn changed_bounds(a: &Pixmap, b: &Pixmap, x: i32, y: i32) -> Option<Rect> {
    let (aw, bw) = (a.width() as usize, b.width() as usize);
    let (pa, pb): (&[u32], &[u32]) = (bytemuck::cast_slice(a.pixels()), bytemuck::cast_slice(b.pixels()));
    let row = |i: usize| {
        let at = (y as usize + i) * bw + x as usize;
        (&pa[i * aw..(i + 1) * aw], &pb[at..at + aw])
    };
    let differs = |i: &usize| {
        let (ra, rb) = row(*i);
        ra != rb
    };
    let h = a.height() as usize;
    let top = (0..h).find(differs)?;
    let bottom = (top..h).rev().find(differs)?;
    let (mut left, mut right) = (aw, 0);
    for i in top..=bottom {
        let (ra, rb) = row(i);
        // Only the columns outside the box so far can still widen it.
        if ra[..left] != rb[..left] {
            left = ra.iter().zip(rb).position(|(p, q)| p != q).unwrap_or(left);
        }
        if ra[right..] != rb[right..] {
            right = ra.iter().zip(rb).rposition(|(p, q)| p != q).map_or(right, |j| j + 1);
        }
    }
    Some(Rect::new(left as i32, top as i32, (right - left) as i32, (bottom - top + 1) as i32))
}

pub fn get_pixel(p: &Pixmap, x: i32, y: i32) -> Option<Rgba> {
    if x < 0 || y < 0 || x >= p.width() as i32 || y >= p.height() as i32 {
        return None;
    }
    p.pixel(x as u32, y as u32).map(Rgba::from_premul)
}

/// The contiguous region around (sx, sy) whose pixels match the seed pixel, as a bitmask over
/// the whole pixmap (row-major, one bit per pixel) and its bounding box. Nothing is written, so
/// the caller can save just that rectangle for undo before filling. `tolerance` is the largest
/// per-channel difference that still matches (0 = exact).
pub fn flood_region(p: &Pixmap, sx: i32, sy: i32, tolerance: u8) -> Option<(Rect, Vec<u64>)> {
    let (w, h) = (p.width() as i32, p.height() as i32);
    if sx < 0 || sy < 0 || sx >= w || sy >= h {
        return None;
    }
    let px: &[u32] = bytemuck::cast_slice(p.pixels());
    let target = px[(sy * w + sx) as usize];
    let (at, w, h) = ((sx as usize, sy as usize), w as usize, h as usize);
    if tolerance == 0 {
        return Some(flood(px, w, h, at, |c| c == target));
    }
    let t = target.to_ne_bytes();
    Some(flood(px, w, h, at, move |c| {
        c.to_ne_bytes().iter().zip(t).fold(true, |ok, (a, b)| ok & (a.abs_diff(b) <= tolerance))
    }))
}

/// How many pixels at the start of `row` match (or, with `want` false, don't).
#[inline(always)]
fn run(row: &[u32], want: bool, matches: impl Fn(u32) -> bool) -> usize {
    let mut n = 0;
    for c in row.as_chunks::<16>().0 {
        // Without a way out halfway, the compiler compares all 16 at once.
        if !c.iter().fold(true, |ok, &v| ok & (matches(v) == want)) {
            break;
        }
        n += 16;
    }
    n + row[n..].iter().take_while(|&&v| matches(v) == want).count()
}

/// `flood_region` for one way of matching. Works on whole runs of matching pixels: a run is
/// either all in the region or not at all, so one bit of the mask tells whether it's done.
fn flood(px: &[u32], w: usize, h: usize, (sx, sy): (usize, usize), matches: impl Fn(u32) -> bool + Copy) -> (Rect, Vec<u64>) {
    let mut mask = vec![0u64; (w * h).div_ceil(64)];
    let done = |m: &[u64], i: usize| m[i >> 6] & (1 << (i & 63)) != 0;
    // The whole run around `x`, which matches.
    let widen = |row: &[u32], x: usize| {
        let l = x - row[..x].iter().rev().take_while(|&&v| matches(v)).count();
        (l, x + run(&row[x..], true, matches))
    };
    // Runs to look above and below of: (row, first column, end column).
    let mut todo = Vec::new();
    let (mut minx, mut maxx, mut miny, mut maxy) = (sx, sx, sy, sy);
    let mut take = |mask: &mut [u64], todo: &mut Vec<(usize, usize, usize)>, y: usize, l: usize, r: usize| {
        set_bits(mask, y * w + l, y * w + r);
        todo.push((y, l, r));
        (minx, maxx, miny, maxy) = (minx.min(l), maxx.max(r - 1), miny.min(y), maxy.max(y));
    };
    let (l, r) = widen(&px[sy * w..(sy + 1) * w], sx);
    take(&mut mask, &mut todo, sy, l, r);
    while let Some((y, l, r)) = todo.pop() {
        for ny in [y.wrapping_sub(1), y + 1] {
            if ny >= h {
                continue;
            }
            let row = &px[ny * w..(ny + 1) * w];
            let mut x = l;
            while x < r {
                x += run(&row[x..r], false, matches);
                if x >= r {
                    break;
                }
                if done(&mask, ny * w + x) {
                    // Already taken (often the run we came from): skip to its end.
                    x += set_run(&mask, ny * w + x, ny * w + r);
                } else {
                    let (a, b) = if x == l { widen(row, x) } else { (x, x + run(&row[x..], true, matches)) };
                    take(&mut mask, &mut todo, ny, a, b);
                    x = b;
                }
            }
        }
    }
    (Rect::new(minx as i32, miny as i32, (maxx - minx + 1) as i32, (maxy - miny + 1) as i32), mask)
}

/// Set bits `a..b` (`a < b`).
fn set_bits(m: &mut [u64], a: usize, b: usize) {
    let (first, last) = (a >> 6, (b - 1) >> 6);
    let (head, tail) = (!0 << (a & 63), !0 >> (63 - ((b - 1) & 63)));
    if first == last {
        m[first] |= head & tail;
    } else {
        m[first] |= head;
        m[first + 1..last].fill(!0);
        m[last] |= tail;
    }
}

/// How many bits from `a` on are set, looking no further than `end`.
fn set_run(m: &[u64], a: usize, end: usize) -> usize {
    let mut i = a;
    while i < end {
        let ones = (!(m[i >> 6] >> (i & 63))).trailing_zeros() as usize;
        let left = 64 - (i & 63);
        i += ones.min(left);
        if ones < left {
            break;
        }
    }
    i.min(end) - a
}

/// Paint `color` over the pixels set in a mask from `flood_region`, within `r`.
pub fn fill_mask(p: &mut Pixmap, mask: &[u64], r: Rect, color: Rgba) {
    let w = p.width() as usize;
    let fill = color.premul();
    let rows = r.y as usize * w..r.bottom() as usize * w;
    bands(&mut p.pixels_mut()[rows], w, |y, band| {
        for (i, row) in band.chunks_exact_mut(w).enumerate() {
            let start = (r.y as usize + y + i) * w;
            let (mut k, end) = (start + r.x as usize, start + r.right() as usize);
            while k < end {
                // To the next set bit, then as far as the bits stay set.
                let rest = mask[k >> 6] >> (k & 63);
                if rest == 0 {
                    k = (k | 63) + 1;
                    continue;
                }
                k += rest.trailing_zeros() as usize;
                if k >= end {
                    break;
                }
                let n = set_run(mask, k, end);
                row[k - start..k - start + n].fill(fill);
                k += n;
            }
        }
    });
}

/// Scan-line flood fill of the contiguous region matching the seed pixel.
/// `tolerance` is the max per-channel difference (0 = exact). Returns the bounding box changed.
#[cfg_attr(not(test), allow(dead_code))]
pub fn flood_fill(p: &mut Pixmap, sx: i32, sy: i32, color: Rgba, tolerance: u8) -> Option<Rect> {
    let w = p.width() as i32;
    if sx < 0 || sy < 0 || sx >= w || sy >= p.height() as i32 {
        return None;
    }
    if p.pixels()[(sy * w + sx) as usize] == color.premul() && tolerance == 0 {
        return None;
    }
    let (r, mask) = flood_region(p, sx, sy, tolerance)?;
    fill_mask(p, &mask, r, color);
    Some(r)
}

pub fn flip_h(p: &Pixmap) -> Pixmap {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut out = new_pixmap(w as u32, h as u32);
    let s = p.pixels();
    bands(out.pixels_mut(), w, |y, band| {
        for (to, from) in band.chunks_exact_mut(w).zip(s[y * w..].chunks_exact(w)) {
            to.copy_from_slice(from);
            to.reverse();
        }
    });
    out
}

pub fn flip_v(p: &Pixmap) -> Pixmap {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut out = new_pixmap(w as u32, h as u32);
    let s = p.pixels();
    let d = out.pixels_mut();
    for y in 0..h {
        d[y * w..(y + 1) * w].copy_from_slice(&s[(h - 1 - y) * w..(h - y) * w]);
    }
    out
}

/// Rotate by quarter turns clockwise (1, 2 or 3).
pub fn rotate_quarter(p: &Pixmap, quarters: u32) -> Pixmap {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let q = quarters % 4;
    if q == 0 {
        return p.clone();
    }
    let (nw, nh) = if q == 2 { (w, h) } else { (h, w) };
    let mut out = new_pixmap(nw as u32, nh as u32);
    let s = p.pixels();
    bands(out.pixels_mut(), nw, |first, band| {
        if q == 2 {
            for (i, row) in band.chunks_exact_mut(nw).enumerate() {
                let y = h - 1 - (first + i);
                row.copy_from_slice(&s[y * w..(y + 1) * w]);
                row.reverse();
            }
            return;
        }
        // A row of the result is a column of the source. Square blocks keep both in the cache.
        const B: usize = 32;
        let rows = band.len() / nw;
        for by in (0..rows).step_by(B) {
            for bx in (0..nw).step_by(B) {
                for i in by..(by + B).min(rows) {
                    let x = if q == 1 { first + i } else { w - 1 - (first + i) };
                    for nx in bx..(bx + B).min(nw) {
                        let y = if q == 1 { h - 1 - nx } else { nx };
                        band[i * nw + nx] = s[y * w + x];
                    }
                }
            }
        }
    });
    out
}

/// Rotate by an arbitrary angle (degrees, clockwise), expanding the canvas; new area transparent.
/// `smooth` interpolates (bicubic); otherwise every pixel keeps an exact source colour.
pub fn rotate_any(p: &Pixmap, degrees: f32, smooth: bool) -> Pixmap {
    let d = degrees.rem_euclid(360.0);
    for (a, q) in [(0.0, 0), (90.0, 1), (180.0, 2), (270.0, 3)] {
        if (d - a).abs() < 1e-4 {
            return rotate_quarter(p, q);
        }
    }
    let (w, h) = (p.width() as f32, p.height() as f32);
    let r = d.to_radians();
    let (s, c) = (r.sin().abs(), r.cos().abs());
    let nw = (w * c + h * s).ceil();
    let nh = (w * s + h * c).ceil();
    let mut out = new_pixmap(nw as u32, nh as u32);
    let t = Transform::from_translate(nw / 2.0, nh / 2.0)
        .pre_rotate(d)
        .pre_translate(-w / 2.0, -h / 2.0);
    draw_transformed(&mut out, p, t, if smooth { FilterQuality::Bicubic } else { FilterQuality::Nearest });
    out
}

/// Draw `src` through `t`, in bands of rows on several threads when the picture is big.
pub fn draw_transformed(dst: &mut Pixmap, src: &Pixmap, t: Transform, quality: FilterQuality) {
    let w = dst.width();
    bands(dst.pixels_mut(), w as usize, |y, band| {
        let h = (band.len() / w as usize) as u32;
        if let Some(mut part) = PixmapMut::from_bytes(bytemuck::cast_slice_mut(band), w, h) {
            part.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality, ..Default::default() }, t.post_translate(0.0, -(y as f32)), None);
        }
    });
}

/// Resize with the chosen resampling: smooth (area-average / bicubic) or nearest-neighbour.
pub fn resize_with(p: &Pixmap, nw: u32, nh: u32, smooth: bool) -> Pixmap {
    if smooth { resize(p, nw, nh) } else { resize_nearest(p, nw, nh) }
}

pub fn resize(p: &Pixmap, nw: u32, nh: u32) -> Pixmap {
    let nw = nw.max(1);
    let nh = nh.max(1);
    if nw == p.width() && nh == p.height() {
        return p.clone();
    }
    // Area-average when shrinking a lot gives far better results than bicubic sampling.
    // Filtering runs on the premultiplied pixels so transparent areas don't bleed their
    // (meaningless) colour into the edges.
    if nw * 2 <= p.width() || nh * 2 <= p.height() {
        let img = image::RgbaImage::from_raw(p.width(), p.height(), p.data().to_vec()).expect("size");
        let r = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
        let mut out = new_pixmap(nw, nh);
        for (d, s) in out.pixels_mut().iter_mut().zip(r.pixels()) {
            let a = s[3];
            *d = PremultipliedColorU8::from_rgba(s[0].min(a), s[1].min(a), s[2].min(a), a).unwrap();
        }
        return out;
    }
    let mut out = new_pixmap(nw, nh);
    let sx = nw as f32 / p.width() as f32;
    let sy = nh as f32 / p.height() as f32;
    draw_transformed(&mut out, p, Transform::from_scale(sx, sy), FilterQuality::Bicubic);
    out
}

/// A small preview of `p`, each pixel the average of a 3 x 3 grid of samples. Much cheaper than
/// `resize` for big pictures (it never touches most of the pixels).
pub fn thumbnail(p: &Pixmap, tw: u32, th: u32) -> Pixmap {
    let (tw, th) = (tw.max(1), th.max(1));
    let (w, h) = (p.width() as usize, p.height() as usize);
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    let src = p.pixels();
    let mut out = new_pixmap(tw, th);
    for (i, px) in out.pixels_mut().iter_mut().enumerate() {
        let (ox, oy) = ((i as u32 % tw) as f32, (i as u32 / tw) as f32);
        let mut acc = [0u32; 4];
        for j in 0..3 {
            for k in 0..3 {
                let x = (((ox + (k as f32 + 0.5) / 3.0) * sx) as usize).min(w - 1);
                let y = (((oy + (j as f32 + 0.5) / 3.0) * sy) as usize).min(h - 1);
                let c = src[y * w + x];
                acc[0] += c.red() as u32;
                acc[1] += c.green() as u32;
                acc[2] += c.blue() as u32;
                acc[3] += c.alpha() as u32;
            }
        }
        let a = (acc[3] / 9) as u8;
        *px = PremultipliedColorU8::from_rgba(((acc[0] / 9) as u8).min(a), ((acc[1] / 9) as u8).min(a), ((acc[2] / 9) as u8).min(a), a).unwrap();
    }
    out
}

/// Nearest-neighbour resize (used for scaling selections while dragging, like Paint does).
pub fn resize_nearest(p: &Pixmap, nw: u32, nh: u32) -> Pixmap {
    let nw = nw.max(1);
    let nh = nh.max(1);
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut out = new_pixmap(nw, nh);
    let (nw, nh) = (nw as usize, nh as usize);
    let s = p.pixels();
    let columns: Vec<usize> = (0..nw).map(|x| x * w / nw).collect();
    bands(out.pixels_mut(), nw, |first, band| {
        let mut last = None;
        for i in 0..band.len() / nw {
            let sy = (first + i) * h / nh;
            if last == Some(sy) {
                // Enlarging: the same row again.
                band.copy_within((i - 1) * nw..i * nw, i * nw);
            } else {
                let row = &s[sy * w..(sy + 1) * w];
                for (d, &x) in band[i * nw..(i + 1) * nw].iter_mut().zip(&columns) {
                    *d = row[x];
                }
            }
            last = Some(sy);
        }
    });
    out
}

/// Size of the image `skew` produces for a `w` × `h` input.
pub fn skewed_size(w: u32, h: u32, h_deg: f32, v_deg: f32) -> (f32, f32) {
    let (w, h) = (w as f32, h as f32);
    let kx = h_deg.to_radians().tan();
    let ky = v_deg.to_radians().tan();
    ((w + (h * kx).abs()).ceil().max(1.0), (h + (w * ky).abs()).ceil().max(1.0))
}

/// Skew in degrees; horizontal shifts rows, vertical shifts columns. Canvas grows to fit.
pub fn skew(p: &Pixmap, h_deg: f32, v_deg: f32, smooth: bool) -> Pixmap {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let kx = h_deg.to_radians().tan();
    let ky = v_deg.to_radians().tan();
    let (nw, nh) = skewed_size(p.width(), p.height(), h_deg, v_deg);
    let ox = if kx < 0.0 { -h * kx } else { 0.0 };
    let oy = if ky < 0.0 { -w * ky } else { 0.0 };
    let mut out = new_pixmap(nw as u32, nh as u32);
    let t = Transform::from_row(1.0, ky, kx, 1.0, ox, oy);
    draw_transformed(&mut out, p, t, if smooth { FilterQuality::Bilinear } else { FilterQuality::Nearest });
    out
}

pub fn invert(p: &mut Pixmap) {
    each_pixel(p, |px| {
        let a = px.alpha();
        Px::from_rgba(a - px.red(), a - px.green(), a - px.blue(), a).unwrap()
    });
}

/// Convert to pure black & white (Paint's monochrome mode).
pub fn to_monochrome(p: &mut Pixmap) {
    let w = p.width() as usize;
    bands(p.pixels_mut(), w, |_, band| monochrome(band));
}

pub fn monochrome(pixels: &mut [Px]) {
    for px in pixels {
        let c = px.demultiply();
        if c.alpha() == 0 {
            continue;
        }
        let l = 0.299 * c.red() as f32 + 0.587 * c.green() as f32 + 0.114 * c.blue() as f32;
        let v = if l >= 128.0 { 255 } else { 0 };
        // Keep the alpha: a soft edge on a transparent background must not turn into a solid fringe.
        *px = Rgba { r: v, g: v, b: v, a: c.alpha() }.premul();
    }
}

pub fn to_image(p: &Pixmap) -> image::RgbaImage {
    image::RgbaImage::from_raw(p.width(), p.height(), demultiplied(p)).expect("size")
}

/// The pixels as plain (not premultiplied) RGBA bytes.
pub fn demultiplied(p: &Pixmap) -> Vec<u8> {
    let mut data = p.data().to_vec();
    bands(&mut data, p.width() as usize * 4, |_, band| {
        for px in band.as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] != 255) {
            let c = Rgba::from_premul(Px::from_rgba(px[0], px[1], px[2], px[3]).unwrap_or(Px::TRANSPARENT));
            px.copy_from_slice(&[c.r, c.g, c.b, c.a]);
        }
    });
    data
}

pub fn from_image(img: image::RgbaImage) -> Pixmap {
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    bands(&mut data, w as usize * 4, |_, band| {
        for px in band.as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] != 255) {
            let c = Rgba { r: px[0], g: px[1], b: px[2], a: px[3] }.premul();
            px.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
    });
    IntSize::from_wh(w, h).and_then(|size| Pixmap::from_vec(data, size)).unwrap_or_else(|| new_pixmap(w, h))
}

pub fn has_transparency(p: &Pixmap) -> bool {
    p.pixels().iter().any(|c| c.alpha() != 255)
}

/// Make every pixel of exactly the colour `key` transparent (transparent selection keys out
/// colour 2, which is always opaque; a translucent key leaves the picture alone).
pub fn key_out(p: &mut Pixmap, key: Rgba) {
    let k = key.premul();
    if k.alpha() == 255 {
        each_pixel(p, |px| if px == k { Px::TRANSPARENT } else { px });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) % n as u64) as u32
        }
    }

    /// Every combination of source alpha and a spread of colours over every kind of destination.
    #[test]
    fn blending_matches_tiny_skia() {
        let mut rnd = Random(1);
        let (w, h) = (512u32, 512u32);
        let mut random = |x: u32, y: u32, alphas: u32| {
            // Stretches of empty and of solid pixels too, which take the short cuts.
            let a = match (x / 40 + y / 7) % 5 {
                0 => 0,
                1 => 255,
                _ => (x + y * 3) % alphas,
            };
            let mut c = || rnd.below(a + 1) as u8;
            Px::from_rgba(c(), c(), c(), a as u8).unwrap()
        };
        let mut picture = |alphas| {
            let mut p = new_pixmap(w, h);
            for (i, px) in p.pixels_mut().iter_mut().enumerate() {
                *px = random(i as u32 % w, i as u32 / w, alphas);
            }
            p
        };
        let (src, dst) = (picture(256), picture(251));
        for (opacity, erase) in [(1.0, false), (1.0, true), (0.6, false), (0.05, false), (0.93, false)] {
            for (x, y) in [(0, 0), (-37, 21), (101, -300), (600, 0)] {
                let mut ours = dst.clone();
                Ink { src: &src, x, y, opacity, erase }.blend(&mut ours, full_rect(&dst));
                let mut theirs = dst.clone();
                let blend_mode = if erase { tiny_skia::BlendMode::DestinationOut } else { tiny_skia::BlendMode::SourceOver };
                theirs.draw_pixmap(x, y, src.as_ref(), &PixmapPaint { opacity, blend_mode, ..Default::default() }, Transform::identity(), None);
                assert!(ours == theirs, "opacity {opacity}, erase {erase}, at {x}, {y}");
            }
        }
        // A clip leaves everything outside it alone.
        let clip = Rect::new(30, 40, 200, 300);
        let mut clipped = dst.clone();
        Ink { src: &src, x: 5, y: 6, opacity: 1.0, erase: false }.blend(&mut clipped, clip);
        let mut expected = dst.clone();
        let mut all = dst.clone();
        draw_over(&mut all, &src, 5, 6);
        put_rect(&mut expected, &copy_rect(&all, clip), clip.x, clip.y);
        assert!(clipped == expected);
    }

    /// The fill against the simplest possible one, on pictures from nearly empty to noisy.
    #[test]
    fn flood_region_matches_a_plain_search() {
        let mut rnd = Random(7);
        for round in 0..300 {
            let (w, h) = (1 + rnd.below(150) as i32, 1 + rnd.below(40) as i32);
            let walls = rnd.below(60);
            let mut p = new_pixmap(w as u32, h as u32);
            for px in p.pixels_mut() {
                let v = if rnd.below(100) < walls { 200 } else { rnd.below(3) as u8 };
                *px = Rgba::rgb(v, 0, 0).premul();
            }
            let tolerance = if round % 2 == 0 { 0 } else { 2 };
            let (sx, sy) = (rnd.below(w as u32) as i32, rnd.below(h as u32) as i32);
            let at = |x: i32, y: i32| p.pixels()[(y * w + x) as usize].red();
            let mut seen = vec![false; (w * h) as usize];
            let mut todo = vec![(sx, sy)];
            let (mut x0, mut y0, mut x1, mut y1) = (sx, sy, sx, sy);
            while let Some((x, y)) = todo.pop() {
                if x < 0 || y < 0 || x >= w || y >= h || seen[(y * w + x) as usize] || at(x, y).abs_diff(at(sx, sy)) > tolerance {
                    continue;
                }
                seen[(y * w + x) as usize] = true;
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                todo.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
            }
            let (r, mask) = flood_region(&p, sx, sy, tolerance).unwrap();
            assert_eq!(r, Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1), "round {round}");
            let ours: Vec<bool> = (0..seen.len()).map(|k| mask[k >> 6] & (1 << (k & 63)) != 0).collect();
            assert!(ours == seen, "round {round}");
            let mut filled = p.clone();
            fill_mask(&mut filled, &mask, r, Rgba::WHITE);
            for ((after, before), seen) in filled.pixels().iter().zip(p.pixels()).zip(seen) {
                assert_eq!(*after, if seen { Rgba::WHITE.premul() } else { *before });
            }
        }
    }

    /// Big pictures go through in bands on several threads; small ones don't. Same answer.
    #[test]
    fn big_pictures_come_out_like_small_ones() {
        let mut rnd = Random(3);
        let (w, h) = (901, 407);
        let mut p = new_pixmap(w, h);
        for px in p.pixels_mut() {
            *px = Rgba::rgb(rnd.below(256) as u8, rnd.below(256) as u8, rnd.below(256) as u8).premul();
        }
        let at = |p: &Pixmap, x: u32, y: u32| p.pixel(x, y).unwrap();
        let (fh, fv) = (flip_h(&p), flip_v(&p));
        let q = [p.clone(), rotate_quarter(&p, 1), rotate_quarter(&p, 2), rotate_quarter(&p, 3)];
        let (small, large) = (resize_nearest(&p, 300, 211), resize_nearest(&p, 1900, 1111));
        for y in 0..h {
            for x in 0..w {
                let c = at(&p, x, y);
                assert_eq!(at(&fh, w - 1 - x, y), c);
                assert_eq!(at(&fv, x, h - 1 - y), c);
                assert_eq!(at(&q[1], h - 1 - y, x), c);
                assert_eq!(at(&q[2], w - 1 - x, h - 1 - y), c);
                assert_eq!(at(&q[3], y, w - 1 - x), c);
            }
        }
        for out in [small, large] {
            for (x, y) in [(0, 0), (1, 5), (out.width() - 1, out.height() - 1), (170, 210), (299, 100)] {
                assert_eq!(at(&out, x, y), at(&p, x * w / out.width(), y * h / out.height()));
            }
        }
    }

    #[test]
    fn changed_bounds_is_tight() {
        let big = filled(50, 40, Rgba::WHITE);
        let a = copy_rect(&big, Rect::new(10, 5, 30, 20));
        assert_eq!(changed_bounds(&a, &big, 10, 5), None);
        let mut b = big.clone();
        for (x, y) in [(17, 9), (33, 12), (20, 21)] {
            b.pixels_mut()[y * 50 + x] = Rgba::BLACK.premul();
        }
        assert_eq!(changed_bounds(&a, &b, 10, 5), Some(Rect::new(7, 4, 17, 13)));
        // Swapping the area in and out again is lossless.
        let (mut c, mut patch) = (b.clone(), a.clone());
        swap_rect(&mut c, &mut patch, 10, 5);
        assert!(c == big);
        swap_rect(&mut c, &mut patch, 10, 5);
        assert!(c == b && patch == a);
    }

    #[test]
    fn flood_fill_region() {
        let mut p = filled(10, 10, Rgba::WHITE);
        // vertical black wall at x=5
        for y in 0..10 {
            p.pixels_mut()[y * 10 + 5] = Rgba::BLACK.premul();
        }
        let r = flood_fill(&mut p, 1, 1, Rgba::rgb(255, 0, 0), 0).unwrap();
        assert_eq!(r, Rect::new(0, 0, 5, 10));
        assert_eq!(get_pixel(&p, 4, 9), Some(Rgba::rgb(255, 0, 0)));
        assert_eq!(get_pixel(&p, 6, 0), Some(Rgba::WHITE));
    }

    #[test]
    fn rotate_and_flip() {
        let mut p = filled(3, 2, Rgba::WHITE);
        p.pixels_mut()[0] = Rgba::BLACK.premul(); // top-left
        let r = rotate_quarter(&p, 1);
        assert_eq!((r.width(), r.height()), (2, 3));
        assert_eq!(get_pixel(&r, 1, 0), Some(Rgba::BLACK)); // top-right after cw
        let f = flip_h(&p);
        assert_eq!(get_pixel(&f, 2, 0), Some(Rgba::BLACK));
        let v = flip_v(&p);
        assert_eq!(get_pixel(&v, 0, 1), Some(Rgba::BLACK));
        assert_eq!(rotate_quarter(&rotate_quarter(&p, 3), 1).data(), p.data());
    }

    #[test]
    fn copy_put_roundtrip() {
        let mut p = filled(8, 8, Rgba::WHITE);
        p.pixels_mut()[3 * 8 + 3] = Rgba::BLACK.premul();
        let c = copy_rect(&p, Rect::new(2, 2, 3, 3));
        assert_eq!(get_pixel(&c, 1, 1), Some(Rgba::BLACK));
        let mut q = filled(8, 8, Rgba::WHITE);
        put_rect(&mut q, &c, 2, 2);
        assert_eq!(q.data(), p.data());
    }

    /// A small "pixel art" picture with a few distinct colours and transparency.
    fn sprite() -> Pixmap {
        let mut p = new_pixmap(5, 4);
        let cols = [Rgba::rgb(255, 0, 0), Rgba::rgb(0, 128, 255), Rgba::rgb(20, 200, 40)];
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            if i % 4 != 3 {
                *px = cols[i % 3].premul();
            }
        }
        p
    }

    fn colours(p: &Pixmap) -> std::collections::HashSet<[u8; 4]> {
        p.pixels().iter().map(|c| [c.red(), c.green(), c.blue(), c.alpha()]).collect()
    }

    #[test]
    fn crisp_transforms_only_reuse_existing_colours() {
        let src = sprite();
        let allowed = colours(&src);
        let up = resize_with(&src, 15, 12, false);
        assert!(colours(&up).is_subset(&allowed));
        // 3x nearest upscale: every source pixel becomes an exact 3x3 block.
        assert_eq!(get_pixel(&up, 4, 7), get_pixel(&src, 1, 2));
        assert!(colours(&rotate_any(&src, 30.0, false)).is_subset(&allowed));
        assert!(colours(&skew(&src, 20.0, 0.0, false)).is_subset(&allowed));
        // Smooth resizing blends neighbours into new colours.
        assert!(!colours(&resize_with(&src, 15, 12, true)).is_subset(&allowed));
    }

    #[test]
    fn flips_and_quarter_turns_are_lossless() {
        let src = sprite();
        assert_eq!(flip_h(&flip_h(&src)).data(), src.data());
        assert_eq!(flip_v(&flip_v(&src)).data(), src.data());
        assert_eq!(rotate_quarter(&rotate_quarter(&src, 1), 3).data(), src.data());
        assert_eq!(rotate_any(&src, 180.0, true).data(), rotate_quarter(&src, 2).data());
        // Through the clipboard representation (straight RGBA) and back.
        assert_eq!(from_image(to_image(&src)).data(), src.data());
    }

    #[test]
    fn invert_twice_is_identity() {
        let mut p = filled(4, 4, Rgba::rgb(10, 200, 30));
        let orig = p.clone();
        invert(&mut p);
        assert_eq!(get_pixel(&p, 0, 0), Some(Rgba::rgb(245, 55, 225)));
        invert(&mut p);
        assert_eq!(p.data(), orig.data());
    }
}
