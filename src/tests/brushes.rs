//! Stroke engine: every brush's colour accuracy, shape, aliasing, bounds tracking (which the
//! undo patch relies on), no-darkening overlap, opacity/eraser commit, and edge cases.

use super::util::*;
use crate::brush::{BrushKind, Media, Rng, Stroke, bresenham};
use crate::color::{DEFAULT_PALETTE, Rgba};
use crate::raster::{self, Rect};

const ALL_KINDS: [BrushKind; 11] = [
    BrushKind::Pencil,
    BrushKind::Brush,
    BrushKind::Calligraphy45,
    BrushKind::Calligraphy135,
    BrushKind::Airbrush,
    BrushKind::Oil,
    BrushKind::Crayon,
    BrushKind::Marker,
    BrushKind::NaturalPencil,
    BrushKind::Watercolor,
    BrushKind::Eraser,
];

fn stroke(kind: BrushKind, color: Rgba, size: f32, pts: &[(f32, f32)], w: u32, h: u32) -> Stroke {
    let mut s = Stroke::new(kind, color, size, 1.0, w, h);
    for &(x, y) in pts {
        s.add_point(x, y);
        s.finish();
    }
    s.tick(0.05);
    s.finish();
    s
}

/// Commit a finished stroke onto a layer exactly as the canvas does on mouse-up.
fn commit(s: &mut Stroke, layer: &mut tiny_skia::Pixmap) {
    s.finish();
    let r = s.bbox;
    if r.is_empty() {
        return;
    }
    let paint = tiny_skia::PixmapPaint {
        opacity: s.opacity,
        blend_mode: if s.is_eraser() { tiny_skia::BlendMode::DestinationOut } else { tiny_skia::BlendMode::SourceOver },
        ..Default::default()
    };
    let ink = raster::copy_rect(&s.out, r);
    layer.draw_pixmap(r.x, r.y, ink.as_ref(), &paint, tiny_skia::Transform::identity(), None);
}

// ------------------------------------------------------------------ metadata

#[test]
fn brush_metadata_is_consistent() {
    let names: std::collections::HashSet<_> = ALL_KINDS.iter().map(|k| k.name()).collect();
    assert_eq!(names.len(), ALL_KINDS.len(), "duplicate brush name");
    assert_eq!(BrushKind::BRUSHES.len(), 9);
    assert!(!BrushKind::BRUSHES.contains(&BrushKind::Pencil) && !BrushKind::BRUSHES.contains(&BrushKind::Eraser));
    for k in ALL_KINDS {
        let (lo, hi) = k.size_range();
        assert!(lo >= 1.0 && lo < hi, "{k:?}");
        assert!((lo..=hi).contains(&k.default_size()), "{k:?} default size outside its range");
        assert!((0.01..=1.0).contains(&k.default_opacity()));
    }
}

#[test]
fn media_maps_to_matching_brushes() {
    assert_eq!(Media::ALL.len(), 7);
    let names: std::collections::HashSet<_> = Media::ALL.iter().map(|m| m.name()).collect();
    assert_eq!(names.len(), 7);
    assert_eq!(Media::Solid.brush(), BrushKind::Brush);
    assert_eq!(Media::Crayon.brush(), BrushKind::Crayon);
    assert_eq!(Media::Marker.brush(), BrushKind::Marker);
    assert_eq!(Media::Oil.brush(), BrushKind::Oil);
    assert_eq!(Media::NaturalPencil.brush(), BrushKind::NaturalPencil);
    assert_eq!(Media::Watercolor.brush(), BrushKind::Watercolor);
}

// ------------------------------------------------------------------ colour accuracy

#[test]
fn solid_brushes_paint_the_exact_colour() {
    // Fully covered pixels of these brushes must be the chosen colour, bit for bit.
    for kind in [BrushKind::Pencil, BrushKind::Brush, BrushKind::Calligraphy45, BrushKind::Calligraphy135, BrushKind::Airbrush] {
        for c in DEFAULT_PALETTE {
            let s = stroke(kind, c, 12.0, &[(10.0, 30.0), (50.0, 30.0)], 60, 60);
            let full: Vec<Rgba> = s.out.pixels().iter().filter(|p| p.alpha() == 255).map(|p| Rgba::from_premul(*p)).collect();
            assert!(!full.is_empty(), "{kind:?} has no fully covered pixels");
            assert!(full.iter().all(|&p| p == c), "{kind:?} {c:?}: found {:?}", full.iter().find(|&&p| p != c));
        }
    }
}

#[test]
fn aliased_brushes_have_no_partial_alpha() {
    for kind in [BrushKind::Pencil, BrushKind::Eraser, BrushKind::Airbrush] {
        for size in [1.0, 2.0, 5.0, 17.0] {
            let s = stroke(kind, Rgba::BLACK, size, &[(10.0, 10.0), (43.3, 27.7), (12.1, 50.9)], 60, 60);
            assert!(ink(&s.out) > 0, "{kind:?} {size}");
            assert!(s.out.pixels().iter().all(|p| p.alpha() == 0 || p.alpha() == 255), "{kind:?} {size}: anti-aliased pixel");
        }
    }
}

#[test]
fn smooth_brushes_are_anti_aliased() {
    let s = stroke(BrushKind::Brush, Rgba::BLACK, 9.0, &[(10.0, 10.0), (50.0, 37.0)], 60, 60);
    assert!(s.out.pixels().iter().any(|p| p.alpha() > 0 && p.alpha() < 255), "no soft edge");
}

#[test]
fn textured_brushes_keep_the_hue() {
    // Texture changes alpha (and oil shading darkens), but never shifts the colour itself.
    for kind in [BrushKind::Marker, BrushKind::Crayon, BrushKind::NaturalPencil, BrushKind::Watercolor, BrushKind::Oil] {
        for c in [Rgba::rgb(237, 28, 36), Rgba::rgb(0, 162, 232), Rgba::rgb(34, 177, 76), Rgba::rgb(255, 242, 0)] {
            let s = stroke(kind, c, 30.0, &[(20.0, 50.0), (80.0, 50.0)], 100, 100);
            let mut checked = 0;
            for p in s.out.pixels().iter().filter(|p| p.alpha() >= 96) {
                let got = Rgba::from_premul(*p);
                checked += 1;
                if kind == BrushKind::Oil {
                    // Shading scales every channel by the same factor in [0.72, 1].
                    for (g, w) in [(got.r, c.r), (got.g, c.g), (got.b, c.b)] {
                        assert!(g <= w.saturating_add(3) && g as f32 >= w as f32 * 0.70 - 3.0, "{kind:?} {c:?}: {got:?}");
                    }
                } else if kind == BrushKind::Watercolor {
                    // Pigment pooling at the rim darkens by up to 15%.
                    for (g, w) in [(got.r, c.r), (got.g, c.g), (got.b, c.b)] {
                        assert!(g <= w.saturating_add(3) && g as f32 >= w as f32 * 0.83 - 3.0, "{kind:?} {c:?}: {got:?}");
                    }
                } else {
                    assert_rgb_close(got, c, 3);
                }
            }
            assert!(checked > 20, "{kind:?}: only {checked} solid-ish pixels");
        }
    }
}

#[test]
fn marker_is_translucent_and_does_not_build_up_within_a_stroke() {
    // Paint's marker: ~62% alpha, and scribbling back and forth in one stroke never darkens.
    let pts: Vec<(f32, f32)> = (0..12).map(|i| if i % 2 == 0 { (20.0, 50.0) } else { (80.0, 50.0) }).collect();
    let s = stroke(BrushKind::Marker, Rgba::BLACK, 20.0, &pts, 100, 100);
    let max = s.out.pixels().iter().map(|p| p.alpha()).max().unwrap();
    assert!((150..=165).contains(&max), "marker alpha {max}");
    let once = stroke(BrushKind::Marker, Rgba::BLACK, 20.0, &[(20.0, 50.0), (80.0, 50.0)], 100, 100);
    assert_eq!(px(&s.out, 50, 50), px(&once.out, 50, 50));
}

#[test]
fn overlapping_strokes_never_darken() {
    for kind in ALL_KINDS {
        if kind == BrushKind::Airbrush {
            continue; // the airbrush is meant to accumulate
        }
        let a = stroke(kind, Rgba::rgb(200, 30, 30), 24.0, &[(20.0, 50.0), (80.0, 50.0)], 100, 100);
        let b = stroke(kind, Rgba::rgb(200, 30, 30), 24.0, &[(20.0, 50.0), (80.0, 50.0), (20.0, 50.0), (80.0, 50.0)], 100, 100);
        if kind == BrushKind::Oil {
            // The oil nib flips with the direction of travel, so going back lays a mirrored
            // bristle pattern: the union of two passes, but never darker than one pass.
            let peak = |s: &Stroke| s.out.pixels().iter().map(|p| p.alpha()).max().unwrap();
            assert!(peak(&b) <= peak(&a) + 1, "Oil built up: {} > {}", peak(&b), peak(&a));
            continue;
        }
        // The repeated path covers exactly the same pixels with the same values.
        let diff = alpha_diff(&a.out, &b.out);
        assert!(diff < 1.0, "{kind:?} built up: {diff}");
    }
}

#[test]
fn consecutive_segments_join_without_seams() {
    // A straight stroke drawn in many short segments must look like one long segment:
    // overlapping round caps at the joints mustn't leave darker beads along the edges.
    for kind in [BrushKind::Brush, BrushKind::Marker, BrushKind::Crayon, BrushKind::Watercolor] {
        let one = stroke(kind, Rgba::BLACK, 16.0, &[(20.0, 50.3), (80.0, 50.3)], 100, 100);
        let pts: Vec<(f32, f32)> = (0..=30).map(|i| (20.0 + 2.0 * i as f32, 50.3)).collect();
        let many = stroke(kind, Rgba::BLACK, 16.0, &pts, 100, 100);
        let d = alpha_diff(&one.out, &many.out) / coverage(&one.out);
        assert!(d < 0.01, "{kind:?}: segmented stroke differs by {:.2}%", d * 100.0);
    }
}

// ------------------------------------------------------------------ geometry

#[test]
fn pencil_lines_are_one_pixel_and_hit_the_endpoints() {
    for (a, b) in [((2.0, 2.0), (30.0, 9.0)), ((30.0, 9.0), (2.0, 2.0)), ((5.5, 30.2), (5.5, 2.9)), ((0.0, 0.0), (31.0, 31.0))] {
        let s = stroke(BrushKind::Pencil, Rgba::BLACK, 1.0, &[a, b], 32, 32);
        let n = ink(&s.out);
        let want = (b.0.floor() - a.0.floor()).abs().max((b.1.floor() - a.1.floor()).abs()) as usize + 1;
        assert_eq!(n, want, "{a:?}->{b:?}");
        assert_eq!(px(&s.out, a.0 as i32, a.1 as i32), Rgba::BLACK);
        assert_eq!(px(&s.out, b.0 as i32, b.1 as i32), Rgba::BLACK);
    }
}

#[test]
fn bresenham_covers_every_step() {
    let mut v = vec![];
    bresenham((3.0, 3.0), (3.0, 3.0), |x, y| v.push((x, y)));
    assert_eq!(v, vec![(3, 3)]);
    for (a, b) in [((0.0, 0.0), (10.0, 3.0)), ((10.0, 3.0), (0.0, 0.0)), ((0.0, 0.0), (-4.0, 9.0))] {
        let mut v = vec![];
        bresenham(a, b, |x, y| v.push((x, y)));
        assert_eq!(v.first(), Some(&(a.0 as i32, a.1 as i32)));
        assert_eq!(v.last(), Some(&(b.0 as i32, b.1 as i32)));
        // 8-connected with no gaps or repeats.
        for w in v.windows(2) {
            let (dx, dy) = ((w[1].0 - w[0].0).abs(), (w[1].1 - w[0].1).abs());
            assert!(dx <= 1 && dy <= 1 && (dx, dy) != (0, 0), "{a:?}->{b:?}: {w:?}");
        }
    }
}

#[test]
fn a_single_click_leaves_a_mark() {
    for kind in ALL_KINDS {
        let mut s = Stroke::new(kind, Rgba::BLACK, 10.0, 1.0, 40, 40);
        s.add_point(20.0, 20.0);
        s.finish();
        assert!(ink(&s.out) > 0, "{kind:?} click left nothing");
        assert!(s.bbox.contains(20, 20), "{kind:?}");
    }
}

#[test]
fn brush_width_matches_size() {
    // A horizontal round-brush stroke is `size` pixels tall in the middle.
    for size in [4.0, 10.0, 31.0] {
        let s = stroke(BrushKind::Brush, Rgba::BLACK, size, &[(20.0, 50.0), (80.0, 50.0)], 100, 100);
        let col: f32 = (0..100).map(|y| px(&s.out, 50, y).a as f32 / 255.0).sum();
        assert!((col - size).abs() <= 1.0, "size {size}: column coverage {col}");
    }
    // The eraser's nib is square.
    let s = stroke(BrushKind::Eraser, Rgba::BLACK, 10.0, &[(50.0, 50.0)], 100, 100);
    let bb = ink_bbox(&s.out).unwrap();
    assert!((bb.w - bb.h).abs() <= 1 && (9..=11).contains(&bb.w), "{bb:?}");
}

#[test]
fn calligraphy_nibs_are_angled() {
    // A stroke along the nib is thin; across the nib is thick. The 45° and 135° nibs are
    // mirror images of each other. Screen y points down, so 45° runs up-right.
    let up_right = [(30.0, 70.0), (70.0, 30.0)];
    let down_right = [(30.0, 30.0), (70.0, 70.0)];
    let ink_of = |k, pts: &[(f32, f32)]| ink(&stroke(k, Rgba::BLACK, 20.0, pts, 100, 100).out);
    let (a45, b45) = (ink_of(BrushKind::Calligraphy45, &up_right), ink_of(BrushKind::Calligraphy45, &down_right));
    let (a135, b135) = (ink_of(BrushKind::Calligraphy135, &up_right), ink_of(BrushKind::Calligraphy135, &down_right));
    assert!(b45 > 3 * a45, "45° nib: along {a45}, across {b45}");
    assert!(a135 > 3 * b135, "135° nib: along {b135}, across {a135}");
    assert!((a45 as i64 - b135 as i64).abs() <= (a45 as i64 / 10).max(4), "nibs aren't mirror images: {a45} vs {b135}");
}

#[test]
fn airbrush_accumulates_while_held_and_is_deterministic() {
    let mut s = Stroke::new(BrushKind::Airbrush, Rgba::BLACK, 40.0, 1.0, 100, 100);
    assert!(!s.tick(0.1), "no point yet");
    s.add_point(50.0, 50.0);
    s.finish();
    let first = ink(&s.out);
    for _ in 0..20 {
        assert!(s.tick(0.05));
    }
    s.finish();
    let later = ink(&s.out);
    assert!(later > first, "holding still adds paint: {first} -> {later}");
    // Every speck lands inside the nozzle's circle.
    let bb = ink_bbox(&s.out).unwrap();
    assert!(bb.x >= 29 && bb.y >= 29 && bb.right() <= 71 && bb.bottom() <= 71, "{bb:?}");
    // Same inputs, same pixels.
    let again = stroke(BrushKind::Airbrush, Rgba::BLACK, 40.0, &[(10.0, 10.0), (90.0, 90.0)], 100, 100);
    let again2 = stroke(BrushKind::Airbrush, Rgba::BLACK, 40.0, &[(10.0, 10.0), (90.0, 90.0)], 100, 100);
    assert_eq!(again.out.data(), again2.out.data());
    // Ticking any other brush is a no-op.
    let mut b = Stroke::new(BrushKind::Brush, Rgba::BLACK, 10.0, 1.0, 10, 10);
    b.add_point(5.0, 5.0);
    assert!(!b.tick(1.0));
}

#[test]
fn rng_stays_in_unit_interval() {
    let mut r = Rng::new(0); // a zero seed must not get stuck at zero
    let v: Vec<f32> = (0..10_000).map(|_| r.next_f32()).collect();
    assert!(v.iter().all(|x| (0.0..1.0).contains(x)));
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    assert!((mean - 0.5).abs() < 0.02, "mean {mean}");
}

// ------------------------------------------------------------------ bounds (undo safety)

#[test]
fn every_inked_pixel_is_inside_the_stroke_bbox() {
    // History records only `bbox`, so ink outside it would survive an undo.
    let paths: [&[(f32, f32)]; 4] = [
        &[(50.0, 50.0)],
        &[(10.0, 10.0), (90.0, 15.0), (20.0, 85.0), (88.0, 88.0)],
        &[(-30.0, 50.0), (130.0, 50.0)],
        &[(0.0, 0.0), (99.9, 99.9)],
    ];
    for kind in ALL_KINDS {
        for size in [1.0, 7.0, 40.0, 248.0] {
            for pts in paths {
                let s = stroke(kind, Rgba::BLACK, size, pts, 100, 100);
                if let Some(bb) = ink_bbox(&s.out) {
                    assert!(
                        s.bbox.union(&bb) == s.bbox,
                        "{kind:?} size {size} {pts:?}: ink {bb:?} escapes bbox {:?}",
                        s.bbox
                    );
                }
            }
        }
    }
}

#[test]
fn polyline_and_fill_bounds_cover_ink() {
    let pts = [(10.0, 10.0), (90.0, 10.0), (50.0, 90.0)];
    for kind in ALL_KINDS {
        let mut s = Stroke::new(kind, Rgba::BLACK, 12.0, 1.0, 100, 100);
        s.add_polyline(&pts, true);
        let mut pb = tiny_skia::PathBuilder::new();
        pb.push_circle(50.0, 50.0, 20.3);
        s.fill_path(&pb.finish().unwrap());
        s.finish();
        let bb = ink_bbox(&s.out).unwrap();
        assert_eq!(s.bbox.union(&bb), s.bbox, "{kind:?}");
    }
}

// ------------------------------------------------------------------ edge cases

#[test]
fn strokes_off_canvas_and_with_extreme_input_do_not_panic() {
    let cases: [&[(f32, f32)]; 5] = [
        &[(-500.0, -500.0), (-400.0, -450.0)],
        &[(1e7, 1e7), (-1e7, -1e7)],
        &[(5.0, 5.0), (5.0, 5.0), (5.0, 5.0)],
        &[(0.0, 0.0), (0.001, 0.0)],
        &[(9.99, 9.99), (-0.01, -0.01)],
    ];
    for kind in ALL_KINDS {
        for size in [1.0, 248.0] {
            for pts in cases {
                let s = stroke(kind, Rgba::BLACK, size, pts, 10, 10);
                let _ = s.bbox.clamp_to(10, 10);
            }
        }
    }
    // A fully off-canvas stroke leaves nothing to record.
    let s = stroke(BrushKind::Brush, Rgba::BLACK, 5.0, &[(-50.0, -50.0), (-40.0, -40.0)], 10, 10);
    assert_eq!(ink(&s.out), 0);
    assert!(s.bbox.is_empty());
    // A 1×1 canvas works too.
    let s = stroke(BrushKind::Watercolor, Rgba::BLACK, 30.0, &[(0.0, 0.0)], 1, 1);
    assert!(s.bbox.w <= 1 && s.bbox.h <= 1);
}

// ------------------------------------------------------------------ committing

#[test]
fn opacity_blends_the_whole_stroke_once() {
    let mut layer = raster::filled(100, 100, Rgba::WHITE);
    let mut s = Stroke::new(BrushKind::Brush, Rgba::BLACK, 20.0, 0.5, 100, 100);
    for p in [(20.0, 50.0), (80.0, 50.0), (20.0, 50.0)] {
        s.add_point(p.0, p.1);
    }
    commit(&mut s, &mut layer);
    let c = px(&layer, 50, 50);
    assert!((125..=130).contains(&c.r) && c.r == c.g && c.g == c.b && c.a == 255, "{c:?}");
}

#[test]
fn eraser_clears_to_transparent_and_respects_bbox() {
    let mut layer = raster::filled(60, 60, Rgba::rgb(0, 162, 232));
    let mut s = Stroke::new(BrushKind::Eraser, Rgba::WHITE, 10.0, 1.0, 60, 60);
    s.add_point(30.0, 30.0);
    s.add_point(40.0, 30.0);
    commit(&mut s, &mut layer);
    assert_eq!(px(&layer, 35, 30).a, 0);
    assert_eq!(px(&layer, 0, 0), Rgba::rgb(0, 162, 232));
    let erased = Rect::new(0, 0, 60, 60);
    let cleared = (0..60).flat_map(|y| (0..60).map(move |x| (x, y))).filter(|&(x, y)| px(&layer, x, y).a == 0);
    for (x, y) in cleared {
        assert!(s.bbox.contains(x, y) && erased.contains(x, y));
    }
}
