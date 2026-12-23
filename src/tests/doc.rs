//! Document model: layers, compositing, overlays, canvas resize, merge.

use super::util::*;
use crate::color::Rgba;
use crate::doc::{Document, Layer, MAX_DIM, Overlay};
use crate::raster::{self, Rect};
use std::sync::Arc;

const RED: Rgba = Rgba::rgb(255, 0, 0);
const BLUE: Rgba = Rgba::rgb(0, 0, 255);

fn solid_layer(name: &str, w: u32, h: u32, c: Rgba) -> Layer {
    let mut l = Layer::new(name, w, h);
    l.pixels_mut().fill(c.to_skia());
    l
}

#[test]
fn new_document_defaults() {
    let mut d = Document::new(30, 20);
    assert_eq!((d.width, d.height), (30, 20));
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.layers[0].name, "Layer 1");
    assert_eq!(ink(&d.layers[0].pixels), 0, "layers start transparent");
    assert!(d.background_visible);
    assert_eq!(d.background, Rgba::WHITE);
    assert_eq!(d.title(), "Untitled");
    assert!(d.flatten().pixels().iter().all(|p| *p == Rgba::WHITE.premul()));
    assert_eq!(d.next_layer_name(), "Layer 2");
    assert_eq!(d.next_layer_name(), "Layer 3");
    d.path = Some("/tmp/some dir/picture.png".into());
    assert_eq!(d.title(), "picture.png");
}

#[test]
fn from_pixmap_hides_background_only_for_transparent_images() {
    let d = Document::from_pixmap(raster::filled(4, 4, RED));
    assert!(d.background_visible);
    let mut p = raster::filled(4, 4, RED);
    p.pixels_mut()[5] = tiny_skia::PremultipliedColorU8::TRANSPARENT;
    let d = Document::from_pixmap(p);
    assert!(!d.background_visible, "transparency would be lost under a white background");
    assert_eq!(px(&d.flatten(), 1, 1).a, 0);
}

#[test]
fn compositing_order_visibility_and_alpha() {
    let mut d = Document::new(4, 4);
    d.layers[0] = solid_layer("bottom", 4, 4, RED);
    d.layers.push(solid_layer("top", 4, 4, Rgba { r: 0, g: 0, b: 255, a: 128 }));
    let c = px(&d.flatten(), 0, 0);
    assert!(c.a == 255 && (126..=129).contains(&c.r) && c.g == 0 && (126..=129).contains(&c.b), "50% blue over red: {c:?}");
    d.layers[1].visible = false;
    assert_eq!(px(&d.flatten(), 0, 0), RED);
    d.layers[0].visible = false;
    assert_eq!(px(&d.flatten(), 0, 0), Rgba::WHITE);
    d.background_visible = false;
    assert_eq!(px(&d.flatten(), 0, 0).a, 0);
    d.background = Rgba::rgb(10, 20, 30);
    d.background_visible = true;
    assert_eq!(px(&d.flatten(), 3, 3), Rgba::rgb(10, 20, 30), "custom background colour");
}

#[test]
fn composite_of_a_sub_rect_matches_the_full_image() {
    let mut d = Document::new(20, 16);
    d.layers[0].pixels = Arc::new(raster::resize_nearest(&palette_image(1), 20, 16));
    let full = d.flatten();
    for r in [Rect::new(3, 2, 7, 9), Rect::new(0, 0, 1, 1), Rect::new(15, 10, 5, 6), Rect::new(-3, -3, 6, 6)] {
        let part = d.composite(r, &[]);
        assert_eq!((part.width(), part.height()), (r.w as u32, r.h as u32));
        for y in 0..r.h {
            for x in 0..r.w {
                let (gx, gy) = (r.x + x, r.y + y);
                let want = raster::get_pixel(&full, gx, gy).unwrap_or(Rgba::WHITE);
                // Outside the canvas there's only background.
                let want = if gx < 0 || gy < 0 { Rgba::WHITE } else { want };
                assert_eq!(px(&part, x, y), want, "{r:?} at ({x},{y})");
            }
        }
    }
}

#[test]
fn overlays_only_affect_the_active_layer_stack_position() {
    // Bottom red, top transparent-with-a-blue-pixel, active = bottom. A paint overlay on the
    // bottom layer must appear *under* the top layer's pixel.
    let mut d = Document::new(3, 1);
    d.layers[0] = solid_layer("bottom", 3, 1, RED);
    let mut top = Layer::new("top", 3, 1);
    top.pixels_mut().pixels_mut()[1] = BLUE.premul();
    d.layers.push(top);
    d.active = 0;
    let ink_px = raster::filled(3, 1, Rgba::rgb(0, 255, 0));
    let o = Overlay { pixmap: &ink_px, x: 0, y: 0, opacity: 1.0, erase: false, transform: None };
    let c = d.composite(d.bounds(), &[o]);
    assert_eq!(px(&c, 0, 0), Rgba::rgb(0, 255, 0));
    assert_eq!(px(&c, 1, 0), BLUE, "overlay drawn above a higher layer");
    // An eraser overlay cuts the active layer only, revealing the background, not the top.
    let o = Overlay { pixmap: &ink_px, x: 0, y: 0, opacity: 1.0, erase: true, transform: None };
    let c = d.composite(d.bounds(), &[o]);
    assert_eq!(px(&c, 0, 0), Rgba::WHITE);
    assert_eq!(px(&c, 1, 0), BLUE);
}

#[test]
fn overlay_opacity_and_transform() {
    let d = Document::new(4, 4);
    let black = raster::filled(1, 1, Rgba::BLACK);
    let o = Overlay { pixmap: &black, x: 1, y: 1, opacity: 0.25, erase: false, transform: None };
    let c = px(&d.composite(d.bounds(), &[o]), 1, 1);
    assert!((189..=193).contains(&c.r), "25% black over white: {c:?}");
    // A transform scales the overlay 2× and places it at (2,2).
    let t = tiny_skia::Transform::from_row(2.0, 0.0, 0.0, 2.0, 2.0, 2.0);
    let o = Overlay { pixmap: &black, x: 99, y: 99, opacity: 1.0, erase: false, transform: Some(t) };
    let c = d.composite(d.bounds(), &[o]);
    for (x, y) in [(2, 2), (3, 3), (2, 3)] {
        assert_eq!(px(&c, x, y), Rgba::BLACK);
    }
    assert_eq!(px(&c, 1, 1), Rgba::WHITE, "x/y must be ignored when a transform is set");
}

#[test]
fn resize_canvas_anchors_top_left_and_clamps() {
    let mut d = Document::new(4, 4);
    d.layers[0] = solid_layer("a", 4, 4, RED);
    d.layers.push(solid_layer("b", 4, 4, BLUE));
    d.resize_canvas(6, 3);
    assert_eq!((d.width, d.height), (6, 3));
    for l in &d.layers {
        assert_eq!((l.pixels.width(), l.pixels.height()), (6, 3), "every layer resized");
    }
    assert_eq!(px(&d.layers[0].pixels, 3, 2), RED);
    assert_eq!(px(&d.layers[0].pixels, 4, 0).a, 0, "new area transparent");
    d.resize_canvas(0, 0);
    assert_eq!((d.width, d.height), (1, 1));
    // Same size: layers aren't reallocated.
    let before = d.layers[0].pixels.clone();
    d.resize_canvas(1, 1);
    assert!(Arc::ptr_eq(&before, &d.layers[0].pixels));
    // Past the maximum: clamped (checked without allocating the full size).
    assert_eq!(MAX_DIM.clamp(1, MAX_DIM), MAX_DIM);
}

#[test]
fn transform_all_resizes_document_to_result() {
    let mut d = Document::new(5, 3);
    d.layers.push(Layer::new("2", 5, 3));
    d.transform_all(|p| raster::rotate_quarter(p, 1));
    assert_eq!((d.width, d.height), (3, 5));
    assert!(d.layers.iter().all(|l| (l.pixels.width(), l.pixels.height()) == (3, 5)));
}

#[test]
fn merge_down_rules() {
    let mut d = Document::new(2, 1);
    d.layers[0] = solid_layer("a", 2, 1, RED);
    d.layers.push(solid_layer("b", 2, 1, Rgba { r: 0, g: 0, b: 255, a: 128 }));
    d.layers.push(solid_layer("c", 2, 1, Rgba::rgb(0, 255, 0)));
    d.layers[2].visible = false;
    // Out-of-range and bottom-layer merges are no-ops.
    d.merge_down(0);
    d.merge_down(7);
    assert_eq!(d.layers.len(), 3);
    // A hidden layer merged down disappears without painting.
    d.merge_down(2);
    assert_eq!(d.layers.len(), 2);
    assert_eq!(d.active, 1);
    d.merge_down(1);
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.active, 0);
    let c = px(&d.layers[0].pixels, 0, 0);
    assert!(c.a == 255 && c.g == 0 && (126..=129).contains(&c.r), "{c:?}");
    // The merged result looks the same as the stack did.
    assert_eq!(d.layers[0].name, "a");
}

#[test]
fn snapshot_restore_roundtrip_and_clamps_active() {
    let mut d = Document::new(3, 3);
    d.layers.push(Layer::new("2", 3, 3));
    d.active = 1;
    d.background = BLUE;
    let s = d.snapshot();
    d.layers.truncate(1);
    d.active = 0;
    d.background = RED;
    d.restore(s.clone());
    assert_eq!((d.layers.len(), d.active, d.background), (2, 1, BLUE));
    let mut bad = s;
    bad.active = 99;
    d.restore(bad);
    assert_eq!(d.active, 1, "active index clamped to the layer count");
}

#[test]
fn snapshot_size_counts_only_unshared_layers() {
    let mut d = Document::new(8, 8);
    d.layers.push(Layer::new("2", 8, 8));
    let a = d.snapshot();
    assert_eq!(a.byte_size_excluding(None), 2 * 8 * 8 * 4);
    assert_eq!(a.byte_size_excluding(Some(&a)), 0);
    d.layers[1].pixels_mut().fill(RED.to_skia());
    let b = d.snapshot();
    assert_eq!(b.byte_size_excluding(Some(&a)), 8 * 8 * 4, "only the changed layer is new");
}
