//! Pixel operations: rect maths, copy/paste, flood fill, flips/rotations, resize, skew,
//! invert, monochrome, colour keying.

use super::util::*;
use crate::color::{DEFAULT_PALETTE, Rgba};
use crate::raster::{self, Rect, filled};
use tiny_skia::PremultipliedColorU8;

const RED: Rgba = Rgba::rgb(255, 0, 0);

fn set(p: &mut tiny_skia::Pixmap, x: i32, y: i32, c: Rgba) {
    let w = p.width() as i32;
    p.pixels_mut()[(y * w + x) as usize] = c.premul();
}

// ------------------------------------------------------------------ Rect

#[test]
fn rect_from_points_normalises_any_corner_order() {
    let want = Rect::new(2, 3, 8, 4);
    assert_eq!(Rect::from_points(2, 3, 10, 7), want);
    assert_eq!(Rect::from_points(10, 7, 2, 3), want);
    assert_eq!(Rect::from_points(10, 3, 2, 7), want);
    assert!(Rect::from_points(5, 5, 5, 9).is_empty());
}

#[test]
fn rect_set_operations() {
    let a = Rect::new(0, 0, 10, 10);
    let b = Rect::new(5, 5, 10, 10);
    assert_eq!(a.union(&b), Rect::new(0, 0, 15, 15));
    assert_eq!(a.intersect(&b), Rect::new(5, 5, 5, 5));
    assert!(a.intersect(&Rect::new(20, 20, 5, 5)).is_empty());
    // Touching edges don't overlap.
    assert!(a.intersect(&Rect::new(10, 0, 5, 5)).is_empty());
    // An empty rect is the identity for union, wherever it sits.
    let empty = Rect::new(100, 100, 0, 0);
    assert_eq!(a.union(&empty), a);
    assert_eq!(empty.union(&a), a);
    assert_eq!(a.inflate(2), Rect::new(-2, -2, 14, 14));
    assert_eq!(Rect::new(-5, -5, 20, 20).clamp_to(10, 8), Rect::new(0, 0, 10, 8));
}

#[test]
fn rect_contains_is_half_open() {
    let r = Rect::new(1, 1, 2, 2);
    assert!(r.contains(1, 1) && r.contains(2, 2));
    assert!(!r.contains(3, 1) && !r.contains(1, 3) && !r.contains(0, 1));
}

// ------------------------------------------------------------------ copy / put / get

#[test]
fn get_pixel_rejects_out_of_bounds() {
    let p = filled(4, 3, RED);
    assert_eq!(raster::get_pixel(&p, 3, 2), Some(RED));
    for (x, y) in [(-1, 0), (0, -1), (4, 0), (0, 3), (i32::MIN, i32::MAX)] {
        assert_eq!(raster::get_pixel(&p, x, y), None, "({x},{y})");
    }
}

#[test]
fn copy_rect_outside_source_is_transparent() {
    let p = filled(4, 4, RED);
    let c = raster::copy_rect(&p, Rect::new(-2, -2, 4, 4));
    assert_eq!((c.width(), c.height()), (4, 4));
    assert_eq!(px(&c, 0, 0).a, 0);
    assert_eq!(px(&c, 1, 3).a, 0);
    assert_eq!(px(&c, 2, 2), RED);
    assert_eq!(px(&c, 3, 3), RED);
    // Entirely outside: all transparent, no panic.
    assert_eq!(ink(&raster::copy_rect(&p, Rect::new(50, 50, 3, 3))), 0);
    // Empty rect still yields a valid 1×1 pixmap.
    let e = raster::copy_rect(&p, Rect::new(0, 0, 0, 0));
    assert_eq!((e.width(), e.height()), (1, 1));
}

#[test]
fn put_rect_clips_at_every_edge_without_blending() {
    let src = filled(3, 3, Rgba { r: 0, g: 0, b: 255, a: 128 });
    for (x, y) in [(-1, -1), (2, 2), (-1, 2), (2, -1), (-10, -10), (10, 10)] {
        let mut dst = filled(4, 4, RED);
        raster::put_rect(&mut dst, &src, x, y);
        for yy in 0..4 {
            for xx in 0..4 {
                let inside = xx >= x && yy >= y && xx < x + 3 && yy < y + 3;
                let want = if inside { Rgba::from_premul(src.pixels()[0]) } else { RED };
                assert_eq!(px(&dst, xx, yy), want, "put at ({x},{y}), pixel ({xx},{yy})");
            }
        }
    }
}

#[test]
fn draw_over_blends_with_opacity() {
    let mut dst = filled(2, 1, Rgba::WHITE);
    let src = filled(1, 1, Rgba::BLACK);
    raster::draw_over(&mut dst, &src, 0, 0, 0.5);
    let c = px(&dst, 0, 0);
    assert!((126..=129).contains(&c.r) && c.r == c.g && c.g == c.b, "{c:?}");
    assert_eq!(px(&dst, 1, 0), Rgba::WHITE);
}

// ------------------------------------------------------------------ flood fill

#[test]
fn flood_fill_seed_outside_or_same_colour_does_nothing() {
    let mut p = filled(5, 5, Rgba::WHITE);
    for (x, y) in [(-1, 0), (0, -1), (5, 0), (0, 5)] {
        assert_eq!(raster::flood_fill(&mut p, x, y, RED, 0), None);
    }
    assert_eq!(raster::flood_fill(&mut p, 2, 2, Rgba::WHITE, 0), None);
    assert_eq!(ink(&p), 25);
    assert!(p.pixels().iter().all(|c| *c == Rgba::WHITE.premul()));
}

#[test]
fn flood_fill_is_four_connected() {
    // A diagonal wall: 4-connected fill must not leak through the corner gaps.
    let mut p = filled(8, 8, Rgba::WHITE);
    for i in 0..8 {
        set(&mut p, i, 7 - i, Rgba::BLACK);
    }
    let r = raster::flood_fill(&mut p, 0, 0, RED, 0).unwrap();
    assert_eq!(r, Rect::new(0, 0, 7, 7));
    assert_eq!(px(&p, 6, 0), RED);
    assert_eq!(px(&p, 7, 7), Rgba::WHITE, "leaked across the diagonal");
    assert_eq!(px(&p, 1, 7), Rgba::WHITE);
}

#[test]
fn flood_fill_fills_a_serpentine_maze_completely() {
    // Walls every other column with alternating gaps top/bottom: one long winding corridor,
    // which exercises the scanline stack's handling of runs that reconnect.
    let (w, h) = (101, 64);
    let mut p = filled(w, h, Rgba::WHITE);
    for x in (1..w as i32).step_by(2) {
        let gap = if (x / 2) % 2 == 0 { h as i32 - 1 } else { 0 };
        for y in 0..h as i32 {
            if y != gap {
                set(&mut p, x, y, Rgba::BLACK);
            }
        }
    }
    let whites = p.pixels().iter().filter(|c| **c == Rgba::WHITE.premul()).count();
    let r = raster::flood_fill(&mut p, 0, 0, RED, 0).unwrap();
    assert_eq!(r, Rect::new(0, 0, w as i32, h as i32));
    let reds = p.pixels().iter().filter(|c| **c == RED.premul()).count();
    assert_eq!(reds, whites, "every reachable pixel is filled");
}

#[test]
fn flood_fill_on_transparent_layer_and_bbox() {
    let mut p = raster::new_pixmap(20, 20);
    // A closed black box from (5,5) to (14,14); fill its inside.
    for i in 5..15 {
        set(&mut p, i, 5, Rgba::BLACK);
        set(&mut p, i, 14, Rgba::BLACK);
        set(&mut p, 5, i, Rgba::BLACK);
        set(&mut p, 14, i, Rgba::BLACK);
    }
    let r = raster::flood_fill(&mut p, 10, 10, RED, 0).unwrap();
    assert_eq!(r, Rect::new(6, 6, 8, 8));
    assert_eq!(px(&p, 6, 6), RED);
    assert_eq!(px(&p, 0, 0).a, 0, "outside untouched");
    // Filling the outside reaches every transparent pixel around the box.
    let r = raster::flood_fill(&mut p, 0, 0, Rgba::rgb(0, 0, 255), 0).unwrap();
    assert_eq!(r, Rect::new(0, 0, 20, 20));
    assert_eq!(p.pixels().iter().filter(|c| c.alpha() == 0).count(), 0);
}

#[test]
fn flood_fill_colour_is_exact() {
    for c in DEFAULT_PALETTE {
        let mut p = raster::new_pixmap(3, 3);
        if c == Rgba::BLACK {
            p.fill(Rgba::WHITE.to_skia());
        }
        raster::flood_fill(&mut p, 1, 1, c, 0).unwrap();
        assert!(p.pixels().iter().all(|q| Rgba::from_premul(*q) == c), "{c:?}");
    }
}

#[test]
fn flood_fill_tolerance() {
    // A horizontal gradient 0..=99 in red.
    let mut p = raster::new_pixmap(100, 1);
    for x in 0..100 {
        set(&mut p, x, 0, Rgba::rgb(x as u8, 0, 0));
    }
    let r = raster::flood_fill(&mut p.clone(), 0, 0, Rgba::rgb(0, 0, 255), 0).unwrap();
    assert_eq!(r.w, 1, "exact fill stops at the first different pixel");
    let r = raster::flood_fill(&mut p, 0, 0, Rgba::rgb(0, 0, 255), 10).unwrap();
    assert_eq!(r, Rect::new(0, 0, 11, 1), "tolerance is relative to the seed colour");
    assert_eq!(px(&p, 10, 0), Rgba::rgb(0, 0, 255));
    assert_eq!(px(&p, 11, 0), Rgba::rgb(11, 0, 0));
}

#[test]
fn flood_fill_terminates_when_fill_colour_is_within_tolerance() {
    // The new colour itself "matches" the target, so only the visited set stops the fill.
    let mut p = filled(64, 64, Rgba::WHITE);
    let r = raster::flood_fill(&mut p, 30, 30, Rgba::rgb(250, 250, 250), 20).unwrap();
    assert_eq!(r, Rect::new(0, 0, 64, 64));
    assert!(p.pixels().iter().all(|c| Rgba::from_premul(*c) == Rgba::rgb(250, 250, 250)));
}

#[test]
fn flood_fill_large_canvas_is_fast_enough() {
    let mut p = filled(2000, 2000, Rgba::WHITE);
    let t = std::time::Instant::now();
    raster::flood_fill(&mut p, 1000, 1000, RED, 0).unwrap();
    assert!(t.elapsed().as_secs_f32() < 5.0, "flood fill of 4 Mpx took {:?}", t.elapsed());
    assert_eq!(px(&p, 1999, 1999), RED);
}

// ------------------------------------------------------------------ flips and rotations

/// A 5×3 picture where every pixel is distinct.
fn distinct(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut p = raster::new_pixmap(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            set(&mut p, x, y, Rgba::rgb((x * 40) as u8, (y * 70) as u8, 99));
        }
    }
    p
}

#[test]
fn flips_are_involutions_and_mirror_pixels() {
    let p = distinct(5, 3);
    assert_eq!(raster::flip_h(&raster::flip_h(&p)).data(), p.data());
    assert_eq!(raster::flip_v(&raster::flip_v(&p)).data(), p.data());
    let h = raster::flip_h(&p);
    let v = raster::flip_v(&p);
    for y in 0..3 {
        for x in 0..5 {
            assert_eq!(px(&h, x, y), px(&p, 4 - x, y));
            assert_eq!(px(&v, x, y), px(&p, x, 2 - y));
        }
    }
}

#[test]
fn quarter_rotations_compose() {
    let p = distinct(5, 3);
    let r1 = raster::rotate_quarter(&p, 1);
    assert_eq!((r1.width(), r1.height()), (3, 5));
    // Clockwise: the top-left pixel ends up top-right; bottom-left ends up top-left.
    assert_eq!(px(&r1, 2, 0), px(&p, 0, 0));
    assert_eq!(px(&r1, 0, 0), px(&p, 0, 2));
    let mut q = p.clone();
    for _ in 0..4 {
        q = raster::rotate_quarter(&q, 1);
    }
    assert_eq!(q.data(), p.data(), "four quarter turns are the identity");
    assert_eq!(raster::rotate_quarter(&p, 2).data(), raster::flip_v(&raster::flip_h(&p)).data());
    assert_eq!(raster::rotate_quarter(&p, 3).data(), raster::rotate_quarter(&raster::rotate_quarter(&p, 2), 1).data());
    assert_eq!(raster::rotate_quarter(&p, 4).data(), p.data());
    assert_eq!(raster::rotate_quarter(&p, 5).data(), r1.data());
}

#[test]
fn rotate_any_snaps_right_angles_to_exact_rotations() {
    let p = distinct(5, 3);
    assert_eq!(raster::rotate_any(&p, 90.0).data(), raster::rotate_quarter(&p, 1).data());
    assert_eq!(raster::rotate_any(&p, -90.0).data(), raster::rotate_quarter(&p, 3).data());
    assert_eq!(raster::rotate_any(&p, 450.0).data(), raster::rotate_quarter(&p, 1).data());
    assert_eq!(raster::rotate_any(&p, 0.0).data(), p.data());
    assert_eq!(raster::rotate_any(&p, 360.0).data(), p.data());
}

#[test]
fn rotate_any_grows_canvas_and_keeps_centre_colour() {
    let p = filled(100, 50, RED);
    let r = raster::rotate_any(&p, 45.0);
    let want = ((100.0 + 50.0) * std::f32::consts::FRAC_1_SQRT_2).ceil() as u32;
    assert_eq!((r.width(), r.height()), (want, want));
    let (cx, cy) = (r.width() as i32 / 2, r.height() as i32 / 2);
    assert_eq!(px(&r, cx, cy), RED, "interior keeps its exact colour");
    assert_eq!(px(&r, 0, 0).a, 0, "new corners are transparent");
    // Area is preserved (within anti-aliasing).
    let a = coverage(&r);
    assert!((a - 5000.0).abs() < 5000.0 * 0.02, "area {a}");
}

// ------------------------------------------------------------------ resize

#[test]
fn resize_to_same_size_is_identity_and_zero_is_clamped() {
    let p = distinct(5, 3);
    assert_eq!(raster::resize(&p, 5, 3).data(), p.data());
    let z = raster::resize(&p, 0, 0);
    assert_eq!((z.width(), z.height()), (1, 1));
    let z = raster::resize_nearest(&p, 0, 7);
    assert_eq!((z.width(), z.height()), (1, 7));
}

#[test]
fn resize_keeps_solid_colour_exact_and_opaque() {
    // Both code paths: bicubic (mild change) and area-average (big shrink), up and down.
    for c in [RED, Rgba::rgb(34, 177, 76), Rgba::rgb(1, 2, 3), Rgba::WHITE] {
        let p = filled(40, 30, c);
        for (w, h) in [(60, 45), (41, 31), (39, 29), (20, 15), (7, 3), (400, 300), (1, 1), (80, 10)] {
            let r = raster::resize(&p, w, h);
            assert_eq!((r.width(), r.height()), (w, h));
            for (i, q) in r.pixels().iter().enumerate() {
                let got = Rgba::from_premul(*q);
                assert_eq!(got.a, 255, "{c:?} -> {w}×{h}: pixel {i} is not opaque ({got:?})");
                assert_rgb_close(got, c, 1);
            }
        }
    }
}

#[test]
fn resize_does_not_bleed_transparent_colour_into_edges() {
    // Left half red, right half fully transparent. Any visible pixel must stay pure red.
    let mut p = raster::new_pixmap(64, 16);
    for y in 0..16 {
        for x in 0..32 {
            set(&mut p, x, y, RED);
        }
    }
    for (w, h) in [(16, 4), (100, 25), (48, 12)] {
        let r = raster::resize(&p, w, h);
        for q in r.pixels().iter().filter(|q| q.alpha() >= 16) {
            let c = Rgba::from_premul(*q);
            assert!(c.r >= 240 && c.g <= 16 && c.b <= 16, "{w}×{h}: {c:?}");
        }
    }
}

#[test]
fn resize_shrink_averages() {
    // 2×1 black/white shrunk to 1×1 is mid grey.
    let mut p = filled(2, 1, Rgba::WHITE);
    set(&mut p, 0, 0, Rgba::BLACK);
    let c = px(&raster::resize(&p, 1, 1), 0, 0);
    assert!((120..=135).contains(&c.r) && c.r == c.g && c.g == c.b && c.a == 255, "{c:?}");
}

#[test]
fn resize_nearest_replicates_pixels() {
    let p = distinct(2, 2);
    let r = raster::resize_nearest(&p, 4, 6);
    for y in 0..6 {
        for x in 0..4 {
            assert_eq!(px(&r, x, y), px(&p, x / 2, y / 3));
        }
    }
    // Shrinking picks source pixels, never blends.
    let s = raster::resize_nearest(&distinct(8, 8), 3, 3);
    let src = distinct(8, 8);
    for q in s.pixels() {
        assert!(src.pixels().contains(q));
    }
}

// ------------------------------------------------------------------ skew

#[test]
fn skew_size_and_content() {
    assert_eq!(raster::skewed_size(100, 50, 0.0, 0.0), (100.0, 50.0));
    let (w, h) = raster::skewed_size(100, 50, 45.0, 0.0);
    assert_eq!((w, h), (150.0, 50.0));
    assert_eq!(raster::skewed_size(100, 50, -45.0, 0.0), (w, h), "symmetric in sign");
    assert_eq!(raster::skewed_size(100, 50, 0.0, 45.0), (100.0, 150.0));

    let p = filled(100, 50, RED);
    for (hd, vd) in [(30.0, 0.0), (-30.0, 0.0), (0.0, 20.0), (0.0, -20.0), (10.0, 10.0)] {
        let s = raster::skew(&p, hd, vd);
        let (ew, eh) = raster::skewed_size(100, 50, hd, vd);
        assert_eq!((s.width() as f32, s.height() as f32), (ew, eh));
        // A shear preserves area; nothing gets cut off the expanded canvas.
        let a = coverage(&s);
        let want = 5000.0 * (1.0 - hd.to_radians().tan() * vd.to_radians().tan());
        assert!((a - want).abs() < want * 0.02, "skew {hd},{vd}: area {a} want {want}");
        let (cx, cy) = (s.width() as i32 / 2, s.height() as i32 / 2);
        assert_eq!(px(&s, cx, cy), RED);
    }
}

// ------------------------------------------------------------------ colour ops

#[test]
fn invert_keeps_alpha_and_transparency() {
    let mut p = raster::new_pixmap(3, 1);
    set(&mut p, 0, 0, Rgba::rgb(0, 128, 255));
    set(&mut p, 1, 0, Rgba { r: 255, g: 0, b: 0, a: 128 });
    raster::invert(&mut p);
    assert_eq!(px(&p, 0, 0), Rgba::rgb(255, 127, 0));
    let c = px(&p, 1, 0);
    assert_eq!(c.a, 128);
    assert!(c.r <= 1 && c.g >= 253 && c.b >= 253, "{c:?}");
    assert_eq!(px(&p, 2, 0).a, 0, "transparent stays transparent");
}

#[test]
fn monochrome_thresholds_luminance() {
    let mut p = raster::new_pixmap(6, 1);
    let inputs = [
        (Rgba::WHITE, 255),
        (Rgba::BLACK, 0),
        (Rgba::rgb(255, 255, 0), 255), // yellow is bright
        (Rgba::rgb(0, 0, 255), 0),     // blue is dark
        (Rgba::rgb(128, 128, 128), 255),
        (Rgba::rgb(127, 127, 127), 0),
    ];
    for (i, (c, _)) in inputs.iter().enumerate() {
        set(&mut p, i as i32, 0, *c);
    }
    raster::to_monochrome(&mut p);
    for (i, (c, v)) in inputs.iter().enumerate() {
        assert_eq!(px(&p, i as i32, 0), Rgba::rgb(*v, *v, *v), "{c:?}");
    }
    let mut t = raster::new_pixmap(1, 1);
    raster::to_monochrome(&mut t);
    assert_eq!(px(&t, 0, 0).a, 0);
}

#[test]
fn image_conversion_roundtrip() {
    let p = palette_image(3);
    let img = raster::to_image(&p);
    assert_eq!(img.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(raster::from_image(&img).data(), p.data());
    // Semi-transparent pixels come back with the same alpha.
    let mut q = raster::new_pixmap(1, 1);
    set(&mut q, 0, 0, Rgba { r: 10, g: 200, b: 90, a: 77 });
    let back = raster::from_image(&raster::to_image(&q));
    assert_eq!(back.data(), q.data());
}

#[test]
fn transparency_detection() {
    assert!(!raster::has_transparency(&filled(4, 4, RED)));
    assert!(raster::has_transparency(&raster::new_pixmap(4, 4)));
    let mut p = filled(4, 4, RED);
    set(&mut p, 3, 3, Rgba { a: 254, ..RED });
    assert!(raster::has_transparency(&p));
}

#[test]
fn key_out_removes_only_the_exact_opaque_key() {
    let mut p = raster::new_pixmap(4, 1);
    set(&mut p, 0, 0, Rgba::WHITE);
    set(&mut p, 1, 0, Rgba::rgb(254, 255, 255));
    set(&mut p, 2, 0, Rgba { r: 255, g: 255, b: 255, a: 200 });
    set(&mut p, 3, 0, RED);
    raster::key_out(&mut p, Rgba::WHITE);
    assert_eq!(p.pixels()[0], PremultipliedColorU8::TRANSPARENT);
    assert_eq!(px(&p, 1, 0), Rgba::rgb(254, 255, 255));
    assert_eq!(px(&p, 2, 0).a, 200);
    assert_eq!(px(&p, 3, 0), RED);
}
