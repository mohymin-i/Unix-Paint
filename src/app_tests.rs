//! The whole app driven frame by frame without a window: real input events in, the app's own
//! logic and UI code run, textures and shapes out (nothing is drawn). Also the benchmarks:
//! `cargo test --release bench -- --ignored --nocapture --test-threads 1`.

use super::*;
use eframe::App as _;
use std::collections::HashMap;
use crate::keymap::Action;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2, vec2};

struct Harness {
    ctx: egui::Context,
    app: PaintApp,
    time: f64,
    /// Pixels sent to the GPU by the last frame.
    uploaded: usize,
    cursor: egui::CursorIcon,
    /// What the GPU holds, if kept track of.
    textures: Option<HashMap<egui::TextureId, ColorImage>>,
}

impl Harness {
    fn new(w: u32, h: u32) -> Harness {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // A pending screenshot keeps the run away from the user's settings; it is never taken.
        let mut app = PaintApp::new(&cc, None, None, Some((PathBuf::new(), u32::MAX)), None);
        app.screenshot = None;
        app.doc = Document::new(w, h);
        let mut t = Harness { ctx, app, time: 0.0, uploaded: 0, cursor: egui::CursorIcon::Default, textures: None };
        for _ in 0..4 {
            t.frame(vec![]);
        }
        t
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 740.0))),
            max_texture_side: Some(16384),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        self.app.raw_input_hook(&self.ctx, &mut raw);
        let mut frame = eframe::Frame::_new_kittest();
        let app = &mut self.app;
        let mut out = self.ctx.clone().run_ui(raw, |ui| {
            app.logic(&ui.ctx().clone(), &mut frame);
            app.ui(ui, &mut frame);
        });
        self.uploaded = out.textures_delta.set.values().flatten().map(|d| d.image.width() * d.image.height()).sum();
        self.cursor = out.platform_output.cursor_icon;
        if let Some(textures) = &mut self.textures {
            for (id, d) in out.textures_delta.set.iter().flat_map(|(id, d)| d.iter().map(move |d| (*id, d))) {
                let egui::ImageData::Color(new) = &d.image;
                match d.pos {
                    None => drop(textures.insert(id, (**new).clone())),
                    Some([x, y]) => {
                        let Some(old) = textures.get_mut(&id) else { continue };
                        let w = old.size[0];
                        for (i, row) in new.pixels.chunks(new.size[0]).enumerate() {
                            old.pixels[(y + i) * w + x..][..row.len()].copy_from_slice(row);
                        }
                    }
                }
            }
        }
        out.textures_delta.clear();
    }

    /// The canvas as it is on the screen.
    fn shown(&self) -> Vec<ColorImage> {
        let textures = self.textures.as_ref().unwrap();
        self.app.canvas_tiles().iter().map(|(_, id)| textures[id].clone()).collect()
    }

    fn key(&mut self, key: Key) {
        self.press(key, false);
        self.release(key);
    }

    fn press(&mut self, key: Key, repeat: bool) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat, modifiers: Modifiers::NONE }]);
    }

    fn release(&mut self, key: Key) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    }

    /// Document to screen coordinates.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.app.to_screen(x, y)
    }

    fn moved(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
    }

    fn button(&mut self, p: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(p),
            Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
        ]);
    }

    fn click(&mut self, p: Pos2) {
        self.button(p, true);
        self.button(p, false);
    }

    /// Drag through points given in document coordinates.
    fn drag(&mut self, pts: &[(f32, f32)]) {
        let p = self.at(pts[0].0, pts[0].1);
        self.button(p, true);
        for &(x, y) in &pts[1..] {
            let p = self.at(x, y);
            self.moved(p);
        }
        let l = pts[pts.len() - 1];
        let p = self.at(l.0, l.1);
        self.button(p, false);
    }
}

#[test]
fn esc_opens_save_as_only_when_there_is_nothing_to_cancel() {
    let mut t = Harness::new(300, 200);
    // Scripted and screenshot runs leave it off; so does Linux, until the user switches it on.
    t.key(Key::Escape);
    assert_eq!(t.app.save_dialogs, 0);
    t.app.settings.esc_saves = true;
    t.key(Key::Escape);
    assert_eq!(t.app.save_dialogs, 1);

    // A selection is dropped first, also when the key is held long enough to repeat.
    t.app.set_tool(Tool::Select);
    t.drag(&[(10.0, 10.0), (50.0, 40.0), (90.0, 80.0)]);
    assert!(t.app.selection.is_some());
    t.press(Key::Escape, false);
    assert!(t.app.selection.is_none());
    t.press(Key::Escape, true);
    t.press(Key::Escape, true);
    t.release(Key::Escape);
    assert_eq!(t.app.save_dialogs, 1);

    // A selection being dragged out is given up, and the rest of the drag does nothing.
    let (a, b) = (t.at(10.0, 10.0), t.at(90.0, 80.0));
    t.button(a, true);
    t.moved(b);
    t.key(Key::Escape);
    t.moved(a + vec2(50.0, 50.0));
    t.button(b, false);
    assert!(t.app.selection.is_none());
    assert_eq!(t.app.save_dialogs, 1);

    // So is a stroke in progress.
    t.app.set_tool(Tool::Pencil);
    t.button(a, true);
    t.moved(b);
    t.key(Key::Escape);
    t.button(b, false);
    assert!(!t.app.history.can_undo());
    assert_eq!(t.app.save_dialogs, 1);

    // A shape is finished, a text box committed, a dialog closed.
    t.app.set_tool(Tool::Shape);
    t.drag(&[(10.0, 10.0), (60.0, 60.0)]);
    assert!(t.app.shape.is_some());
    t.key(Key::Escape);
    assert!(t.app.shape.is_none() && t.app.history.can_undo());
    t.app.set_tool(Tool::Text);
    t.drag(&[(10.0, 10.0), (120.0, 60.0)]);
    assert!(t.app.text.is_some());
    t.key(Key::Escape);
    assert!(t.app.text.is_none());
    t.app.dialog = Some(Dialog::About);
    t.frame(vec![]);
    t.key(Key::Escape);
    assert!(t.app.dialog.is_none());
    assert_eq!(t.app.save_dialogs, 1);

    // Nothing left: now it opens again, once per press.
    t.press(Key::Escape, false);
    t.press(Key::Escape, true);
    t.release(Key::Escape);
    assert_eq!(t.app.save_dialogs, 2);
}

#[test]
fn esc_closes_an_open_menu_and_nothing_else() {
    let mut t = Harness::new(300, 200);
    t.app.settings.esc_saves = true;
    t.app.select_all();
    t.click(pos2(55.0, 19.0)); // File
    t.frame(vec![]);
    assert!(egui::Popup::is_any_open(&t.ctx));
    t.key(Key::Escape);
    t.frame(vec![]);
    assert!(!egui::Popup::is_any_open(&t.ctx));
    assert!(t.app.selection.is_some());
    assert_eq!(t.app.save_dialogs, 0);
}

#[test]
fn esc_in_a_number_field_only_leaves_the_field() {
    let mut t = Harness::new(300, 200);
    t.app.settings.esc_saves = true;
    t.app.set_tool(Tool::Text);
    t.drag(&[(10.0, 10.0), (200.0, 150.0)]);
    // The font size field, which shows the sideways arrows of a number that can be dragged.
    let toolbar = (30..200).step_by(6).flat_map(|y| (0..1180).step_by(10).map(move |x| pos2(x as f32, y as f32)));
    let field = toolbar
        .into_iter()
        .find(|p| {
            t.moved(*p);
            t.cursor == egui::CursorIcon::ResizeHorizontal
        })
        .expect("a number field in the toolbar");
    t.click(field);
    t.frame(vec![]);
    assert!(t.ctx.text_edit_focused());
    t.frame(vec![Event::Text("7".into())]);
    t.key(Key::Escape);
    t.frame(vec![]);
    assert!(!t.ctx.text_edit_focused());
    assert!(t.app.text.is_some() && t.app.save_dialogs == 0);
}

#[test]
fn a_waiting_shape_or_text_box_is_not_drawn_again_for_every_event() {
    let mut t = Harness::new(300, 200);
    for (tool, waiting) in [(Tool::Shape, 0), (Tool::Text, 1)] {
        t.app.set_tool(tool);
        t.drag(&[(10.0, 10.0), (200.0, 150.0)]);
        assert!([t.app.shape.is_some(), t.app.text.is_some()][waiting]);
        t.frame(vec![]);
        for i in 0..5 {
            let p = t.at(20.0 + i as f32, 160.0);
            t.moved(p);
            // (Not the canvas, that is; the coordinates in the status bar may need a new digit.)
            assert!(t.uploaded < 1000, "{}", t.uploaded);
        }
    }
    t.frame(vec![Event::Text("x".into())]);
    t.frame(vec![]);
    assert_eq!(t.app.text.as_ref().unwrap().text, "x");
}

/// Use the app at random, checking after every step that the canvas shows what a complete redraw
/// would, and at the end that undoing and redoing everything leads back to the same picture.
/// `PAINT_MONKEY=ROUNDS` runs more (and other) rounds.
#[test]
fn random_use_keeps_the_screen_and_the_history_right() {
    let rounds = std::env::var("PAINT_MONKEY").ok().and_then(|s| s.parse::<u64>().ok());
    let seeds = match rounds {
        Some(n) => 1000..1000 + n,
        None => 0..12u64,
    };
    for seed in seeds {
        let mut state = seed.wrapping_mul(0x9E3779B97F4A7C15) + 1;
        let mut rnd = |n: u32| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 33) % n as u64) as u32
        };
        let mut t = Harness::new(120, 90);
        t.textures = Some(HashMap::new());
        t.app.invalidate_all();
        t.frame(vec![]);
        let mut log: Vec<String> = Vec::new();
        for _ in 0..60 {
            t.app.zoom = t.app.zoom.clamp(0.5, 4.0);
            let (w, h) = (t.app.doc.width + 20, t.app.doc.height + 20);
            let mut pts: Vec<(f32, f32)> = Vec::new();
            for _ in 0..2 + rnd(4) {
                pts.push((rnd(w) as f32 - 10.0, rnd(h) as f32 - 10.0));
            }
            let what = random_step(&mut t, &mut rnd, &pts);
            log.push(what);
            t.frame(vec![]);
            let shown = t.shown();
            t.app.invalidate_all();
            t.frame(vec![]);
            assert!(shown == t.shown(), "seed {seed}: stale canvas after {log:#?}");
            // Keep it small and quick.
            if t.app.doc.width > 400 || t.app.doc.height > 400 {
                t.app.resize_image(80, 60, 0.0, 0.0, false);
                log.push("shrink".into());
            }
        }
        t.app.dialog = None;
        t.app.commit_pending();
        let layers = |t: &Harness| t.app.doc.layers.iter().map(|l| (l.name.clone(), l.visible, l.pixels.clone())).collect::<Vec<_>>();
        let end = layers(&t);
        // (Undoing a text brings back its box, and the next undo only discards that. There may be
        // more to redo from before.)
        let start = t.app.history.generation;
        while t.app.can_undo() {
            t.app.undo();
        }
        let n = t.app.history.generation - start;
        for _ in 0..n {
            t.app.redo();
        }
        assert!(end == layers(&t), "seed {seed}: {n} steps undone and redone differ after {log:#?}");
    }
}

fn random_step(t: &mut Harness, rnd: &mut impl FnMut(u32) -> u32, pts: &[(f32, f32)]) -> String {
    use Action::*;
    const COMMANDS: &[Action] = &[
        Undo, Undo, Undo, Redo, Redo, SelectAll, InvertSelection, DeleteSelection, Crop, RotateRight, RotateLeft, Rotate180,
        FlipHorizontal, FlipVertical, InvertColors, ClearImage, ZoomIn, ZoomOut, ActualSize, FitToWindow, Rulers, Gridlines,
        StatusBar, Thumbnail, LayersPanel, SizeDown, SizeUp, Bold, Italic, AddLayer, AddLayer, DuplicateLayer, DeleteLayer, MergeDown,
    ];
    let colour = |n: u32| [Rgba::BLACK, Rgba::WHITE, Rgba::rgb(200, 30, 40), Rgba { r: 0, g: 90, b: 200, a: 120 }, Rgba { r: 0, g: 0, b: 0, a: 0 }][n as usize % 5];
    match rnd(20) {
        0..=2 => {
            let tool = Tool::ALL[rnd(9) as usize];
            t.app.settings.brush = BrushKind::BRUSHES[rnd(9) as usize];
            t.app.settings.shape = crate::shapes::ShapeKind::ALL[rnd(23) as usize];
            t.app.settings.free_form_select = rnd(2) == 0;
            t.app.set_tool(tool);
            format!("tool {tool:?} {:?} {:?}", t.app.settings.brush, t.app.settings.shape)
        }
        3..=8 => {
            t.drag(pts);
            format!("drag {pts:?}")
        }
        9 => {
            let p = t.at(pts[0].0, pts[0].1);
            t.click(p);
            format!("click {:?}", pts[0])
        }
        10 => {
            let p = t.at(pts[0].0, pts[0].1);
            t.button(p, true);
            let q = t.at(pts[1].0, pts[1].1);
            t.moved(q);
            t.key(Key::Escape);
            t.button(q, false);
            "drag given up".into()
        }
        11 => {
            let key = [Key::Escape, Key::Enter, Key::Delete, Key::ArrowLeft, Key::ArrowDown, Key::Backspace][rnd(6) as usize];
            t.key(key);
            format!("{key:?}")
        }
        12 => {
            t.frame(vec![Event::Text("Ab g".into())]);
            "type".into()
        }
        13 => {
            match rnd(9) {
                0 => t.app.settings.primary = colour(rnd(5)),
                1 => t.app.settings.secondary = colour(rnd(5)),
                2 => t.app.settings.smooth_edges ^= true,
                3 => t.app.settings.transparent_selection ^= true,
                4 => t.app.settings.text.fill_background ^= true,
                5 => t.app.settings.text.size_pt = 8.0 + rnd(20) as f32,
                6 => t.app.doc.dpi = [72.0, 96.0, 150.0][rnd(3) as usize],
                7 => {
                    let v = !t.app.doc.background_visible;
                    t.app.set_background_visible(v);
                }
                _ => t.app.adjust_size(rnd(9) as f32 - 4.0),
            }
            "setting".into()
        }
        14 => {
            let i = rnd(t.app.doc.layers.len() as u32) as usize;
            match rnd(3) {
                0 => t.app.toggle_layer_visibility(i),
                1 => t.app.move_layer(i == 0),
                _ => t.app.select_layer(i),
            }
            "layer".into()
        }
        15 => {
            t.app.paste_pixmap(raster::filled(1 + rnd(150), 1 + rnd(60), colour(rnd(5))));
            "paste".into()
        }
        _ => {
            let a = COMMANDS[rnd(COMMANDS.len() as u32) as usize];
            crate::ui::shortcuts::run(&mut t.app, &t.ctx.clone(), a);
            format!("{a:?}")
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Benchmarks

/// Median time of `n` runs, in milliseconds.
fn median(n: usize, mut f: impl FnMut()) -> f64 {
    let mut t: Vec<f64> = (0..n)
        .map(|_| {
            let s = Instant::now();
            f();
            s.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    t.sort_by(f64::total_cmp);
    t[n / 2]
}

fn report(name: &str, ms: f64) {
    println!("{name:<44}{ms:>10.3} ms");
}

/// A busy opaque picture: gradients, speckle and hard-edged blocks.
fn busy(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut p = raster::new_pixmap(w, h);
    let mut seed = 1u32;
    for (i, px) in p.pixels_mut().iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = if seed >> 28 == 0 { 40 } else { 0 };
        let block = if (x / 64 + y / 64) % 2 == 0 { 60 } else { 0 };
        *px = Rgba::rgb((x * 150 / w) as u8 + block, (y * 150 / h) as u8 + n, block + 20).premul();
    }
    p
}

#[test]
#[ignore]
fn bench_raster() {
    let (w, h) = (4000u32, 3000u32);
    let pic = busy(w, h);
    let white = raster::filled(w, h, Rgba::WHITE);
    let mut text = white.clone();
    for (i, px) in text.pixels_mut().iter_mut().enumerate() {
        // Thousands of small glyph-like marks for the fill to flow around.
        let (x, y) = (i as u32 % w, i as u32 / w);
        if x % 12 < 6 && y % 16 < 9 && (x / 3 + y / 3) % 2 == 0 {
            *px = Rgba::BLACK.premul();
        }
    }
    let n = 7;
    println!("--- {w} x {h}");
    report("flood_region, blank", median(n, || drop(raster::flood_region(&white, 5, 5, 0))));
    report("flood_region, around text", median(n, || drop(raster::flood_region(&text, 11, 15, 0))));
    report("flood_region, tolerance, busy", median(n, || drop(raster::flood_region(&pic, 5, 5, 100))));
    let (r, mask) = raster::flood_region(&text, 11, 15, 0).unwrap();
    let mut out = text.clone();
    report("fill_mask, around text", median(n, || raster::fill_mask(&mut out, &mask, r, Rgba::rgb(1, 2, 3))));
    report("flip_h", median(n, || drop(raster::flip_h(&pic))));
    report("flip_v", median(n, || drop(raster::flip_v(&pic))));
    report("rotate 90", median(n, || drop(raster::rotate_quarter(&pic, 1))));
    report("rotate 180", median(n, || drop(raster::rotate_quarter(&pic, 2))));
    report("rotate 30, crisp", median(n, || drop(raster::rotate_any(&pic, 30.0, false))));
    report("resize nearest 50 %", median(n, || drop(raster::resize_nearest(&pic, w / 2, h / 2))));
    report("resize nearest 150 %", median(n, || drop(raster::resize_nearest(&pic, w * 3 / 2, h * 3 / 2))));
    report("resize smooth 50 %", median(3, || drop(raster::resize(&pic, w / 2, h / 2))));
    report("resize smooth 150 %", median(3, || drop(raster::resize(&pic, w * 3 / 2, h * 3 / 2))));
    report("skew 20, crisp", median(n, || drop(raster::skew(&pic, 20.0, 0.0, false))));
    let mut p = pic.clone();
    report("invert", median(n, || raster::invert(&mut p)));
    report("to_monochrome", median(n, || raster::to_monochrome(&mut p)));
    report("key_out", median(n, || raster::key_out(&mut p, Rgba::rgb(9, 9, 9))));
    report("has_transparency", median(n, || assert!(!raster::has_transparency(&pic))));
    report("to_image", median(n, || drop(raster::to_image(&pic))));
    let img = raster::to_image(&pic);
    report("from_image", median(n, || drop(raster::from_image(img.clone()))));
    report("copy_rect, all", median(n, || drop(raster::copy_rect(&pic, raster::full_rect(&pic)))));
    report("thumbnail 256", median(n, || drop(raster::thumbnail(&pic, 256, 192))));
    let mut d = Document::from_pixmap(pic.clone());
    report("composite, 1 layer", median(n, || drop(d.composite(d.bounds(), &[]))));
    d.layers.push(crate::doc::Layer::new("2", w, h));
    d.layers.push(crate::doc::Layer::new("3", w, h));
    report("composite, 3 layers (2 empty)", median(n, || drop(d.composite(d.bounds(), &[]))));
    report("flatten, 3 layers (2 empty)", median(n, || drop(d.flatten())));
    let mut hist = History::default();
    let all = d.bounds();
    d.active = 0;
    let mut i = 0u8;
    report("edit_rect, whole layer", median(n, || {
        i += 1;
        hist.edit_rect(&mut d, "x", all, |l| l.fill(Rgba::rgb(i, 0, 0).to_skia()));
    }));
    report("undo + redo, whole layer", median(n, || {
        hist.undo(&mut d);
        hist.redo(&mut d);
    }));
}

#[test]
#[ignore]
fn bench_files() {
    let dir = std::env::temp_dir().join(format!("unix-paint-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = Document::from_pixmap(busy(4000, 3000));
    println!("--- 4000 x 3000");
    for (f, ext) in [(Format::Png, "png"), (Format::Jpeg, "jpg"), (Format::Bmp, "bmp"), (Format::Tiff, "tiff"), (Format::WebP, "webp"), (Format::Gif, "gif"), (Format::Project, "paint")] {
        let p = dir.join(format!("a.{ext}"));
        report(&format!("save {ext}"), median(3, || io::save(&d, &p, f).unwrap()));
        let kb = std::fs::metadata(&p).unwrap().len() / 1024;
        report(&format!("open {ext} ({kb} KB)"), median(3, || drop(io::load(&p).unwrap())));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn bench_strokes() {
    use crate::brush::{BrushKind, Stroke};
    let (w, h) = (3840u32, 2160u32);
    println!("--- one frame of a stroke (add_point + finish) on {w} x {h}, size 30");
    for k in BrushKind::BRUSHES.into_iter().chain([BrushKind::Pencil, BrushKind::Eraser]) {
        for (what, step) in [("slow", 12.0f32), ("fast", 250.0)] {
            let mut times = Vec::new();
            let mut s = Stroke::new(k, Rgba::rgb(200, 30, 30), 30.0, 1.0, w, h);
            s.add_point(100.0, 100.0);
            s.finish();
            let (mut x, mut y, mut dx, mut dy) = (100.0f32, 100.0f32, step * 0.8, step * 0.6);
            for _ in 0..60 {
                if x + dx > 3800.0 || x + dx < 40.0 { dx = -dx }
                if y + dy > 2100.0 || y + dy < 40.0 { dy = -dy }
                x += dx;
                y += dy;
                let t = Instant::now();
                s.add_point(x, y);
                s.finish();
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            println!("{:<30}{what:<6} median {:>8.3} ms   worst {:>8.3} ms", format!("{k:?}"), times[30], times[59]);
        }
    }
}

#[test]
#[ignore]
fn bench_frames() {
    let t0 = Instant::now();
    drop(crate::text::TextEngine::new());
    report("TextEngine::new", t0.elapsed().as_secs_f64() * 1000.0);
    let t0 = Instant::now();
    let mut t = Harness::new(3840, 2160);
    report("app start + 4 frames (3840 x 2160)", t0.elapsed().as_secs_f64() * 1000.0);
    let run = |t: &mut Harness, name: &str, n: usize, f: &mut dyn FnMut(&mut Harness, usize)| {
        let (mut ms, mut up) = (Vec::new(), 0);
        for i in 0..n {
            let s = Instant::now();
            f(t, i);
            ms.push(s.elapsed().as_secs_f64() * 1000.0);
            up += t.uploaded;
        }
        ms.sort_by(f64::total_cmp);
        println!("{name:<44}{:>10.3} ms   worst {:>8.3} ms   {:>10} px uploaded/frame", ms[n / 2], ms[n - 1], up / n);
    };
    let wiggle = |i: usize| (1000.0 + (i as f32 * 0.21).cos() * 700.0, 900.0 + (i as f32 * 0.17).sin() * 600.0);
    run(&mut t, "idle frame", 100, &mut |t, _| t.frame(vec![]));
    run(&mut t, "pointer moving over the canvas", 100, &mut |t, i| { let p = wiggle(i); let p = t.at(p.0, p.1); t.moved(p) });
    for (tool, name) in [(Tool::Pencil, "pencil"), (Tool::Brush, "brush"), (Tool::Eraser, "eraser")] {
        t.app.set_tool(tool);
        let p = t.at(1700.0, 900.0);
        t.button(p, true);
        run(&mut t, &format!("drawing, {name}"), 100, &mut |t, i| { let p = wiggle(i); let p = t.at(p.0, p.1); t.moved(p) });
        run(&mut t, &format!("button up, {name}"), 1, &mut |t, _| t.button(p, false));
        run(&mut t, &format!("undo, {name}"), 1, &mut |t, _| { t.app.undo(); t.frame(vec![]) });
    }
    t.app.set_tool(Tool::Shape);
    let p = t.at(100.0, 100.0);
    t.button(p, true);
    run(&mut t, "drawing a big oval", 100, &mut |t, i| { let p = t.at(2000.0 + i as f32 * 15.0, 1500.0 + i as f32 * 5.0); t.moved(p) });
    t.button(p + vec2(700.0, 400.0), false);
    run(&mut t, "big oval waiting, pointer moving", 100, &mut |t, i| { let p = wiggle(i); let p = t.at(p.0, p.1); t.moved(p) });
    t.app.commit_pending();
    t.app.set_tool(Tool::Select);
    t.app.select_all();
    run(&mut t, "lift everything", 1, &mut |t, _| { t.app.lift_selection(); t.frame(vec![]) });
    let p = t.at(1500.0, 1000.0);
    t.button(p, true);
    run(&mut t, "moving the whole picture", 100, &mut |t, i| { let p = wiggle(i); let p = t.at(p.0, p.1); t.moved(p) });
    t.button(p, false);
    run(&mut t, "drop it", 1, &mut |t, _| { t.app.deselect(); t.frame(vec![]) });
    t.app.set_tool(Tool::Text);
    t.drag(&[(100.0, 100.0), (3000.0, 1800.0)]);
    run(&mut t, "typing in a big text box", 100, &mut |t, i| t.frame(vec![Event::Text(char::from(b'a' + (i % 26) as u8).into())]));
    run(&mut t, "big text box waiting, pointer moving", 100, &mut |t, i| { let p = wiggle(i); let p = t.at(p.0, p.1); t.moved(p) });
    t.app.commit_pending();
    t.app.settings.show_layers = true;
    t.app.show_thumbnail = true;
    t.frame(vec![]);
    run(&mut t, "idle, layers and thumbnail shown", 100, &mut |t, _| t.frame(vec![]));
}
