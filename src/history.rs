//! Linear undo/redo. Pixel edits store one patch of the pixels that changed (whichever state
//! isn't in the document: the old pixels while undoable, the new ones once undone); structural
//! edits (resize, rotate, layer ops) store whole-document snapshots that share unchanged layers.

use crate::doc::{DocState, Document};
use crate::raster::{self, Rect};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// Windows Paint keeps 50 undo levels.
pub const MAX_STEPS: usize = 50;
const MAX_BYTES: usize = 1536 * 1024 * 1024;

enum Change {
    /// `pixels` hold the state of the rectangle at (x, y) that the document doesn't have now.
    Patch { layer: usize, x: i32, y: i32, pixels: Pixmap },
    Doc { before: Box<DocState>, after: Box<DocState> },
}

struct Step {
    /// Unique per step, so the saved state can be recognised after undo/redo.
    id: u64,
    label: String,
    change: Change,
    /// What the step was made from, for steps that can be reopened for editing (the text box
    /// behind "Draw text").
    tag: Option<Box<dyn std::any::Any>>,
}

impl Step {
    fn bytes(&self) -> usize {
        match &self.change {
            Change::Patch { pixels, .. } => pixels.data().len(),
            Change::Doc { before, after } => before.byte_size_excluding(None) + after.byte_size_excluding(Some(before)),
        }
    }
}

pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Incremented on every change (caches such as thumbnails compare against it).
    pub generation: u64,
    /// The step on top of the undo stack when the document was last saved (`Some(None)`: the
    /// stack was empty). `None` once that state can no longer be reached by undo or redo.
    saved: Option<Option<u64>>,
    next_id: u64,
    /// Label of the last `doc_edit_merging` step, while it may still absorb the next one.
    merge_label: Option<String>,
    /// What the last undo or redo changed: a rectangle of pixels, or `None` for anything
    /// structural (so the whole canvas needs redrawing).
    pub last_rect: Option<Rect>,
    pending_doc: Option<Box<DocState>>,
    /// Separate slot for a lifted (floating) selection, which can outlive other edits.
    pending_sel: Option<(usize, Arc<Pixmap>)>,
}

impl Default for History {
    fn default() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            generation: 0,
            saved: Some(None),
            next_id: 1,
            merge_label: None,
            last_rect: None,
            pending_doc: None,
            pending_sel: None,
        }
    }
}

impl History {
    pub fn clear(&mut self) {
        let generation = self.generation + 1;
        *self = History { generation, ..History::default() };
    }

    fn top(&self) -> Option<u64> {
        self.undo.last().map(|s| s.id)
    }

    /// Whether the document differs from what was last saved (or opened). Undoing back to the
    /// saved state makes it clean again.
    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.top())
    }

    /// The document holds changes no file has (it was recovered after a crash).
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.top());
        self.merge_label = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// Make an undoable pixel edit of the active layer that stays within `rect`: only that
    /// rectangle is copied first (never the whole layer), and only the pixels that really changed
    /// are kept. Returns whether anything changed (and a step was recorded).
    pub fn edit_rect(&mut self, doc: &mut Document, label: &str, rect: Rect, f: impl FnOnce(&mut Pixmap)) -> bool {
        let rect = rect.clamp_to(doc.width, doc.height);
        if rect.is_empty() {
            return false;
        }
        let layer = doc.active;
        let before = raster::copy_rect(&doc.layers[layer].pixels, rect);
        f(doc.active_pixels_mut());
        self.record_patch(doc, label, layer, rect, &before)
    }

    /// Record that `rect` of `layer` used to hold `before` (rect-sized), keeping only the part
    /// that differs from the document now.
    fn record_patch(&mut self, doc: &Document, label: &str, layer: usize, rect: Rect, before: &Pixmap) -> bool {
        let after = raster::copy_rect(&doc.layers[layer].pixels, rect);
        let Some(local) = changed_bounds(before, &after, Rect::new(0, 0, rect.w, rect.h)) else { return false };
        let pixels = raster::copy_rect(before, local);
        let (x, y) = (rect.x + local.x, rect.y + local.y);
        self.push(Step { id: 0, label: label.into(), change: Change::Patch { layer, x, y, pixels }, tag: None }, doc);
        true
    }

    /// Attach what the latest step was made from (see `Step::tag`).
    pub fn tag_last(&mut self, tag: Box<dyn std::any::Any>) {
        if let Some(s) = self.undo.last_mut() {
            s.tag = Some(tag);
        }
    }

    /// The tag of the step the next redo would apply (the one just undone).
    pub fn redo_tag<T: 'static>(&self) -> Option<&T> {
        self.redo.last()?.tag.as_ref()?.downcast_ref::<T>()
    }

    /// Start a selection move or paste, whose final extent isn't known until it lands. The layer
    /// is shared, not copied: the copy happens when (and only if) the layer is written to.
    pub fn begin_selection(&mut self, doc: &Document) {
        self.pending_sel = Some((doc.active, doc.active_layer().pixels.clone()));
    }

    pub fn end_selection(&mut self, doc: &Document, label: &str) {
        let Some((layer, full_before)) = self.pending_sel.take() else { return };
        if layer >= doc.layers.len() || Arc::ptr_eq(&full_before, &doc.layers[layer].pixels) {
            return;
        }
        let now = &doc.layers[layer].pixels;
        if (full_before.width(), full_before.height()) != (now.width(), now.height()) {
            return;
        }
        // Keep only the pixels that really changed.
        let Some(rect) = changed_bounds(&full_before, now, doc.bounds()) else { return };
        let pixels = raster::copy_rect(&full_before, rect);
        self.push(Step { id: 0, label: label.into(), change: Change::Patch { layer, x: rect.x, y: rect.y, pixels }, tag: None }, doc);
    }

    pub fn begin_doc(&mut self, doc: &Document) {
        self.pending_doc = Some(Box::new(doc.snapshot()));
    }

    pub fn end_doc(&mut self, doc: &Document, label: &str) {
        if let Some(before) = self.pending_doc.take() {
            self.push(Step { id: 0, label: label.into(), change: Change::Doc { before, after: Box::new(doc.snapshot()) }, tag: None }, doc);
        }
    }

    /// Convenience: run a structural edit and record it.
    pub fn doc_edit(&mut self, doc: &mut Document, label: &str, f: impl FnOnce(&mut Document)) {
        self.begin_doc(doc);
        f(doc);
        self.end_doc(doc, label);
    }

    /// Like `doc_edit`, but a run of calls with the same label and nothing in between (dragging
    /// through a colour picker) becomes a single undo step.
    pub fn doc_edit_merging(&mut self, doc: &mut Document, label: &str, f: impl FnOnce(&mut Document)) {
        let top_is_mergeable = self.merge_label.as_deref() == Some(label)
            && self.saved != Some(self.top())
            && matches!(self.undo.last(), Some(Step { change: Change::Doc { .. }, label: l, .. }) if l == label);
        if top_is_mergeable {
            f(doc);
            if let Some(Step { change: Change::Doc { after, .. }, .. }) = self.undo.last_mut() {
                **after = doc.snapshot();
            }
            self.generation += 1;
        } else {
            self.doc_edit(doc, label, f);
            self.merge_label = Some(label.to_string());
        }
    }

    fn push(&mut self, mut s: Step, doc: &Document) {
        // The saved state is lost for good if it was only reachable by redo.
        if let Some(Some(id)) = self.saved {
            if self.redo.iter().any(|r| r.id == id) {
                self.saved = None;
            }
        }
        self.redo.clear();
        s.id = self.next_id;
        self.next_id += 1;
        self.undo.push(s);
        self.generation += 1;
        self.merge_label = None;
        while self.undo.len() > MAX_STEPS {
            self.drop_oldest();
        }
        while self.undo.len() > 1 && self.retained_bytes(doc) > MAX_BYTES {
            self.drop_oldest();
        }
    }

    /// Forget the oldest step. The state before it can no longer be reached by undoing.
    fn drop_oldest(&mut self) {
        let s = self.undo.remove(0);
        match self.saved {
            Some(None) => self.saved = None,
            Some(Some(id)) if id == s.id => self.saved = Some(None),
            _ => {}
        }
    }

    /// Memory the undo stack keeps alive beyond the live document. Snapshot layers are counted
    /// once however many snapshots share them, and not at all while the document still uses them.
    fn retained_bytes(&self, doc: &Document) -> usize {
        let mut seen: Vec<*const Pixmap> = doc.layers.iter().map(|l| Arc::as_ptr(&l.pixels)).collect();
        let mut total = 0;
        for s in &self.undo {
            match &s.change {
                Change::Patch { .. } => total += s.bytes(),
                Change::Doc { before, after } => {
                    for l in before.layers.iter().chain(after.layers.iter()) {
                        let ptr = Arc::as_ptr(&l.pixels);
                        if !seen.contains(&ptr) {
                            seen.push(ptr);
                            total += l.pixels.data().len();
                        }
                    }
                }
            }
        }
        total
    }

    pub fn undo(&mut self, doc: &mut Document) -> Option<String> {
        let mut s = self.undo.pop()?;
        self.last_rect = apply(doc, &mut s.change, true);
        let label = s.label.clone();
        self.redo.push(s);
        self.generation += 1;
        self.merge_label = None;
        Some(label)
    }

    pub fn redo(&mut self, doc: &mut Document) -> Option<String> {
        let mut s = self.redo.pop()?;
        self.last_rect = apply(doc, &mut s.change, false);
        let label = s.label.clone();
        self.undo.push(s);
        self.generation += 1;
        self.merge_label = None;
        Some(label)
    }
}

/// Bounding box of the pixels that differ between `a` and `b` inside `r` (same-sized pixmaps).
fn changed_bounds(a: &Pixmap, b: &Pixmap, r: Rect) -> Option<Rect> {
    if (a.width(), a.height()) != (b.width(), b.height()) {
        return Some(r);
    }
    let w = a.width() as usize;
    let (pa, pb) = (a.pixels(), b.pixels());
    let (x0, x1) = (r.x as usize, r.right() as usize);
    let row = |y: i32| {
        let o = y as usize * w;
        (&pa[o + x0..o + x1], &pb[o + x0..o + x1])
    };
    let top = (r.y..r.bottom()).find(|&y| { let (ra, rb) = row(y); ra != rb })?;
    let bottom = (top..r.bottom()).rev().find(|&y| { let (ra, rb) = row(y); ra != rb })?;
    let (mut left, mut right) = (x1, x0);
    for y in top..=bottom {
        let (ra, rb) = row(y);
        if let Some(i) = ra.iter().zip(rb).position(|(p, q)| p != q) {
            left = left.min(x0 + i);
            let j = ra.iter().zip(rb).rposition(|(p, q)| p != q).unwrap_or(i);
            right = right.max(x0 + j + 1);
        }
    }
    Some(Rect::new(left as i32, top, (right - left) as i32, bottom - top + 1))
}

/// Returns the rectangle changed, or `None` when the change was structural.
fn apply(doc: &mut Document, c: &mut Change, undo: bool) -> Option<Rect> {
    match c {
        Change::Patch { layer, x, y, pixels } => {
            // Swap: the document gets the stored pixels and the patch keeps what was there.
            let r = Rect::new(*x, *y, pixels.width() as i32, pixels.height() as i32);
            if let Some(l) = doc.layers.get_mut(*layer) {
                let current = raster::copy_rect(&l.pixels, r);
                raster::put_rect(l.pixels_mut(), pixels, *x, *y);
                *pixels = current;
            }
            Some(r)
        }
        Change::Doc { before, after } => {
            doc.restore(if undo { (**before).clone() } else { (**after).clone() });
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;

    #[test]
    fn patches_shrink_to_the_changed_pixels() {
        let mut d = Document::new(100, 80);
        let mut h = History::default();
        h.begin_selection(&d);
        d.layers[0].pixels_mut().pixels_mut()[10 * 100 + 20] = Rgba::rgb(1, 2, 3).premul();
        d.layers[0].pixels_mut().pixels_mut()[30 * 100 + 50] = Rgba::rgb(1, 2, 3).premul();
        h.end_selection(&d, "Move selection");
        // Two changed pixels, at (20,10) and (50,30): a 31 x 21 patch, not the whole layer.
        assert_eq!(h.undo.last().unwrap().bytes(), 31 * 21 * 4);
        h.undo(&mut d);
        assert!(d.layers[0].pixels.pixels().iter().all(|p| p.alpha() == 0));
        h.redo(&mut d);
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 50, 30), Some(Rgba::rgb(1, 2, 3)));
    }

    #[test]
    fn patch_undo_redo() {
        let mut d = Document::new(10, 10);
        let mut h = History::default();
        h.edit_rect(&mut d, "Pencil", Rect::new(5, 5, 1, 1), |l| l.pixels_mut()[55] = Rgba::BLACK.premul());
        assert!(h.is_dirty());
        assert_eq!(h.undo(&mut d).as_deref(), Some("Pencil"));
        assert_eq!(d.layers[0].pixels.pixels()[55].alpha(), 0);
        h.redo(&mut d);
        assert_eq!(d.layers[0].pixels.pixels()[55].alpha(), 255);
    }

    #[test]
    fn doc_undo_restores_size() {
        let mut d = Document::new(10, 20);
        let mut h = History::default();
        h.doc_edit(&mut d, "Rotate", |d| d.transform_all(|p| raster::rotate_quarter(p, 1)));
        assert_eq!((d.width, d.height), (20, 10));
        h.undo(&mut d);
        assert_eq!((d.width, d.height), (10, 20));
    }

    #[test]
    fn snapshots_share_untouched_layers() {
        let mut d = Document::new(64, 64);
        d.layers.push(crate::doc::Layer::new("2", 64, 64));
        let mut h = History::default();
        h.doc_edit(&mut d, "Hide", |d| d.layers[1].visible = false);
        assert_eq!(h.undo.last().unwrap().bytes(), 2 * 64 * 64 * 4);
        // An edit that changes nothing records nothing.
        let b = d.bounds();
        assert!(!h.edit_rect(&mut d, "Nothing", b, |_| {}));
        assert_eq!(h.undo.len(), 1);
    }

    #[test]
    fn undoing_back_to_the_save_point_is_clean() {
        let mut d = Document::new(4, 4);
        let mut h = History::default();
        assert!(!h.is_dirty());
        h.edit_rect(&mut d, "Pencil", Rect::new(0, 0, 1, 1), |l| l.pixels_mut()[0] = Rgba::BLACK.premul());
        assert!(h.is_dirty());
        h.undo(&mut d);
        assert!(!h.is_dirty());
        h.redo(&mut d);
        h.mark_saved();
        h.undo(&mut d);
        assert!(h.is_dirty());
        h.redo(&mut d);
        assert!(!h.is_dirty());
        // Undo, then a new edit: the saved state is gone from the redo stack for good.
        h.undo(&mut d);
        h.doc_edit(&mut d, "Hide", |d| d.layers[0].visible = false);
        h.undo(&mut d);
        assert!(h.is_dirty());
    }

    #[test]
    fn dropping_the_oldest_step_forgets_the_opened_state() {
        let mut d = Document::new(2, 2);
        let mut h = History::default();
        for i in 0..MAX_STEPS + 1 {
            h.edit_rect(&mut d, "x", Rect::new(0, 0, 1, 1), |l| l.pixels_mut()[0] = Rgba::rgb(i as u8 + 1, 0, 0).premul());
        }
        while h.undo(&mut d).is_some() {}
        // The picture as opened can't be reached any more, so it must not claim to be saved.
        assert!(h.is_dirty());
    }

    #[test]
    fn merging_edits_make_one_step() {
        let mut d = Document::new(2, 2);
        let mut h = History::default();
        for g in [10, 20, 30] {
            h.doc_edit_merging(&mut d, "Change background color", |d| d.background = Rgba::rgb(g, 0, 0));
        }
        assert_eq!(h.undo.len(), 1);
        h.undo(&mut d);
        assert_eq!(d.background, Rgba::WHITE);
        h.redo(&mut d);
        assert_eq!(d.background, Rgba::rgb(30, 0, 0));
        // Anything in between starts a new step.
        h.doc_edit(&mut d, "Hide", |d| d.layers[0].visible = false);
        h.doc_edit_merging(&mut d, "Change background color", |d| d.background = Rgba::BLACK);
        assert_eq!(h.undo.len(), 3);
    }

    #[test]
    fn shared_layers_are_counted_once() {
        let mut d = Document::new(64, 64);
        d.layers.push(crate::doc::Layer::new("2", 64, 64));
        let mut h = History::default();
        for _ in 0..4 {
            h.doc_edit(&mut d, "Toggle", |d| d.layers[1].visible = !d.layers[1].visible);
        }
        // Every snapshot shares both layers with the live document: nothing extra is retained.
        assert_eq!(h.retained_bytes(&d), 0);
        h.doc_edit(&mut d, "Clear", |d| d.layers[0].pixels_mut().fill(tiny_skia::Color::BLACK));
        assert_eq!(h.retained_bytes(&d), 64 * 64 * 4);
    }

    #[test]
    fn caps_at_fifty() {
        let mut d = Document::new(2, 2);
        let mut h = History::default();
        for i in 0..60 {
            h.edit_rect(&mut d, "x", Rect::new(0, 0, 1, 1), |l| l.pixels_mut()[0] = Rgba::rgb(i as u8 + 1, 0, 0).premul());
        }
        let mut n = 0;
        while h.undo(&mut d).is_some() {
            n += 1;
        }
        assert_eq!(n, MAX_STEPS);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use crate::brush::{BrushKind, Stroke};
    use crate::color::Rgba;

    /// `cargo test --release bench_ -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_click_on_a_big_picture() {
        let (w, h) = (8000, 8000);
        let mut d = Document::new(w, h);
        d.layers[0].pixels_mut().fill(tiny_skia::Color::WHITE);
        let mut hist = History::default();
        let t = std::time::Instant::now();
        let n = 5;
        let mut buffers = None;
        for i in 0..n {
            let mut s = match buffers.take() {
                Some(b) => Stroke::with_buffers(BrushKind::Pencil, Rgba::BLACK, 3.0, 1.0, b),
                None => Stroke::new(BrushKind::Pencil, Rgba::BLACK, 3.0, 1.0, w, h),
            };
            s.add_point(100.0 + i as f32, 100.0);
            s.finish();
            let r = s.bbox;
            let ink = raster::copy_rect(&s.out, r);
            hist.edit_rect(&mut d, "Pencil", r, |l| {
                l.draw_pixmap(r.x, r.y, ink.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None)
            });
            buffers = Some(s.into_buffers());
        }
        eprintln!("pencil click on {w}x{h}: {:.1} ms each (first one allocates the buffers)", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    }
}
