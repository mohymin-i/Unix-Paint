//! Shapes: geometry (analytic areas, symmetry, orientation), flattening, and the editable
//! pending shape (fill/outline colours, thickness, media, bounds, clipping, caching).

use super::util::*;
use crate::brush::Media;
use crate::color::Rgba;
use crate::raster::{self, Rect};
use crate::shape_edit::{PendingShape, ShapeParams};
use crate::shapes::{self, ShapeKind};

const FILL: Rgba = Rgba::rgb(237, 28, 36);
const LINE: Rgba = Rgba::rgb(63, 72, 204);

/// Solid-fill the shape's path into a `w`×`h` pixmap (box = whole pixmap).
fn fill_shape(k: ShapeKind, w: u32, h: u32) -> tiny_skia::Pixmap {
    let path = k.path(0.0, 0.0, w as f32, h as f32).unwrap();
    let mut p = raster::new_pixmap(w, h);
    let mut paint = tiny_skia::Paint::default();
    paint.set_color(Rgba::BLACK.to_skia());
    paint.anti_alias = true;
    p.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    p
}

fn params(outline: Media, fill: Media, size: f32) -> ShapeParams {
    ShapeParams { outline, fill, size, outline_color: LINE, fill_color: FILL }
}

fn pending(k: ShapeKind, a: (f32, f32), b: (f32, f32), p: ShapeParams) -> PendingShape {
    let mut s = PendingShape::new(k, a, p);
    match k {
        ShapeKind::Curve => s.pts = vec![a, b, (a.0, b.1), (b.0, a.1)],
        ShapeKind::Polygon => {
            s.pts = vec![a, (b.0, a.1), ((a.0 + b.0) / 2.0, b.1)];
            s.closed = true;
        }
        _ => s.pts[1] = b,
    }
    s
}

// ------------------------------------------------------------------ catalogue

#[test]
fn catalogue_matches_paint() {
    assert_eq!(ShapeKind::ALL.len(), 23);
    let names: std::collections::HashSet<_> = ShapeKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(names.len(), 23, "duplicate shape name");
    let unique: std::collections::HashSet<_> = ShapeKind::ALL.iter().collect();
    assert_eq!(unique.len(), 23, "duplicate shape kind in the gallery");
    for k in ShapeKind::ALL {
        let point_shape = matches!(k, ShapeKind::Line | ShapeKind::Curve | ShapeKind::Polygon);
        assert_eq!(k.is_box_shape(), !point_shape, "{k:?}");
        assert_eq!(k.is_closed(), !matches!(k, ShapeKind::Line | ShapeKind::Curve), "{k:?}");
    }
}

// ------------------------------------------------------------------ geometry

#[test]
fn filled_areas_match_the_geometry() {
    // Fraction of the bounding box each shape covers, worked out from its definition.
    let deg = |d: f32| d.to_radians();
    let pentagon_box = 2.0 * deg(72.0).sin() * (1.0 + deg(36.0).cos());
    let cases = [
        (ShapeKind::Rectangle, 1.0),
        (ShapeKind::Oval, std::f32::consts::FRAC_PI_4),
        (ShapeKind::Triangle, 0.5),
        (ShapeKind::RightTriangle, 0.5),
        (ShapeKind::Diamond, 0.5),
        (ShapeKind::Hexagon, 0.75),
        (ShapeKind::RightArrow, 0.5),
        (ShapeKind::LeftArrow, 0.5),
        (ShapeKind::UpArrow, 0.5),
        (ShapeKind::DownArrow, 0.5),
        (ShapeKind::Pentagon, 2.5 * deg(72.0).sin() / pentagon_box),
        (ShapeKind::FivePointStar, 5.0 * 0.382 * deg(36.0).sin() / pentagon_box),
        (ShapeKind::FourPointStar, 4.0 * 0.38 * deg(45.0).sin() / 4.0),
        (ShapeKind::SixPointStar, 6.0 * 0.577 * deg(30.0).sin() / (2.0 * deg(60.0).sin() * 2.0)),
    ];
    let (w, h) = (300, 200);
    for (k, frac) in cases {
        let a = coverage(&fill_shape(k, w, h)) / (w * h) as f32;
        assert!((a - frac).abs() < 0.01, "{k:?}: covers {a:.4} of its box, expected {frac:.4}");
    }
}

#[test]
fn every_box_shape_fills_its_box_edge_to_edge() {
    let (w, h) = (240, 160);
    for k in ShapeKind::ALL.into_iter().filter(|k| k.is_box_shape()) {
        let p = fill_shape(k, w, h);
        let bb = ink_bbox(&p).unwrap_or_else(|| panic!("{k:?} drew nothing"));
        // The cloud's thought bubbles and the callout tails don't reach every edge.
        let slack = match k {
            ShapeKind::CloudCallout => 40,
            ShapeKind::Heart => 6,
            _ => 1,
        };
        assert!(bb.x <= slack && bb.y <= slack, "{k:?}: {bb:?}");
        assert!(bb.right() >= w as i32 - slack && bb.bottom() >= h as i32 - slack, "{k:?}: {bb:?}");
        assert!(bb.right() <= w as i32 && bb.bottom() <= h as i32);
    }
}

#[test]
fn symmetric_shapes_are_mirror_symmetric() {
    let (w, h) = (200, 160);
    let lr = [
        ShapeKind::Rectangle,
        ShapeKind::Oval,
        ShapeKind::RoundedRectangle,
        ShapeKind::Triangle,
        ShapeKind::Diamond,
        ShapeKind::Pentagon,
        ShapeKind::Hexagon,
        ShapeKind::UpArrow,
        ShapeKind::DownArrow,
        ShapeKind::FourPointStar,
        ShapeKind::FivePointStar,
        ShapeKind::SixPointStar,
        ShapeKind::Heart,
    ];
    for k in lr {
        let p = fill_shape(k, w, h);
        let d = alpha_diff(&p, &raster::flip_h(&p)) / coverage(&p);
        assert!(d < 0.005, "{k:?} isn't left-right symmetric ({d:.4})");
    }
    for k in [ShapeKind::Rectangle, ShapeKind::Oval, ShapeKind::Diamond, ShapeKind::Hexagon, ShapeKind::LeftArrow, ShapeKind::RightArrow, ShapeKind::FourPointStar] {
        let p = fill_shape(k, w, h);
        let d = alpha_diff(&p, &raster::flip_v(&p)) / coverage(&p);
        assert!(d < 0.005, "{k:?} isn't top-bottom symmetric ({d:.4})");
    }
}

#[test]
fn arrows_point_the_right_way() {
    let (w, h) = (200, 200);
    let mirror = |a, b, f: fn(&tiny_skia::Pixmap) -> tiny_skia::Pixmap| {
        let (p, q) = (fill_shape(a, w, h), fill_shape(b, w, h));
        alpha_diff(&f(&p), &q) / coverage(&p)
    };
    assert!(mirror(ShapeKind::RightArrow, ShapeKind::LeftArrow, raster::flip_h) < 0.005);
    assert!(mirror(ShapeKind::UpArrow, ShapeKind::DownArrow, raster::flip_v) < 0.005);
    // The head (widest part) is at the pointing end.
    let col = |p: &tiny_skia::Pixmap, x: i32| (0..h as i32).filter(|&y| px(p, x, y).a > 128).count();
    let row = |p: &tiny_skia::Pixmap, y: i32| (0..w as i32).filter(|&x| px(p, x, y).a > 128).count();
    let r = fill_shape(ShapeKind::RightArrow, w, h);
    assert!(col(&r, 130) > col(&r, 50), "right arrow's head isn't on the right");
    let u = fill_shape(ShapeKind::UpArrow, w, h);
    assert!(row(&u, 70) > row(&u, 150), "up arrow's head isn't at the top");
    // Tips: right arrow touches the right edge only in the middle.
    assert!(px(&r, 195, 100).a > 200 && px(&r, 195, 10).a == 0);
}

#[test]
fn triangles_have_the_right_orientation() {
    let p = fill_shape(ShapeKind::Triangle, 100, 100);
    assert!(px(&p, 50, 2).a > 128 && px(&p, 3, 2).a == 0 && px(&p, 96, 2).a == 0, "apex at top centre");
    assert!(px(&p, 1, 98).a > 128 && px(&p, 98, 98).a > 128, "flat base");
    let r = fill_shape(ShapeKind::RightTriangle, 100, 100);
    assert!(px(&r, 1, 3).a > 128 && px(&r, 98, 1).a == 0 && px(&r, 1, 98).a > 128 && px(&r, 97, 99).a > 128, "right angle bottom-left");
}

#[test]
fn star_points_reach_out() {
    for (k, n) in [(ShapeKind::FourPointStar, 4), (ShapeKind::FivePointStar, 5), (ShapeKind::SixPointStar, 6)] {
        let path = k.path(0.0, 0.0, 100.0, 100.0).unwrap();
        let poly = &shapes::flatten(&path, 1.0)[0].0;
        assert_eq!(poly.len(), 2 * n, "{k:?}");
        // Centre of the star = mean of its vertices (it's symmetric).
        let cx = poly.iter().map(|p| p.0).sum::<f32>() / poly.len() as f32;
        let cy = poly.iter().map(|p| p.1).sum::<f32>() / poly.len() as f32;
        let d: Vec<f32> = poly.iter().map(|&(x, y)| (x - cx).hypot(y - cy)).collect();
        // Vertices alternate outer, inner, starting with the top point.
        for i in 0..d.len() {
            assert_eq!(d[i] > d[(i + 1) % d.len()], i % 2 == 0, "{k:?} vertex {i}: {d:?}");
        }
    }
}

#[test]
fn drag_direction_does_not_matter() {
    for k in ShapeKind::ALL.into_iter().filter(|k| k.is_box_shape()) {
        let a = k.path(10.0, 20.0, 110.0, 90.0).unwrap().bounds();
        for (x0, y0, x1, y1) in [(110.0, 90.0, 10.0, 20.0), (110.0, 20.0, 10.0, 90.0), (10.0, 90.0, 110.0, 20.0)] {
            let b = k.path(x0, y0, x1, y1).unwrap().bounds();
            assert_eq!(a, b, "{k:?}");
        }
    }
}

#[test]
fn degenerate_and_huge_boxes_still_produce_paths() {
    for k in ShapeKind::ALL.into_iter().filter(|k| k.is_box_shape()) {
        for (x0, y0, x1, y1) in [(5.0, 5.0, 5.0, 5.0), (5.0, 5.0, 5.0, 80.0), (0.0, 0.0, 0.3, 0.3), (-1e5, -1e5, 1e5, 1e5)] {
            assert!(k.path(x0, y0, x1, y1).is_some(), "{k:?} ({x0},{y0})-({x1},{y1})");
        }
    }
}

#[test]
fn flatten_splits_subpaths() {
    let rect = ShapeKind::Rectangle.path(0.0, 0.0, 10.0, 10.0).unwrap();
    let f = shapes::flatten(&rect, 1.0);
    assert_eq!(f.len(), 1);
    assert!(f[0].1, "rectangle is closed");
    assert!(f[0].0.len() >= 4);
    let cloud = ShapeKind::CloudCallout.path(0.0, 0.0, 200.0, 150.0).unwrap();
    let f = shapes::flatten(&cloud, 1.0);
    assert_eq!(f.len(), 4, "cloud + three thought bubbles");
    assert!(f.iter().all(|(_, closed)| *closed));
    // Curves are subdivided finely enough to look round.
    let oval = ShapeKind::Oval.path(0.0, 0.0, 400.0, 400.0).unwrap();
    let pts = &shapes::flatten(&oval, 2.0)[0].0;
    assert!(pts.len() > 40, "oval flattened to only {} points", pts.len());
    for &(x, y) in pts {
        let r = (x - 200.0).hypot(y - 200.0);
        assert!((r - 200.0).abs() < 2.5, "flattened point off the circle: r = {r}");
    }
    // An open path stays open.
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(0.0, 0.0);
    pb.line_to(5.0, 5.0);
    let f = shapes::flatten(&pb.finish().unwrap(), 1.0);
    assert_eq!(f, vec![(vec![(0.0, 0.0), (5.0, 5.0)], false)]);
}

// ------------------------------------------------------------------ pending shape rendering

#[test]
fn fill_and_outline_colours_are_exact() {
    let mut layer = raster::new_pixmap(100, 100);
    pending(ShapeKind::Rectangle, (10.0, 10.0), (90.0, 90.0), params(Media::Solid, Media::Solid, 6.0)).commit(&mut layer);
    assert_eq!(px(&layer, 50, 50), FILL);
    assert_eq!(px(&layer, 10, 50), LINE, "outline centred on the edge");
    assert_eq!(px(&layer, 50, 10), LINE);
    assert_eq!(px(&layer, 5, 5).a, 0);
}

#[test]
fn outline_only_and_fill_only() {
    let mut a = raster::new_pixmap(100, 100);
    pending(ShapeKind::Oval, (10.0, 10.0), (90.0, 90.0), params(Media::Solid, Media::None, 4.0)).commit(&mut a);
    assert_eq!(px(&a, 50, 50).a, 0, "no fill");
    assert_eq!(px(&a, 10, 50), LINE);
    let mut b = raster::new_pixmap(100, 100);
    pending(ShapeKind::Oval, (10.0, 10.0), (90.0, 90.0), params(Media::None, Media::Solid, 4.0)).commit(&mut b);
    assert_eq!(px(&b, 50, 50), FILL);
    assert!(b.pixels().iter().filter(|p| p.alpha() == 255).all(|p| Rgba::from_premul(*p) == FILL), "fill-only shape has outline colour");
    // Neither: nothing at all.
    let mut c = raster::new_pixmap(100, 100);
    pending(ShapeKind::Oval, (10.0, 10.0), (90.0, 90.0), params(Media::None, Media::None, 4.0)).commit(&mut c);
    assert_eq!(ink(&c), 0);
}

#[test]
fn outline_thickness_matches_size() {
    for size in [1.0, 5.0, 12.0, 50.0] {
        let mut layer = raster::new_pixmap(200, 200);
        pending(ShapeKind::Rectangle, (60.0, 60.0), (140.0, 140.0), params(Media::Solid, Media::None, size)).commit(&mut layer);
        let thick: f32 = (0..100).map(|x| px(&layer, x, 100).a as f32 / 255.0).sum();
        assert!((thick - size).abs() <= 1.0, "size {size}: left edge is {thick} px thick");
    }
}

#[test]
fn line_and_curve() {
    let mut layer = raster::new_pixmap(100, 100);
    let mut l = pending(ShapeKind::Line, (10.0, 10.0), (90.0, 60.0), params(Media::Solid, Media::Solid, 3.0));
    l.commit(&mut layer);
    assert_eq!(px(&layer, 10, 10), LINE);
    assert_eq!(px(&layer, 90, 60), LINE);
    assert_eq!(px(&layer, 50, 35), LINE, "midpoint");
    assert!(!layer.pixels().iter().any(|p| Rgba::from_premul(*p) == FILL), "lines are never filled");

    // An S-curve leaves the straight chord.
    let mut layer = raster::new_pixmap(100, 100);
    let mut c = PendingShape::new(ShapeKind::Curve, (10.0, 50.0), params(Media::Solid, Media::None, 3.0));
    c.pts = vec![(10.0, 50.0), (90.0, 50.0), (35.0, 0.0), (65.0, 100.0)];
    c.commit(&mut layer);
    assert_eq!(px(&layer, 50, 50), LINE, "passes through the centre");
    assert!(px(&layer, 30, 50).a == 0, "bends away from the chord");
    assert!((0..50).any(|y| px(&layer, 30, y).a > 0), "first bend is above");
    assert!((50..100).any(|y| px(&layer, 70, y).a > 0), "second bend is below");
}

#[test]
fn polygon_is_filled_only_once_closed() {
    let p = params(Media::Solid, Media::Solid, 2.0);
    let mut open = PendingShape::new(ShapeKind::Polygon, (10.0, 10.0), p.clone());
    open.pts = vec![(10.0, 10.0), (90.0, 10.0), (50.0, 90.0)];
    let mut layer = raster::new_pixmap(100, 100);
    open.commit(&mut layer);
    assert_eq!(px(&layer, 50, 40).a, 0, "open polygon filled");
    assert_eq!(px(&layer, 30, 50).a, 0, "open polygon has a closing edge");
    let mut closed = pending(ShapeKind::Polygon, (10.0, 10.0), (90.0, 90.0), p);
    let mut layer = raster::new_pixmap(100, 100);
    closed.commit(&mut layer);
    assert_eq!(px(&layer, 50, 40), FILL);
}

#[test]
fn degenerate_shapes_are_detected() {
    let p = params(Media::Solid, Media::None, 3.0);
    for k in ShapeKind::ALL {
        if k != ShapeKind::Polygon {
            assert!(PendingShape::new(k, (10.0, 10.0), p.clone()).is_degenerate(), "{k:?}: a click is degenerate");
        }
        let s = pending(k, (10.0, 10.0), (40.0, 40.0), p.clone());
        assert!(!s.is_degenerate(), "{k:?}");
    }
    let mut poly = PendingShape::new(ShapeKind::Polygon, (1.0, 1.0), p);
    poly.pts.truncate(1);
    assert!(poly.is_degenerate());
}

#[test]
fn committed_ink_stays_inside_bounds_and_is_not_clipped() {
    // `bounds()` is both the undo patch and the size of the scratch pixmap the shape renders
    // into. Ink outside would survive undo; ink touching its edge means the shape was cut off.
    let boxes = [((60.0, 60.0), (140.0, 140.0)), ((60.0, 40.0), (90.0, 160.0)), ((40.0, 80.0), (160.0, 100.0))];
    let mut failures = vec![];
    // Solid outlines get every size and box (mitred corners are the risk); textured media
    // round their corners, so one thick size is enough for them.
    let mut cases = vec![];
    for size in [1.0, 10.0, 30.0, 50.0] {
        cases.extend(boxes.iter().map(|&bx| (Media::Solid, size, bx)));
    }
    for media in [Media::Crayon, Media::Marker, Media::Oil, Media::NaturalPencil, Media::Watercolor] {
        cases.push((media, 40.0, boxes[1]));
    }
    for k in ShapeKind::ALL {
        for &(media, size, (a, b)) in &cases {
            let mut s = pending(k, a, b, params(media, Media::Solid, size));
            let mut layer = raster::new_pixmap(200, 200);
            let r = s.commit(&mut layer);
            let Some(bb) = ink_bbox(&layer) else { panic!("{k:?} {media:?} {size} drew nothing") };
            if r.union(&bb) != r {
                failures.push(format!("{k:?} {media:?} size {size} box {a:?}-{b:?}: ink {bb:?} outside bounds {r:?}"));
            } else if bb.x == r.x || bb.y == r.y || bb.right() == r.right() || bb.bottom() == r.bottom() {
                failures.push(format!("{k:?} {media:?} size {size} box {a:?}-{b:?}: ink {bb:?} clipped at bounds {r:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} cases:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn thick_mitred_corners_are_drawn_in_full() {
    // A square diamond's top corner is 90°: a 30 px mitred outline pokes 15·√2 ≈ 21 px above
    // the vertex, well past half the line width.
    let mut layer = raster::new_pixmap(200, 200);
    pending(ShapeKind::Diamond, (60.0, 60.0), (140.0, 140.0), params(Media::Solid, Media::None, 30.0)).commit(&mut layer);
    assert_eq!(px(&layer, 100, 41), LINE, "corner tip missing");
    assert!(px(&layer, 100, 36).a == 0, "tip too long");
    // Same for a rectangle's corners: the miter is the full square corner.
    let mut layer = raster::new_pixmap(200, 200);
    pending(ShapeKind::Rectangle, (60.0, 60.0), (140.0, 140.0), params(Media::Solid, Media::None, 40.0)).commit(&mut layer);
    assert_eq!(px(&layer, 41, 41), LINE, "rectangle corner rounded off or cut");
}

#[test]
fn shapes_at_or_past_the_canvas_edge() {
    let p = params(Media::Watercolor, Media::Crayon, 30.0);
    for k in ShapeKind::ALL {
        for (a, b) in [((-50.0, -50.0), (30.0, 30.0)), ((80.0, 80.0), (300.0, 300.0)), ((-500.0, -500.0), (-400.0, -400.0)), ((0.0, 0.0), (100.0, 100.0))] {
            let mut s = pending(k, a, b, p.clone());
            let mut layer = raster::new_pixmap(100, 100);
            let r = s.commit(&mut layer);
            let _ = s.overlays(100, 100);
            if let Some(bb) = ink_bbox(&layer) {
                assert_eq!(r.union(&bb), r, "{k:?} {a:?}-{b:?}");
            }
        }
    }
}

#[test]
fn textured_media_keep_their_colour() {
    for media in [Media::Crayon, Media::Marker, Media::NaturalPencil] {
        let mut layer = raster::new_pixmap(120, 120);
        pending(ShapeKind::Rectangle, (10.0, 10.0), (110.0, 110.0), params(media, media, 20.0)).commit(&mut layer);
        let inside = Rect::new(35, 35, 50, 50);
        let mut n = 0;
        for y in inside.y..inside.bottom() {
            for x in inside.x..inside.right() {
                let c = px(&layer, x, y);
                if c.a >= 96 {
                    assert_rgb_close(c, FILL, 3);
                    n += 1;
                }
            }
        }
        assert!(n > 100, "{media:?} fill barely visible ({n} px)");
    }
}

#[test]
fn editing_a_pending_shape_rerenders() {
    let mut s = pending(ShapeKind::Rectangle, (10.0, 10.0), (50.0, 50.0), params(Media::Solid, Media::Solid, 4.0));
    let colour_at = |s: &mut PendingShape, x: i32, y: i32| {
        let ovs = s.overlays(100, 100);
        let mut acc = raster::new_pixmap(100, 100);
        for o in ovs {
            raster::draw_over(&mut acc, o.pixmap, o.x, o.y, o.opacity);
        }
        px(&acc, x, y)
    };
    assert_eq!(colour_at(&mut s, 30, 30), FILL);
    s.params.fill_color = Rgba::rgb(0, 255, 0);
    assert_eq!(colour_at(&mut s, 30, 30), Rgba::rgb(0, 255, 0), "stale render after colour change");
    s.translate(40.0, 40.0);
    assert_eq!(colour_at(&mut s, 30, 30).a, 0, "stale render after move");
    assert_eq!(colour_at(&mut s, 70, 70), Rgba::rgb(0, 255, 0));
    s.set_box(0.0, 0.0, 20.0, 20.0);
    assert_eq!(s.box_rect(), (0.0, 0.0, 20.0, 20.0));
    assert_eq!(colour_at(&mut s, 10, 10), Rgba::rgb(0, 255, 0));
    s.params.fill = Media::None;
    assert_eq!(colour_at(&mut s, 10, 10).a, 0, "stale render after removing fill");
}
