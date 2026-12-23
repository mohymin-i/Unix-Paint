//! Undo/redo: ordering, redo invalidation, dirty tracking, selections, structural edits.

use super::util::*;
use crate::color::Rgba;
use crate::doc::{Document, Layer};
use crate::history::{History, MAX_STEPS};
use crate::raster::{self, Rect};
use crate::selection::Selection;

fn paint(h: &mut History, d: &mut Document, x: i32, y: i32, c: Rgba, label: &str) {
    h.begin_patch(d);
    let w = d.width as i32;
    d.active_pixels_mut().pixels_mut()[(y * w + x) as usize] = c.premul();
    h.end_patch(d, label, Rect::new(x, y, 1, 1));
}

#[test]
fn undo_redo_is_lifo_with_labels() {
    let mut d = Document::new(4, 4);
    let mut h = History::default();
    assert!(!h.can_undo() && !h.can_redo());
    paint(&mut h, &mut d, 0, 0, Rgba::BLACK, "one");
    paint(&mut h, &mut d, 1, 0, Rgba::BLACK, "two");
    paint(&mut h, &mut d, 0, 0, Rgba::rgb(255, 0, 0), "three");
    assert_eq!(h.undo_label(), Some("three"));
    assert_eq!(h.undo(&mut d).as_deref(), Some("three"));
    assert_eq!(px(&d.layers[0].pixels, 0, 0), Rgba::BLACK, "restored the overwritten pixel");
    assert_eq!(h.redo_label(), Some("three"));
    assert_eq!(h.undo(&mut d).as_deref(), Some("two"));
    assert_eq!(h.undo(&mut d).as_deref(), Some("one"));
    assert_eq!(h.undo(&mut d), None);
    assert_eq!(ink(&d.layers[0].pixels), 0);
    for want in ["one", "two", "three"] {
        assert_eq!(h.redo(&mut d).as_deref(), Some(want));
    }
    assert_eq!(h.redo(&mut d), None);
    assert_eq!(px(&d.layers[0].pixels, 0, 0), Rgba::rgb(255, 0, 0));
}

#[test]
fn a_new_edit_clears_redo() {
    let mut d = Document::new(4, 4);
    let mut h = History::default();
    paint(&mut h, &mut d, 0, 0, Rgba::BLACK, "a");
    h.undo(&mut d);
    assert!(h.can_redo());
    paint(&mut h, &mut d, 1, 1, Rgba::BLACK, "b");
    assert!(!h.can_redo());
}

#[test]
fn edits_that_change_nothing_are_not_recorded() {
    let mut d = Document::new(4, 4);
    let mut h = History::default();
    // Never started.
    h.end_patch(&d, "x", d.bounds());
    // Started, but the write put back the same value.
    h.begin_patch(&d);
    d.active_pixels_mut().pixels_mut()[0] = tiny_skia::PremultipliedColorU8::TRANSPARENT;
    h.end_patch(&d, "x", d.bounds());
    // Changed, but outside the recorded rectangle / an empty rectangle.
    paint(&mut h, &mut d, 0, 0, Rgba::BLACK, "seed");
    h.begin_patch(&d);
    h.end_patch(&d, "x", Rect::new(0, 0, 0, 0));
    // Cancelled.
    h.begin_patch(&d);
    h.cancel_patch();
    h.end_patch(&d, "x", d.bounds());
    assert_eq!(h.undo_label(), Some("seed"));
    h.undo(&mut d);
    assert!(!h.can_undo());
}

#[test]
fn dirty_tracking() {
    let mut d = Document::new(4, 4);
    let mut h = History::default();
    assert!(!h.is_dirty());
    paint(&mut h, &mut d, 0, 0, Rgba::BLACK, "a");
    assert!(h.is_dirty());
    h.mark_saved();
    assert!(!h.is_dirty());
    h.undo(&mut d);
    assert!(h.is_dirty(), "undo after saving makes the document differ from the file");
    h.mark_dirty();
    assert!(h.is_dirty());
    h.clear();
    assert!(!h.is_dirty() && !h.can_undo() && !h.can_redo());
}

#[test]
fn structural_undo_restores_layers_size_and_background() {
    let mut d = Document::new(10, 6);
    let mut h = History::default();
    paint(&mut h, &mut d, 2, 2, Rgba::BLACK, "dot");
    h.doc_edit(&mut d, "Insert layer", |d| {
        d.layers.push(Layer::new("2", 10, 6));
        d.active = 1;
    });
    h.doc_edit(&mut d, "Resize", |d| d.resize_canvas(20, 3));
    h.doc_edit(&mut d, "Background", |d| d.background_visible = false);
    paint(&mut h, &mut d, 15, 1, Rgba::rgb(0, 0, 255), "dot on layer 2");
    assert_eq!((d.width, d.height, d.layers.len()), (20, 3, 2));
    for _ in 0..4 {
        h.undo(&mut d);
    }
    assert_eq!((d.width, d.height, d.layers.len(), d.active), (10, 6, 1, 0));
    assert!(d.background_visible);
    assert_eq!(px(&d.layers[0].pixels, 2, 2), Rgba::BLACK, "earlier pixel edit survived");
    for _ in 0..4 {
        h.redo(&mut d);
    }
    assert_eq!((d.width, d.height, d.layers.len(), d.active), (20, 3, 2, 1));
    assert_eq!(px(&d.layers[1].pixels, 15, 1), Rgba::rgb(0, 0, 255));
    assert!(!d.background_visible);
}

#[test]
fn patch_undo_after_rotate_and_back() {
    // Pixel patch → rotate → undo both: the patch is applied to the right-sized layer.
    let mut d = Document::new(6, 4);
    let mut h = History::default();
    paint(&mut h, &mut d, 5, 3, Rgba::BLACK, "dot");
    h.doc_edit(&mut d, "Rotate", |d| d.transform_all(|p| raster::rotate_quarter(p, 1)));
    assert_eq!(px(&d.layers[0].pixels, 0, 5), Rgba::BLACK);
    h.undo(&mut d);
    h.undo(&mut d);
    assert_eq!((d.width, d.height), (6, 4));
    assert_eq!(ink(&d.layers[0].pixels), 0);
}

#[test]
fn moving_a_selection_is_one_undo_step() {
    let mut d = Document::new(10, 10);
    d.layers[0].pixels_mut().fill(Rgba::BLACK.to_skia());
    let orig = d.layers[0].pixels.data().to_vec();
    let mut h = History::default();
    h.begin_selection(&d);
    let mut s = Selection::rect(Rect::new(0, 0, 3, 3));
    s.lift(&mut d);
    // A brush stroke while the selection floats elsewhere uses the ordinary slot.
    paint(&mut h, &mut d, 9, 9, Rgba::rgb(255, 0, 0), "Brush");
    s.dest = Rect::new(5, 5, 3, 3);
    s.commit(&mut d, None);
    h.end_selection(&d, "Move selection");
    assert_eq!(h.undo_label(), Some("Move selection"));
    h.undo(&mut d);
    // Selection undo restores the layer as it was before the lift (which predates the stroke).
    assert_eq!(d.layers[0].pixels.data(), &orig[..]);
    h.undo(&mut d);
    assert!(!h.can_undo());
}

#[test]
fn history_is_capped() {
    let mut d = Document::new(2, 2);
    let mut h = History::default();
    for i in 0..(MAX_STEPS + 15) {
        paint(&mut h, &mut d, 0, 0, Rgba::rgb(i as u8, 1, 1), "x");
    }
    let mut n = 0;
    while h.undo(&mut d).is_some() {
        n += 1;
    }
    assert_eq!(n, MAX_STEPS);
    // The oldest surviving state is step 15's "before".
    assert_eq!(px(&d.layers[0].pixels, 0, 0), Rgba::rgb(14, 1, 1));
}

#[test]
fn patch_for_a_layer_that_no_longer_exists_is_ignored() {
    let mut d = Document::new(4, 4);
    d.layers.push(Layer::new("2", 4, 4));
    d.active = 1;
    let mut h = History::default();
    h.begin_patch(&d);
    d.layers.truncate(1);
    d.active = 0;
    h.end_patch(&d, "x", d.bounds());
    assert!(!h.can_undo());
}
