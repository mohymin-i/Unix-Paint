//! Selections: lossless lift/commit, moving, scaling, transparent selection keying, free-form
//! and inverted masks, clipping at canvas edges.

use super::util::*;
use crate::color::Rgba;
use crate::doc::Document;
use crate::raster::{self, Rect};
use crate::selection::{Selection, apply_mask, clear_region};

fn doc_with(img: tiny_skia::Pixmap) -> Document {
    let mut d = Document::new(img.width(), img.height());
    d.layers[0].pixels = img.into();
    d
}

#[test]
fn lift_and_commit_in_place_is_lossless() {
    // Includes semi-transparent pixels, which a lossy blend would alter.
    let mut img = palette_image(4);
    for (i, p) in img.pixels_mut().iter_mut().enumerate().step_by(7) {
        *p = Rgba { r: 200, g: (i % 256) as u8, b: 10, a: (i % 255) as u8 + 1 }.premul();
    }
    let orig = img.clone();
    let mut d = doc_with(img);
    let mut s = Selection::rect(Rect::new(3, 2, 11, 9));
    s.lift(&mut d);
    assert!(s.is_lifted());
    assert_eq!(px(&d.layers[0].pixels, 5, 5).a, 0, "lifting leaves a hole");
    let r = s.commit(&mut d, None).unwrap();
    assert_eq!(r, Rect::new(3, 2, 11, 9));
    assert_eq!(d.layers[0].pixels.data(), orig.data());
    assert!(!s.is_lifted());
}

#[test]
fn lift_twice_is_a_no_op() {
    let mut d = doc_with(palette_image(2));
    let mut s = Selection::rect(Rect::new(0, 0, 4, 4));
    s.lift(&mut d);
    let content = s.content.clone().unwrap();
    s.lift(&mut d);
    assert_eq!(s.content.as_ref().unwrap().data(), content.data(), "second lift picked up the hole");
}

#[test]
fn moved_selection_lands_at_the_new_place() {
    let mut d = doc_with(palette_image(4));
    let want = raster::copy_rect(&d.layers[0].pixels, Rect::new(4, 0, 4, 4));
    let mut s = Selection::rect(Rect::new(4, 0, 4, 4));
    s.lift(&mut d);
    s.dest = Rect::new(12, 8, 4, 4);
    assert!(s.is_transformed());
    let r = s.commit(&mut d, None).unwrap();
    assert_eq!(r, Rect::new(4, 0, 12, 12), "affected rect covers source and destination");
    assert_eq!(raster::copy_rect(&d.layers[0].pixels, Rect::new(12, 8, 4, 4)).data(), want.data());
    assert_eq!(px(&d.layers[0].pixels, 5, 1).a, 0);
}

#[test]
fn scaled_selection_uses_nearest_neighbour() {
    let mut img = raster::new_pixmap(10, 10);
    img.pixels_mut()[0] = Rgba::rgb(255, 0, 0).premul();
    img.pixels_mut()[1] = Rgba::rgb(0, 255, 0).premul();
    img.pixels_mut()[10] = Rgba::rgb(0, 0, 255).premul();
    img.pixels_mut()[11] = Rgba::WHITE.premul();
    let mut d = doc_with(img);
    let mut s = Selection::rect(Rect::new(0, 0, 2, 2));
    s.lift(&mut d);
    s.dest = Rect::new(4, 4, 4, 4);
    s.commit(&mut d, None);
    let l = &d.layers[0].pixels;
    for (x, y, c) in [(4, 4, Rgba::rgb(255, 0, 0)), (5, 5, Rgba::rgb(255, 0, 0)), (6, 4, Rgba::rgb(0, 255, 0)), (4, 7, Rgba::rgb(0, 0, 255)), (7, 7, Rgba::WHITE)] {
        assert_eq!(px(l, x, y), c, "({x},{y})");
    }
    assert!(l.pixels().iter().all(|p| p.alpha() == 0 || p.alpha() == 255), "scaling blurred the pixels");
}

#[test]
fn overlay_previews_exactly_what_commit_draws() {
    for dest in [Rect::new(3, 3, 6, 6), Rect::new(1, 2, 9, 5), Rect::new(-2, -2, 6, 6)] {
        let mut d = doc_with(palette_image(3));
        let mut s = Selection::rect(Rect::new(0, 0, 6, 6));
        s.lift(&mut d);
        s.dest = dest;
        s.prepare(None);
        let preview = d.composite(d.bounds(), &[s.overlay(None).unwrap()]);
        s.commit(&mut d, None);
        assert_eq!(d.flatten().data(), preview.data(), "dest {dest:?}");
    }
}

#[test]
fn transparent_selection_drops_the_background_colour() {
    let mut img = raster::filled(6, 6, Rgba::WHITE);
    img.pixels_mut()[0] = Rgba::rgb(255, 0, 0).premul();
    let mut d = doc_with(img);
    let mut s = Selection::rect(Rect::new(0, 0, 3, 3));
    s.lift(&mut d);
    s.dest = Rect::new(3, 3, 3, 3);
    // Paint the destination something else so we can see what shows through.
    d.layers[0].pixels_mut().fill_rect(
        tiny_skia::Rect::from_xywh(3.0, 3.0, 3.0, 3.0).unwrap(),
        &{
            let mut p = tiny_skia::Paint::default();
            p.set_color_rgba8(0, 0, 255, 255);
            p
        },
        tiny_skia::Transform::identity(),
        None,
    );
    let key = Some(Rgba::WHITE);
    s.prepare(key);
    assert_eq!(px(s.display_pixels(key).unwrap(), 1, 1).a, 0, "keyed preview");
    assert_eq!(px(s.display_pixels(None).unwrap(), 1, 1), Rgba::WHITE, "unkeyed preview");
    s.commit(&mut d, key);
    let l = &d.layers[0].pixels;
    assert_eq!(px(l, 3, 3), Rgba::rgb(255, 0, 0), "non-key pixel lands");
    assert_eq!(px(l, 4, 4), Rgba::rgb(0, 0, 255), "key pixel is see-through");
}

#[test]
fn changing_the_transparent_key_refreshes_the_cache() {
    let mut img = raster::filled(4, 1, Rgba::WHITE);
    img.pixels_mut()[1] = Rgba::BLACK.premul();
    let mut s = Selection::floating(img, 0, 0);
    s.prepare(Some(Rgba::WHITE));
    let v = s.version;
    assert_eq!(px(s.display_pixels(Some(Rgba::WHITE)).unwrap(), 0, 0).a, 0);
    s.prepare(Some(Rgba::BLACK));
    assert!(s.version > v, "version not bumped");
    let p = s.display_pixels(Some(Rgba::BLACK)).unwrap();
    assert_eq!(px(p, 0, 0), Rgba::WHITE);
    assert_eq!(px(p, 1, 0).a, 0);
}

#[test]
fn selection_partly_off_canvas() {
    let mut d = doc_with(raster::filled(10, 10, Rgba::BLACK));
    let mut s = Selection::rect(Rect::new(-5, -5, 10, 10));
    s.lift(&mut d);
    assert_eq!(px(&d.layers[0].pixels, 4, 4).a, 0);
    assert_eq!(px(&d.layers[0].pixels, 5, 5), Rgba::BLACK);
    // Move by (+7, +7): the black quarter lands on (7..10), the off-canvas (transparent)
    // part lands on the hole and leaves it a hole.
    s.dest = Rect::new(2, 2, 10, 10);
    s.commit(&mut d, None);
    let l = &d.layers[0].pixels;
    assert_eq!(px(l, 3, 3).a, 0, "the off-canvas part of the selection is transparent");
    assert_eq!(px(l, 8, 8), Rgba::BLACK);
    assert_eq!(ink(l), 75);
    // Entirely outside: nothing changes, nothing panics.
    let mut d = doc_with(raster::filled(10, 10, Rgba::BLACK));
    let mut s = Selection::rect(Rect::new(50, 50, 5, 5));
    s.lift(&mut d);
    s.commit(&mut d, None);
    assert_eq!(ink(&d.layers[0].pixels), 100);
}

#[test]
fn free_form_selection_masks_and_clears_only_inside() {
    let mut d = doc_with(raster::filled(30, 30, Rgba::BLACK));
    // A diamond in the middle.
    let pts = [(15.0, 5.0), (25.0, 15.0), (15.0, 25.0), (5.0, 15.0)];
    let mut s = Selection::free_form(&pts, d.bounds()).unwrap();
    s.lift(&mut d);
    let l = &d.layers[0].pixels;
    assert_eq!(px(l, 15, 15).a, 0, "inside lifted");
    assert_eq!(px(l, 6, 6), Rgba::BLACK, "corner of the bounding box stays");
    let c = s.content.as_ref().unwrap();
    assert_eq!(px(c, 0, 0).a, 0, "lifted content is masked");
    // Too few points, or entirely off the canvas: no selection.
    assert!(Selection::free_form(&[(1.0, 1.0), (5.0, 5.0)], d.bounds()).is_none());
    assert!(Selection::free_form(&[(100.0, 100.0), (120.0, 100.0), (110.0, 120.0)], d.bounds()).is_none());
}

#[test]
fn inverted_selection_covers_everything_else() {
    let s = Selection::rect(Rect::new(2, 3, 4, 2));
    let inv = s.inverted(10, 8).unwrap();
    assert_eq!(inv.src, Rect::new(0, 0, 10, 8));
    let m = inv.mask.as_ref().unwrap();
    for y in 0..8 {
        for x in 0..10 {
            let inside = Rect::new(2, 3, 4, 2).contains(x, y);
            assert_eq!(m.data()[(y * 10 + x) as usize] == 0, inside, "({x},{y})");
        }
    }
    // Deleting the inverted selection keeps exactly the original rectangle.
    let mut d = doc_with(raster::filled(10, 8, Rgba::BLACK));
    clear_region(d.layers[0].pixels_mut(), inv.src, inv.mask.as_ref());
    assert_eq!(ink(&d.layers[0].pixels), 8);
    // A selection reaching past the canvas inverts without panicking.
    let edge = Selection::rect(Rect::new(-3, 6, 20, 20)).inverted(10, 8).unwrap();
    assert_eq!(edge.mask.as_ref().unwrap().data().iter().filter(|&&a| a == 0).count(), 20);
}

#[test]
fn inverting_a_moved_free_form_selection_follows_it() {
    let pts = [(0.0, 0.0), (9.0, 0.0), (0.0, 9.0)];
    let mut s = Selection::free_form(&pts, Rect::new(0, 0, 40, 40)).unwrap();
    s.dest = Rect::new(20, 20, s.src.w, s.src.h);
    let inv = s.inverted(40, 40).unwrap();
    let m = inv.mask.as_ref().unwrap();
    assert_eq!(m.data()[21 * 40 + 21], 0, "moved shape is excluded");
    assert_eq!(m.data()[40 + 1], 255, "old place is included");
}

#[test]
fn apply_mask_scales_partial_coverage() {
    let mut p = raster::filled(3, 1, Rgba::WHITE);
    let mut m = tiny_skia::Mask::new(3, 1).unwrap();
    m.data_mut().copy_from_slice(&[0, 128, 255]);
    apply_mask(&mut p, &m);
    assert_eq!(px(&p, 0, 0).a, 0);
    assert!((127..=129).contains(&px(&p, 1, 0).a));
    assert_eq!(px(&p, 1, 0).r, 255, "colour unchanged after demultiply");
    assert_eq!(px(&p, 2, 0), Rgba::WHITE);
}

#[test]
fn extract_does_not_modify_the_layer() {
    let d = doc_with(palette_image(2));
    let before = d.layers[0].pixels.data().to_vec();
    let s = Selection::rect(Rect::new(1, 1, 5, 5));
    let c = s.extract(&d.layers[0].pixels);
    assert_eq!((c.width(), c.height()), (5, 5));
    assert_eq!(d.layers[0].pixels.data(), &before[..]);
}

#[test]
fn outline_follows_moves_and_scaling() {
    let mut s = Selection::rect(Rect::new(10, 10, 4, 2));
    assert_eq!(s.outline_doc(), vec![vec![(10.0, 10.0), (14.0, 10.0), (14.0, 12.0), (10.0, 12.0)]]);
    s.dest = Rect::new(0, 0, 8, 4);
    assert_eq!(s.outline_doc(), vec![vec![(0.0, 0.0), (8.0, 0.0), (8.0, 4.0), (0.0, 4.0)]]);
    assert!(Selection::rect(Rect::new(0, 0, 0, 0)).outline_doc().is_empty());
}

#[test]
fn map_content_flip_keeps_odd_sized_selection_in_place() {
    let mut d = doc_with(palette_image(3));
    let mut s = Selection::rect(Rect::new(1, 1, 7, 5));
    s.lift(&mut d);
    let before = s.content.clone().unwrap();
    s.map_content(raster::flip_h);
    assert_eq!(s.dest, Rect::new(1, 1, 7, 5));
    assert_eq!(s.content.as_ref().unwrap().data(), raster::flip_h(&before).data());
    // Odd → even rotate stays centred within a pixel.
    s.map_content(|p| raster::rotate_quarter(p, 1));
    assert_eq!((s.dest.w, s.dest.h), (5, 7));
    assert_eq!(s.dest.x, 2);
    assert_eq!(s.dest.y, 0);
}
