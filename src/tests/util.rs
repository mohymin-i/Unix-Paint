//! Shared helpers for the test suite.

use crate::color::Rgba;
use crate::raster::{self, Rect};
use std::path::PathBuf;
use tiny_skia::Pixmap;

/// Pixels with any alpha at all.
pub fn ink(p: &Pixmap) -> usize {
    p.pixels().iter().filter(|c| c.alpha() > 0).count()
}

/// Sum of alpha over the pixmap, in pixels (a half-covered pixel counts 0.5).
pub fn coverage(p: &Pixmap) -> f32 {
    p.pixels().iter().map(|c| c.alpha() as f32 / 255.0).sum()
}

/// Bounding box of every pixel with alpha > 0.
pub fn ink_bbox(p: &Pixmap) -> Option<Rect> {
    let w = p.width() as i32;
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (i, c) in p.pixels().iter().enumerate() {
        if c.alpha() > 0 {
            let (x, y) = (i as i32 % w, i as i32 / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 <= x1).then(|| Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

pub fn px(p: &Pixmap, x: i32, y: i32) -> Rgba {
    raster::get_pixel(p, x, y).unwrap_or_else(|| panic!("({x}, {y}) is outside {}×{}", p.width(), p.height()))
}

/// Largest per-channel difference (RGB only).
pub fn rgb_diff(a: Rgba, b: Rgba) -> u8 {
    (a.r.abs_diff(b.r)).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b))
}

#[track_caller]
pub fn assert_rgb_close(got: Rgba, want: Rgba, tol: u8) {
    assert!(rgb_diff(got, want) <= tol, "got {got:?}, want {want:?} (±{tol})");
}

/// Total absolute alpha difference between two same-sized pixmaps, in pixels.
pub fn alpha_diff(a: &Pixmap, b: &Pixmap) -> f32 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.pixels().iter().zip(b.pixels()).map(|(p, q)| p.alpha().abs_diff(q.alpha()) as f32 / 255.0).sum()
}

/// A fresh, empty directory for one test (tests run in parallel).
pub fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("unix-paint-suite-{}", std::process::id())).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small, recognisable test picture: the 20 palette colours in a 5×4 grid of `cell`-sized
/// squares.
pub fn palette_image(cell: u32) -> Pixmap {
    let mut p = raster::new_pixmap(5 * cell, 4 * cell);
    let w = p.width() as usize;
    for (i, c) in crate::color::DEFAULT_PALETTE.iter().enumerate() {
        let (cx, cy) = ((i % 5) as u32 * cell, (i / 5) as u32 * cell);
        for y in cy..cy + cell {
            for x in cx..cx + cell {
                p.pixels_mut()[y as usize * w + x as usize] = c.premul();
            }
        }
    }
    p
}
