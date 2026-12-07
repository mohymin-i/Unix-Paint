//! Rectangular / free-form selections and the floating content they lift off the canvas.

use crate::color::Rgba;
use crate::doc::{Document, Overlay};
use crate::raster::{self, Rect};
use std::sync::atomic::{AtomicU64, Ordering};
use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, PixmapPaint, Transform};

/// Versions come from one counter shared by every selection, so a new selection never reuses a
/// number an earlier one had (the floating-selection texture is cached by version alone).
fn next_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct Selection {
    /// Region of the canvas the selection was taken from (pixel aligned).
    pub src: Rect,
    /// Current placement of the content; differs from `src` once moved or resized.
    pub dest: Rect,
    /// Per-pixel mask in `src`-local coordinates (free-form or inverted selections).
    pub mask: Option<Mask>,
    /// Outline polygons in `src`-local coordinates, for drawing marching ants.
    pub outline: Vec<Vec<(f32, f32)>>,
    /// Lifted pixels (src-sized). `None` while the selection is just a marquee.
    pub content: Option<Pixmap>,
    /// Cached content with the transparent-selection key applied.
    keyed: Option<(Rgba, Pixmap)>,
    /// Bumped whenever the displayed pixels change (for texture caching).
    pub version: u64,
    /// The floating pixels as first lifted or pasted, so repeated resizing always resamples from
    /// full quality instead of compounding losses.
    original: Option<Pixmap>,
    /// Undo label for committing this floating content: "Move selection" unless it was pasted
    /// or transformed (rotated, flipped, resized, ...), which then names the step instead.
    pub action: &'static str,
}

impl Selection {
    pub fn rect(r: Rect) -> Self {
        let outline = vec![vec![(0.0, 0.0), (r.w as f32, 0.0), (r.w as f32, r.h as f32), (0.0, r.h as f32)]];
        Selection { src: r, dest: r, mask: None, outline, content: None, keyed: None, version: next_version(), original: None, action: "Move selection" }
    }

    /// Free-form selection from a lasso polygon in document coordinates.
    pub fn free_form(points: &[(f32, f32)], bounds: Rect) -> Option<Self> {
        if points.len() < 3 {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let r = Rect::from_points(x0.floor() as i32, y0.floor() as i32, x1.ceil() as i32 + 1, y1.ceil() as i32 + 1)
            .intersect(&bounds);
        if r.w < 1 || r.h < 1 {
            return None;
        }
        let local: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x - r.x as f32, y - r.y as f32)).collect();
        let mut pb = PathBuilder::new();
        pb.move_to(local[0].0, local[0].1);
        for p in &local[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
        let path = pb.finish()?;
        let mut mask = Mask::new(r.w as u32, r.h as u32)?;
        mask.fill_path(&path, FillRule::Winding, false, Transform::identity());
        Some(Selection { src: r, dest: r, mask: Some(mask), outline: vec![local], content: None, keyed: None, version: next_version(), original: None, action: "Move selection" })
    }

    pub fn is_lifted(&self) -> bool {
        self.content.is_some()
    }

    pub fn is_transformed(&self) -> bool {
        self.dest != self.src
    }

    /// Selection that covers everything outside this one (Paint's "Invert selection").
    pub fn inverted(&self, doc_w: u32, doc_h: u32) -> Option<Selection> {
        let full = Rect::new(0, 0, doc_w as i32, doc_h as i32);
        let mut mask = Mask::new(doc_w, doc_h)?;
        mask.data_mut().fill(255);
        let d = mask.data_mut();
        for y in 0..self.dest.h {
            for x in 0..self.dest.w {
                let (gx, gy) = (self.dest.x + x, self.dest.y + y);
                if !full.contains(gx, gy) {
                    continue;
                }
                let inside = match &self.mask {
                    None => true,
                    Some(m) => {
                        let sx = x * self.src.w / self.dest.w.max(1);
                        let sy = y * self.src.h / self.dest.h.max(1);
                        m.data()[(sy * self.src.w + sx) as usize] > 127
                    }
                };
                if inside {
                    d[(gy * doc_w as i32 + gx) as usize] = 0;
                }
            }
        }
        let sx = self.dest.w as f32 / self.src.w.max(1) as f32;
        let sy = self.dest.h as f32 / self.src.h.max(1) as f32;
        let mut outline = vec![vec![(0.0, 0.0), (doc_w as f32, 0.0), (doc_w as f32, doc_h as f32), (0.0, doc_h as f32)]];
        for poly in &self.outline {
            outline.push(poly.iter().map(|&(x, y)| (self.dest.x as f32 + x * sx, self.dest.y as f32 + y * sy)).collect());
        }
        Some(Selection { src: full, dest: full, mask: Some(mask), outline, content: None, keyed: None, version: next_version(), original: None, action: "Move selection" })
    }

    /// Copy the selected pixels of `p` (masked), without modifying it.
    pub fn extract(&self, p: &Pixmap) -> Pixmap {
        let mut c = raster::copy_rect(p, self.src);
        if let Some(m) = &self.mask {
            apply_mask(&mut c, m);
        }
        c
    }

    /// Lift pixels off the active layer, leaving transparency behind.
    pub fn lift(&mut self, doc: &mut Document) {
        if self.content.is_some() {
            return;
        }
        let layer = doc.active_pixels_mut();
        let content = self.extract(layer);
        clear_region(layer, self.src, self.mask.as_ref());
        self.content = Some(content);
        self.version = next_version();
    }

    /// Floating content provided from outside (paste, import).
    pub fn floating(content: Pixmap, x: i32, y: i32) -> Self {
        let r = Rect::new(x, y, content.width() as i32, content.height() as i32);
        let mut s = Selection::rect(r);
        s.content = Some(content);
        s
    }

    fn transform(&self) -> Transform {
        let sx = self.dest.w as f32 / self.src.w.max(1) as f32;
        let sy = self.dest.h as f32 / self.src.h.max(1) as f32;
        Transform::from_row(sx, 0.0, 0.0, sy, self.dest.x as f32, self.dest.y as f32)
    }

    /// Refresh the transparent-selection cache; call before `overlay`/`commit`.
    pub fn prepare(&mut self, transparent: Option<Rgba>) {
        if let (Some(key), Some(content)) = (transparent, self.content.as_ref()) {
            if self.keyed.as_ref().map(|(k, _)| *k) != Some(key) {
                let mut p = content.clone();
                raster::key_out(&mut p, key);
                self.keyed = Some((key, p));
                self.version = next_version();
            }
        }
    }

    fn display_content(&self, transparent: Option<Rgba>) -> Option<&Pixmap> {
        let content = self.content.as_ref()?;
        match (transparent, &self.keyed) {
            (Some(key), Some((k, p))) if *k == key => Some(p),
            _ => Some(content),
        }
    }

    pub fn invalidate_key(&mut self) {
        self.keyed = None;
        self.version = next_version();
    }

    /// Pixels as currently displayed (transparent key applied when enabled and prepared).
    pub fn display_pixels(&self, transparent: Option<Rgba>) -> Option<&Pixmap> {
        self.display_content(transparent)
    }

    pub fn overlay(&self, transparent: Option<Rgba>) -> Option<Overlay<'_>> {
        let t = self.transform();
        let identity = !self.is_transformed();
        let p = self.display_content(transparent)?;
        Some(Overlay { pixmap: p, x: self.dest.x, y: self.dest.y, opacity: 1.0, erase: false, transform: if identity { None } else { Some(t) } })
    }

    /// Stamp floating content onto the active layer. Returns the affected rectangle.
    pub fn commit(&mut self, doc: &mut Document, transparent: Option<Rgba>) -> Option<Rect> {
        let t = self.transform();
        let identity = !self.is_transformed();
        let dest = self.dest;
        let src = self.src;
        self.prepare(transparent);
        let keyed = self.keyed.take().filter(|(k, _)| Some(*k) == transparent).map(|(_, p)| p);
        let content = self.content.take()?;
        let p = keyed.unwrap_or(content);
        let layer = doc.active_pixels_mut();
        if identity {
            raster::draw_over(layer, &p, dest.x, dest.y);
        } else {
            layer.draw_pixmap(
                0,
                0,
                p.as_ref(),
                &PixmapPaint { quality: tiny_skia::FilterQuality::Nearest, ..Default::default() },
                t,
                None,
            );
        }
        self.version = next_version();
        Some(dest.union(&src))
    }

    /// Outline polygons in document coordinates for the current placement.
    pub fn outline_doc(&self) -> Vec<Vec<(f32, f32)>> {
        if self.src == Rect::new(0, 0, 0, 0) {
            return vec![];
        }
        // Outlines are in `src`-local coordinates. An inverted selection's `src` is the whole
        // canvas at (0, 0), so its local coordinates are document coordinates and the same
        // mapping moves it along with `dest`.
        let sx = self.dest.w as f32 / self.src.w.max(1) as f32;
        let sy = self.dest.h as f32 / self.src.h.max(1) as f32;
        let (ox, oy) = (self.dest.x as f32, self.dest.y as f32);
        self.outline.iter().map(|poly| poly.iter().map(|&(x, y)| (ox + x * sx, oy + y * sy)).collect()).collect()
    }

    /// Apply an operation to the floating content (rotate/flip/invert/resize within a
    /// selection). Any pending stretch is baked in first, so the result is placed 1:1 around
    /// the centre of where the selection was.
    pub fn map_content(&mut self, f: impl Fn(&Pixmap) -> Pixmap) {
        let Some(c) = self.content.take() else { return };
        let c = if (self.dest.w, self.dest.h) != (self.src.w, self.src.h) {
            raster::resize_nearest(&c, self.dest.w.max(1) as u32, self.dest.h.max(1) as u32)
        } else {
            c
        };
        let n = f(&c);
        let (w, h) = (n.width() as i32, n.height() as i32);
        // Keep the top-left corner fixed when the size is unchanged (no half-pixel drift).
        let r = Rect::new(self.dest.x + (self.dest.w - w) / 2, self.dest.y + (self.dest.h - h) / 2, w, h);
        self.src = r;
        self.dest = r;
        self.mask = None;
        self.outline = vec![vec![(0.0, 0.0), (w as f32, 0.0), (w as f32, h as f32), (0.0, h as f32)]];
        self.content = Some(n);
        self.original = None;
        self.keyed = None;
        self.version = next_version();
    }

    /// After the handles have stretched the floating content, resample it smoothly to its new
    /// size (area averaging when shrinking, bicubic when enlarging) from the original pixels. The
    /// nearest-neighbour preview shown while dragging becomes the final, good-quality picture.
    pub fn resample_to_dest(&mut self) {
        let Some(content) = self.content.as_ref() else { return };
        let (w, h) = (self.dest.w.max(1), self.dest.h.max(1));
        if (content.width() as i32, content.height() as i32) == (w, h) {
            return;
        }
        // An inverted selection's outline is stored in document coordinates; leave it alone.
        if self.mask.is_some() && self.outline.len() > 1 {
            return;
        }
        let original = self.original.get_or_insert_with(|| content.clone());
        let resized = raster::resize(original, w as u32, h as u32);
        let (sx, sy) = (w as f32 / self.src.w.max(1) as f32, h as f32 / self.src.h.max(1) as f32);
        for poly in &mut self.outline {
            for p in poly.iter_mut() {
                *p = (p.0 * sx, p.1 * sy);
            }
        }
        // `src` keeps where the pixels came from, but takes the new size: content and placement
        // now match 1:1. The mask was applied when the pixels were lifted.
        self.src = Rect::new(self.src.x, self.src.y, w, h);
        self.mask = None;
        self.content = Some(resized);
        self.keyed = None;
        self.version = next_version();
    }
}

pub fn apply_mask(p: &mut Pixmap, m: &Mask) {
    for (px, &a) in p.pixels_mut().iter_mut().zip(m.data()) {
        if a == 0 {
            *px = tiny_skia::PremultipliedColorU8::TRANSPARENT;
        } else if a < 255 {
            let k = a as u16;
            let s = |c: u8| ((c as u16 * k) / 255) as u8;
            *px = tiny_skia::PremultipliedColorU8::from_rgba(s(px.red()), s(px.green()), s(px.blue()), s(px.alpha())).unwrap();
        }
    }
}

/// The `w` x `h` part of `m` starting at (`x`, `y`); areas outside `m` are unselected.
pub fn sub_mask(m: &Mask, x: i32, y: i32, w: i32, h: i32) -> Option<Mask> {
    let mut out = Mask::new(w.max(1) as u32, h.max(1) as u32)?;
    let r = Rect::new(x, y, w, h).clamp_to(m.width(), m.height());
    let (mw, ow) = (m.width() as usize, out.width() as usize);
    let (src, dst) = (m.data(), out.data_mut());
    for yy in r.y..r.bottom() {
        let from = yy as usize * mw + r.x as usize;
        let to = (yy - y) as usize * ow + (r.x - x) as usize;
        dst[to..to + r.w as usize].copy_from_slice(&src[from..from + r.w as usize]);
    }
    Some(out)
}

/// Make the (masked) region transparent.
pub fn clear_region(p: &mut Pixmap, r: Rect, mask: Option<&Mask>) {
    let Some(m) = mask else { return raster::clear_rect(p, r) };
    let w = p.width() as usize;
    let inside = r.clamp_to(p.width(), p.height());
    let (px, m, n) = (p.pixels_mut(), m.data(), inside.w as usize);
    for y in inside.y..inside.bottom() {
        let at = y as usize * w + inside.x as usize;
        let from = (y - r.y) as usize * r.w as usize + (inside.x - r.x) as usize;
        for (px, &a) in px[at..at + n].iter_mut().zip(&m[from..from + n]) {
            if a >= 128 {
                *px = tiny_skia::PremultipliedColorU8::TRANSPARENT;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_selection_gets_fresh_versions() {
        let a = Selection::floating(raster::new_pixmap(2, 2), 0, 0);
        let b = Selection::floating(raster::new_pixmap(2, 2), 0, 0);
        assert_ne!(a.version, b.version);
    }

    #[test]
    fn inverted_outline_moves_with_the_selection() {
        let mut s = Selection::rect(Rect::new(2, 2, 4, 4)).inverted(10, 10).unwrap();
        let before = s.outline_doc();
        s.dest.x += 3;
        let after = s.outline_doc();
        assert_eq!(after[1][0].0, before[1][0].0 + 3.0);
    }

    #[test]
    fn resizing_resamples_from_the_original() {
        use crate::color::Rgba;
        // A 2x2 checker: nearest-neighbour shrinking would keep one colour, area averaging blends.
        let mut p = raster::new_pixmap(40, 40);
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i % 40, i / 40);
            *px = if (x + y) % 2 == 0 { Rgba::BLACK.premul() } else { Rgba::WHITE.premul() };
        }
        let mut s = Selection::floating(p, 0, 0);
        s.dest = Rect::new(5, 5, 10, 10);
        s.resample_to_dest();
        let c = s.content.as_ref().unwrap();
        assert_eq!((c.width(), c.height()), (10, 10));
        assert_eq!((s.src.w, s.src.h), (10, 10));
        assert!(!s.is_transformed() || s.src.x != s.dest.x);
        let g = raster::get_pixel(c, 5, 5).unwrap();
        assert!(g.r > 60 && g.r < 200, "expected a blend, got {g:?}");
        // Growing back works from the original, not from the 10x10 copy.
        s.dest = Rect::new(5, 5, 40, 40);
        s.resample_to_dest();
        let c = s.content.as_ref().unwrap();
        let (a, b) = (raster::get_pixel(c, 10, 10).unwrap(), raster::get_pixel(c, 11, 10).unwrap());
        assert!(a.r < 60 && b.r > 200, "original detail lost: {a:?} {b:?}");
    }

    #[test]
    fn sub_mask_offsets_and_clips() {
        let mut m = Mask::new(4, 4).unwrap();
        m.data_mut()[5] = 200; // (1, 1)
        let s = super::sub_mask(&m, 1, 1, 3, 3).unwrap();
        assert_eq!(s.data()[0], 200);
        // Partly outside the source: the outside is unselected.
        let s = super::sub_mask(&m, -1, -1, 3, 3).unwrap();
        assert_eq!(s.data()[2 * 3 + 2], 200);
        assert_eq!(s.data()[0], 0);
    }

    use super::*;

    #[test]
    fn lift_move_commit() {
        let mut d = Document::new(10, 10);
        d.layers[0].pixels_mut().fill(Rgba::BLACK.to_skia());
        let mut s = Selection::rect(Rect::new(0, 0, 2, 2));
        s.lift(&mut d);
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 0, 0).unwrap().a, 0);
        s.dest = Rect::new(5, 5, 2, 2);
        s.commit(&mut d, None);
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 6, 6), Some(Rgba::BLACK));
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 1, 1).unwrap().a, 0);
    }

    #[test]
    fn map_content_takes_the_result_size() {
        let mut d = Document::new(40, 40);
        let mut s = Selection::rect(Rect::new(10, 10, 10, 6));
        s.lift(&mut d);
        // Resize to 20 × 12: the selection must become 20 × 12, centred on the old one.
        s.map_content(|p| raster::resize(p, 20, 12));
        assert_eq!(s.dest, Rect::new(5, 7, 20, 12));
        assert_eq!(s.src, s.dest);
        // A quarter turn swaps the sides.
        s.map_content(|p| raster::rotate_quarter(p, 1));
        assert_eq!((s.dest.w, s.dest.h), (12, 20));
        // A stretched selection is baked before the operation.
        s.dest = Rect::new(0, 0, 24, 20);
        s.map_content(raster::flip_h);
        assert_eq!(s.dest, Rect::new(0, 0, 24, 20));
        assert_eq!(s.content.as_ref().unwrap().width(), 24);
    }

    #[test]
    fn free_form_masks_outside() {
        let mut d = Document::new(20, 20);
        d.layers[0].pixels_mut().fill(Rgba::BLACK.to_skia());
        let s = Selection::free_form(&[(0.0, 0.0), (19.0, 0.0), (0.0, 19.0)], d.bounds()).unwrap();
        let c = s.extract(&d.layers[0].pixels);
        assert_eq!(raster::get_pixel(&c, 1, 1).unwrap().a, 255);
        assert_eq!(raster::get_pixel(&c, 18, 18).unwrap().a, 0);
    }

    #[test]
    fn invert_selection_excludes_original() {
        let s = Selection::rect(Rect::new(2, 2, 3, 3));
        let inv = s.inverted(10, 10).unwrap();
        let m = inv.mask.as_ref().unwrap();
        assert_eq!(m.data()[3 * 10 + 3], 0);
        assert_eq!(m.data()[0], 255);
    }
}
