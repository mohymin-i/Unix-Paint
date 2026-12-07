//! Application state, commands and the per-frame driver.

use crate::brush::{BrushKind, Stroke};
use crate::color::Rgba;
use crate::doc::{Document, Overlay};
use crate::history::History;
use crate::io::{self, Format};
#[cfg(target_os = "macos")]
use crate::keymap::Action;
use crate::raster::{self, Rect};
use crate::selection::Selection;
use crate::settings::{Settings, ThemePref};
use crate::shape_edit::{PendingShape, ShapeKey, ShapeParams};
use crate::text::{RenderKey, TextBox, TextEngine, TextRecord};
use crate::ui::dialogs::Dialog;
use crate::ui::theme::{self, Palette};
use egui::{ColorImage, TextureHandle, TextureOptions};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Pencil,
    Fill,
    Text,
    Eraser,
    Picker,
    Magnifier,
    Brush,
    Shape,
}

impl Tool {
    pub const ALL: [Tool; 9] =
        [Tool::Select, Tool::Pencil, Tool::Fill, Tool::Text, Tool::Eraser, Tool::Picker, Tool::Magnifier, Tool::Brush, Tool::Shape];

    /// The tool saved in settings by its `Debug` name.
    pub fn from_saved(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| format!("{t:?}") == name)
    }

    pub fn name(self, s: &Settings) -> String {
        match self {
            Tool::Select => if s.free_form_select { "Free-form selection" } else { "Rectangular selection" }.into(),
            Tool::Pencil => "Pencil".into(),
            Tool::Fill => "Fill".into(),
            Tool::Text => "Text".into(),
            Tool::Eraser => "Eraser".into(),
            Tool::Picker => "Color picker".into(),
            Tool::Magnifier => "Magnifier".into(),
            Tool::Brush => s.brush.name().into(),
            Tool::Shape => s.shape.name().into(),
        }
    }

    /// The brush kind whose size/opacity the Size control edits for this tool.
    pub fn size_kind(self, s: &Settings) -> Option<BrushKind> {
        match self {
            Tool::Pencil => Some(BrushKind::Pencil),
            Tool::Eraser => Some(BrushKind::Eraser),
            Tool::Brush => Some(s.brush),
            _ => None,
        }
    }
}

/// What to do after the "save changes?" prompt.
#[derive(Clone, Debug)]
pub enum After {
    New,
    Open(Option<PathBuf>),
    Exit,
}

/// One texture of the canvas. A document larger than the GPU's texture limit is split into
/// several; normally there is exactly one.
struct Tile {
    rect: Rect,
    tex: TextureHandle,
}

/// What the objects floating above the active layer look like, to redraw them only when that
/// changes. (Strokes report the pixels they touch themselves.)
#[derive(Default, PartialEq)]
struct OverlayState {
    shape: Option<ShapeKey>,
    /// Its version and place, and the colour made transparent.
    selection: Option<(u64, Rect, Option<Rgba>)>,
    text: Option<(i32, i32, RenderKey)>,
}

pub struct ActiveStroke {
    pub stroke: Stroke,
    pub last_tick: Instant,
}

pub struct PaintApp {
    pub doc: Document,
    pub history: History,
    pub settings: Settings,
    pub tool: Tool,
    pub prev_tool: Tool,
    pub zoom: f32,
    pub stroke: Option<ActiveStroke>,
    /// Canvas-sized buffers from the last stroke, cleared, ready for the next one.
    pub stroke_buffers: Option<(tiny_skia::Pixmap, tiny_skia::Pixmap)>,
    pub shape: Option<PendingShape>,
    pub selection: Option<Selection>,
    pub text: Option<TextBox>,
    /// The text of a box brought back by undoing "Draw text", until it is committed or dropped.
    /// While unchanged, redo puts the drawn text back instead of committing the box anew.
    restored_text: Option<String>,
    pub text_engine: TextEngine,
    pub dialog: Option<Dialog>,
    pub toast: Option<(String, Instant)>,
    /// Spoken to screen readers (not shown): what the last command did, as Paint announces.
    pub announcement: Option<(String, Instant)>,
    pub cursor_doc: Option<(i32, i32)>,
    pub fullscreen: bool,
    /// Whether the window was full screen on the last frame.
    was_fullscreen: bool,
    /// Whether an ordinary text field had the keyboard on the last frame. (egui takes it away
    /// when Esc is pressed, before the app sees the key.)
    pub field_had_keyboard: bool,
    /// How often the system's Save dialog would have opened (tests don't show it).
    #[cfg(test)]
    save_dialogs: u32,
    pub show_thumbnail: bool,
    pub palette: Palette,
    pub canvas: crate::ui::canvas::CanvasState,
    // texture management
    tiles: Vec<Tile>,
    tex_size: (u32, u32),
    /// Largest texture side the GPU accepts (updated every frame).
    max_side: u32,
    last_title: String,
    dirty: Rect,
    full_dirty: bool,
    /// Where the shape, text box or selection above the active layer was drawn last, and what
    /// its looks depended on.
    prev_overlay: Rect,
    overlay_state: OverlayState,
    pub thumb_tex: Option<TextureHandle>,
    thumb_gen: u64,
    pub checker: Option<TextureHandle>,
    sel_tex: Option<(u64, TextureHandle)>,
    /// Request scroll/zoom changes from commands (applied by the canvas view).
    pub zoom_request: Option<ZoomRequest>,
    allow_close: bool,
    screenshot: Option<(PathBuf, u32)>,
    screenshot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub layer_thumbs: Vec<Option<TextureHandle>>,
    layer_thumbs_gen: u64,
    pub script: Option<crate::script::Script>,
    pub pending_theme: Option<ThemePref>,
    /// Don't persist settings (scripted runs).
    ephemeral: bool,
    /// Work running on other threads (printing): its result, and the message on success.
    background: Vec<(std::sync::mpsc::Receiver<Result<(), String>>, String)>,
    /// Copies unsaved work aside for crash recovery (not in scripted runs).
    recovery: Option<crate::recovery::Recovery>,
    /// The file (and format) whose losses the user already accepted, so Ctrl+S doesn't ask again
    /// each time until another picture is opened.
    pub losses_accepted: Option<(PathBuf, Format)>,
}

#[derive(Clone, Copy, Debug)]
pub enum ZoomRequest {
    Fit,
    To(f32),
    /// Zoom keeping a screen point fixed.
    At(f32, egui::Pos2),
}

pub const ZOOM_LEVELS: [f32; 18] =
    [0.125, 0.25, 0.333, 0.5, 0.667, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 12.0, 16.0, 24.0, 32.0];
pub const MIN_ZOOM: f32 = 0.01;
pub const MAX_ZOOM: f32 = 32.0;

impl PaintApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        file: Option<PathBuf>,
        recover: Option<PathBuf>,
        screenshot: Option<(PathBuf, u32)>,
        script: Option<crate::script::Script>,
    ) -> Self {
        let ephemeral = script.is_some() || screenshot.is_some();
        let mut settings = if ephemeral { Settings::default() } else { Settings::load() };
        if ephemeral {
            // A script pressing Esc mustn't get stuck behind the system's Save dialog.
            settings.esc_saves = false;
        } else {
            settings.add_mac_keys();
        }
        let text_engine = TextEngine::new();
        // Helvetica Neue ships with every macOS; the others are common on Linux desktops.
        let ui_font = ["Inter", "Segoe UI", "Noto Sans", "Cantarell", "Ubuntu", "Helvetica Neue"]
            .iter()
            .find_map(|f| text_engine.family_bytes(f));
        let symbols = ["Apple Symbols", "Lucida Grande", "DejaVu Sans", "Noto Sans Symbols 2", "Noto Sans Symbols"]
            .iter()
            .find_map(|f| text_engine.family_bytes(f));
        theme::install_fonts(&cc.egui_ctx, ui_font, symbols);
        // egui zooms the whole UI on Ctrl +/-/0 by default; those keys are for shortcuts (which
        // zoom the picture, if set).
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let dark = match settings.theme {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::System => cc.egui_ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(false),
        };
        let palette = theme::palette(dark);
        theme::apply(&cc.egui_ctx, &palette);
        // Start with the tool that was in use last time (not the picker or magnifier, which
        // hand back to the previous tool after one click).
        let tool = settings
            .last_tool
            .as_deref()
            .and_then(Tool::from_saved)
            .filter(|t| !matches!(t, Tool::Picker | Tool::Magnifier))
            .unwrap_or(Tool::Pencil);
        let mut app = PaintApp {
            doc: Document::new(settings.new_width, settings.new_height),
            history: History::default(),
            settings,
            tool,
            prev_tool: tool,
            zoom: 1.0,
            stroke: None,
            stroke_buffers: None,
            shape: None,
            selection: None,
            text: None,
            restored_text: None,
            text_engine,
            dialog: None,
            toast: None,
            announcement: None,
            cursor_doc: None,
            fullscreen: false,
            was_fullscreen: false,
            field_had_keyboard: false,
            #[cfg(test)]
            save_dialogs: 0,
            show_thumbnail: false,
            palette,
            canvas: Default::default(),
            tiles: Vec::new(),
            tex_size: (0, 0),
            max_side: 2048,
            last_title: String::new(),
            dirty: Rect::new(0, 0, 0, 0),
            full_dirty: true,
            prev_overlay: Rect::new(0, 0, 0, 0),
            overlay_state: OverlayState::default(),
            thumb_tex: None,
            thumb_gen: u64::MAX,
            checker: None,
            sel_tex: None,
            zoom_request: Some(ZoomRequest::Fit),
            allow_close: false,
            screenshot,
            screenshot_done: Default::default(),
            layer_thumbs: Vec::new(),
            layer_thumbs_gen: u64::MAX,
            script,
            pending_theme: None,
            ephemeral,
            background: Vec::new(),
            recovery: None,
            losses_accepted: None,
        };
        if !ephemeral || std::env::var_os("UNIX_PAINT_RECOVERY_DIR").is_some() {
            // Look for work left by windows that crashed before claiming a slot of our own.
            let orphans = if recover.is_some() { Vec::new() } else { crate::recovery::orphans() };
            app.recovery = crate::recovery::Recovery::start();
            if !orphans.is_empty() {
                app.dialog = Some(Dialog::Recover(orphans));
            }
        }
        if let Some(f) = file {
            app.open_path(&f);
        }
        if let Some(entry) = recover.as_deref().and_then(crate::recovery::Entry::at) {
            app.restore_recovered(&entry);
        }
        #[cfg(target_os = "macos")]
        if !ephemeral {
            crate::macos::attach(&cc.egui_ctx);
        }
        app
    }

    /// Unsaved work that quitting now would lose (including objects not yet committed).
    #[cfg(target_os = "macos")]
    fn has_unsaved_work(&self) -> bool {
        self.history.is_dirty() || self.shape.is_some() || self.selection.as_ref().is_some_and(|s| s.is_lifted())
            || self.text.as_ref().is_some_and(|t| !t.text.trim().is_empty())
    }

    // ------------------------------------------------------------------ helpers

    pub fn notify(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        self.announcement = Some((msg.clone(), Instant::now()));
        self.toast = Some((msg, Instant::now()));
    }

    /// Tell screen-reader users what just happened ("Copied", "Undo Pencil", ...).
    pub fn announce(&mut self, msg: impl Into<String>) {
        self.announcement = Some((msg.into(), Instant::now()));
    }

    pub fn error(&mut self, msg: impl Into<String>) {
        self.dialog = Some(Dialog::Message { title: "Paint".into(), text: msg.into() });
    }

    pub fn invalidate(&mut self, r: Rect) {
        self.dirty = self.dirty.union(&r);
    }

    pub fn invalidate_all(&mut self) {
        self.full_dirty = true;
    }

    /// Redraw the text box's area (typing, formatting).
    pub fn invalidate_text(&mut self) {
        if let Some(t) = &self.text {
            let r = Rect::new(t.x.floor() as i32 - 2, t.y.floor() as i32 - 2, t.w.ceil() as i32 + 6, t.h.ceil() as i32 + 6);
            self.invalidate(r);
        }
    }

    pub fn set_theme(&mut self, ctx: &egui::Context, pref: ThemePref) {
        self.settings.theme = pref;
        let dark = match pref {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::System => ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(false),
        };
        self.palette = theme::palette(dark);
        theme::apply(ctx, &self.palette);
        self.checker = None;
    }

    pub fn shape_params(&self) -> ShapeParams {
        ShapeParams {
            outline: self.settings.outline,
            fill: self.settings.fill,
            size: self.settings.shape_size,
            outline_color: self.settings.primary,
            fill_color: self.settings.secondary,
            smooth: self.settings.smooth_edges,
        }
    }

    pub fn transparent_key(&self) -> Option<Rgba> {
        self.settings.transparent_selection.then_some(self.settings.secondary)
    }

    pub fn set_tool(&mut self, t: Tool) {
        if t != self.tool {
            self.commit_pending();
            if t != Tool::Picker && t != Tool::Magnifier {
                self.prev_tool = t;
            } else if self.tool != Tool::Picker && self.tool != Tool::Magnifier {
                self.prev_tool = self.tool;
            }
            self.tool = t;
        }
    }

    // ------------------------------------------------------------------ commit / cancel

    /// Commit any floating shape, text box or selection to the active layer.
    pub fn commit_pending(&mut self) {
        self.commit_shape();
        self.commit_text();
        self.commit_selection();
    }

    pub fn commit_shape(&mut self) {
        if let Some(mut s) = self.shape.take() {
            if s.is_degenerate() {
                self.invalidate(s.bounds());
                return;
            }
            let r = s.bounds();
            let label = s.kind.name().to_string();
            self.history.edit_rect(&mut self.doc, &label, r, |layer| {
                s.commit(layer);
            });
            self.invalidate(r);
        }
    }

    pub fn commit_text(&mut self) {
        self.restored_text = None;
        if let Some(mut t) = self.text.take() {
            let r = Rect::new(t.x.floor() as i32, t.y.floor() as i32, t.w.ceil() as i32 + 2, t.h.ceil() as i32 + 2);
            self.invalidate(r);
            if t.text.trim().is_empty() {
                return;
            }
            let bg = self.settings.text.fill_background.then_some(self.settings.secondary);
            let style = self.settings.text.clone();
            let color = self.settings.primary;
            let p = t.render(&mut self.text_engine, &style, color, bg, self.doc.dpi, self.settings.smooth_edges).clone();
            let (x, y) = (t.x.round() as i32, t.y.round() as i32);
            let drawn = Rect::new(x, y, p.width() as i32, p.height() as i32).union(&r);
            if self.history.edit_rect(&mut self.doc, "Draw text", drawn, |layer| raster::draw_over(layer, &p, x, y)) {
                // Undoing this step brings the text back as an editable box.
                self.history.tag_last(Box::new(t.record(&style, color, bg)));
            }
        }
    }

    /// Put a text box that was drawn onto the canvas back up for editing, with the formatting
    /// and colours it was drawn with.
    fn reopen_text(&mut self, r: TextRecord) {
        self.commit_shape();
        self.commit_selection();
        if self.tool != Tool::Text {
            self.prev_tool = self.tool;
            self.tool = Tool::Text;
        }
        self.settings.text = r.style.clone();
        self.settings.primary = r.color;
        self.settings.text.fill_background = r.background.is_some();
        if let Some(bg) = r.background {
            self.settings.secondary = bg;
        }
        let mut t = TextBox::from_record(&r);
        t.layout(&mut self.text_engine, &self.settings.text, self.doc.dpi);
        self.restored_text = Some(r.text);
        self.text = Some(t);
        self.invalidate_all();
    }

    pub fn commit_selection(&mut self) {
        if let Some(mut s) = self.selection.take() {
            self.invalidate(s.dest.union(&s.src).inflate(2));
            if s.is_lifted() {
                let key = self.transparent_key();
                if let Some(r) = s.commit(&mut self.doc, key) {
                    self.invalidate(r);
                }
                self.history.end_selection(&self.doc, s.action);
            }
        }
    }

    /// Lift the current selection off the canvas (starting an undoable move).
    pub fn lift_selection(&mut self) {
        if let Some(s) = self.selection.as_mut() {
            if !s.is_lifted() {
                self.history.begin_selection(&self.doc);
                s.lift(&mut self.doc);
                let r = s.src;
                self.invalidate(r);
            }
        }
    }

    pub fn deselect(&mut self) {
        self.commit_selection();
    }

    // ------------------------------------------------------------------ file commands

    pub fn request(&mut self, after: After) {
        self.commit_pending();
        if self.history.is_dirty() {
            self.dialog = Some(Dialog::Unsaved { after });
        } else {
            self.proceed(after);
        }
    }

    pub fn proceed(&mut self, after: After) {
        match after {
            After::New => self.new_document(),
            After::Open(Some(p)) => self.open_path(&p),
            After::Open(None) => {
                if let Some(p) = self.pick_open_file() {
                    self.open_path(&p);
                }
            }
            After::Exit => {
                self.allow_close = true;
            }
        }
    }

    /// Drop every uncommitted object and in-flight pointer interaction.
    fn reset_interaction(&mut self) {
        self.losses_accepted = None;
        self.selection = None;
        self.shape = None;
        self.text = None;
        self.restored_text = None;
        self.stroke = None;
        self.canvas.cancel_interaction();
    }

    pub fn new_document(&mut self) {
        self.reset_interaction();
        self.doc = Document::new(self.settings.new_width, self.settings.new_height);
        self.history.clear();
        self.invalidate_all();
        self.zoom_request = Some(ZoomRequest::Fit);
    }

    fn pick_open_file(&self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title("Open").add_filter("All picture files", io::OPEN_EXTENSIONS);
        // The macOS open panel has no filter menu: rfd merges every filter into one list of
        // allowed types (where "*" would be taken literally), so the picture list is all it needs.
        if !cfg!(target_os = "macos") {
            d = d
                .add_filter("Bitmap files", &["bmp", "dib", "rle"])
                .add_filter("JPEG", &["jpg", "jpeg", "jpe", "jfif"])
                .add_filter("PNG", &["png"])
                .add_filter("GIF", &["gif"])
                .add_filter("TIFF", &["tif", "tiff"])
                .add_filter("WEBP", &["webp"])
                .add_filter("ICO", &["ico"])
                .add_filter("Paint project", &["paint"])
                .add_filter("All files", &["*"]);
        }
        if let Some(dir) = self.doc.path.as_ref().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        d.pick_file()
    }

    pub fn open_path(&mut self, p: &Path) {
        match io::load(p) {
            Ok(mut doc) => {
                self.reset_interaction();
                // A file this app saved earlier (and nobody changed since) saves in place again.
                doc.saved_here = self.settings.saved_by_us(p);
                self.doc = doc;
                if io::Format::from_path(p) == Some(Format::Gif) && io::is_animated_gif(p) {
                    self.notify("This GIF is animated: only its first frame was opened, and saving keeps only that frame.");
                }
                self.history.clear();
                self.settings.add_recent(p.to_path_buf());
                self.invalidate_all();
                self.zoom_request = Some(ZoomRequest::Fit);
            }
            Err(e) => {
                self.settings.recent.retain(|r| r != p);
                self.error(format!("{e:#}"));
            }
        }
    }

    pub fn save(&mut self) -> bool {
        self.save_then(None)
    }

    /// Save, then carry on with `after` (from the "save changes?" prompt). Returns true when the
    /// document was saved now; false when it wasn't, or when a dialog opened instead (the
    /// copy-or-replace choice, or a warning about what the format loses), which runs `after`
    /// itself once it has saved.
    pub fn save_then(&mut self, after: Option<After>) -> bool {
        self.commit_pending();
        let Some(p) = self.doc.path.clone() else { return self.save_as_then(None, after) };
        match Format::from_path(&p) {
            // Our own file (saved this session or earlier) or a Paint project: save in place.
            Some(f) if self.doc.saved_here || f == Format::Project => self.save_job(SaveJob::new(p, f, after), false),
            // A picture opened from disk: keep the original unless told otherwise.
            Some(f) => {
                if self.settings.ask_before_saving {
                    self.dialog = Some(Dialog::save_choice(self, after));
                    false
                } else if self.settings.save_edits_as_copy {
                    self.save_copy(&p.with_file_name(copy_name(&p)), f, after)
                } else {
                    self.save_job(SaveJob::new(p, f, after), false)
                }
            }
            // A picture opened from a read-only format (TGA, PNM, QOI) can't be written back
            // under its own name, so ask for a new one instead of mislabelling a PNG.
            None => self.save_as_then(None, after),
        }
    }

    /// Write the picture to `copy`, leaving the opened file untouched; editing continues on the copy.
    pub fn save_copy(&mut self, copy: &Path, f: Format, after: Option<After>) -> bool {
        let mut job = SaveJob::new(copy.to_path_buf(), f, after);
        job.copy_of = Some(self.doc.title());
        self.save_job(job, false)
    }

    pub fn save_as(&mut self, format: Option<Format>) -> bool {
        self.save_as_then(format, None)
    }

    pub fn save_as_then(&mut self, format: Option<Format>, after: Option<After>) -> bool {
        self.commit_pending();
        let fmt = format.unwrap_or_else(|| {
            self.doc.path.as_deref().and_then(Format::from_path).unwrap_or(if self.doc.layers.len() > 1 { Format::Project } else { Format::Png })
        });
        let stem = self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        let mut d = rfd::FileDialog::new().set_title("Save as").set_file_name(format!("{stem}.{}", fmt.extensions()[0]));
        d = d.add_filter(fmt.label(), fmt.extensions());
        for f in Format::SAVE_CHOICES {
            if f != fmt {
                d = d.add_filter(f.label(), f.extensions());
            }
        }
        if let Some(dir) = self.doc.path.as_ref().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        let Some(mut path) = self.run_save_dialog(d) else { return false };
        let f = match Format::from_path(&path) {
            Some(f) => f,
            None => {
                // Append rather than replace, so "v1.2" becomes "v1.2.png" and not "v1.png".
                let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
                name.push(".");
                name.push(fmt.extensions()[0]);
                path.set_file_name(name);
                fmt
            }
        };
        // Choosing JPEG in Save as is when its quality is asked for.
        self.save_job(SaveJob::new(path, f, after), true)
    }

    #[cfg(not(test))]
    fn run_save_dialog(&mut self, d: rfd::FileDialog) -> Option<PathBuf> {
        d.save_file()
    }

    #[cfg(test)]
    fn run_save_dialog(&mut self, _: rfd::FileDialog) -> Option<PathBuf> {
        self.save_dialogs += 1;
        None
    }

    /// What saving in format `f` would lose, in words (empty when nothing is lost).
    pub fn save_losses(&self, f: Format) -> Vec<String> {
        let mut v = Vec::new();
        if !f.supports_layers() && self.doc.layers.len() > 1 {
            v.push(format!("The {} layers will be flattened into one picture. Save as a Paint project to keep them.", self.doc.layers.len()));
        }
        if !f.supports_alpha() && !self.doc.background_visible {
            v.push("This format has no transparency: see-through areas become white.".into());
        }
        if f == Format::Gif {
            v.push("GIF pictures have at most 256 colors, so other colors are approximated.".into());
        }
        if f == Format::Ico && self.doc.width.max(self.doc.height) > 256 {
            v.push(format!("Icons are at most 256 × 256 pixels, so this {} × {} picture will be scaled down.", self.doc.width, self.doc.height));
        }
        v
    }

    /// Save `job`, first asking when the format loses something (layers, transparency, colors,
    /// size) and the user wants to be warned, or for the JPEG quality when `ask_quality`.
    /// Returns true when it was saved now; false if it failed or a dialog took over.
    pub fn save_job(&mut self, job: SaveJob, ask_quality: bool) -> bool {
        let notes = self.save_losses(job.format);
        let ask_quality = ask_quality && job.format == Format::Jpeg;
        let accepted = self.losses_accepted.as_ref().is_some_and(|(p, f)| *p == job.path && *f == job.format);
        if ask_quality || (!notes.is_empty() && self.settings.warn_before_lossy_save && !accepted) {
            self.dialog = Some(Dialog::save_options(self, job, notes, ask_quality));
            return false;
        }
        self.finish_save(&job, true)
    }

    /// Write `job` now. `toast_losses` reports what the format dropped (when nobody was asked).
    pub fn finish_save(&mut self, job: &SaveJob, toast_losses: bool) -> bool {
        let losses = if toast_losses { self.save_losses(job.format) } else { Vec::new() };
        if !self.save_to(&job.path, job.format) {
            return false;
        }
        let name = job.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(original) = &job.copy_of {
            self.notify(format!("Saved a copy as “{name}”. “{original}” is unchanged."));
        } else if let Some(first) = losses.first() {
            self.notify(format!("Saved “{name}”. {first}"));
        }
        true
    }

    /// Write the document to `path` as `f`, with no questions asked.
    pub fn save_to(&mut self, path: &Path, f: Format) -> bool {
        let opts = io::SaveOptions { jpeg_quality: self.settings.jpeg_quality };
        match io::save_with(&self.doc, path, f, &opts) {
            Ok(()) => {
                self.doc.path = Some(path.to_path_buf());
                self.doc.saved_here = true;
                self.doc.file_size = std::fs::metadata(path).ok().map(|m| m.len());
                self.history.mark_saved();
                self.settings.add_recent(path.to_path_buf());
                self.settings.note_saved(path);
                self.persist_settings();
                true
            }
            Err(e) => {
                self.error(format!("Couldn't save {}.\n{e:#}", path.display()));
                false
            }
        }
    }

    /// Paste a picture from a file as a floating selection ("Import to canvas").
    pub fn import_file(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("All picture files", io::OPEN_EXTENSIONS).pick_file() else { return };
        match io::load_pixmap(&p) {
            Ok(px) => self.paste_pixmap(px),
            Err(e) => self.error(format!("{e:#}")),
        }
    }

    // ------------------------------------------------------------------ edit commands

    pub fn can_undo(&self) -> bool {
        self.history.can_undo() || self.shape.is_some() || self.text.is_some() || self.selection.as_ref().is_some_and(|s| s.is_lifted())
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo() || self.text.as_ref().is_some_and(|t| t.can_redo_edit())
    }

    /// "Undo" and what `undo` would take back, if that has a name.
    pub fn undo_title(&self) -> String {
        let label = match &self.selection {
            // Typing, or an object that isn't drawn yet.
            _ if self.shape.is_some() || self.text.is_some() => None,
            // Pasted, moved or changed, and not put down yet: not in the history either.
            Some(s) if s.is_lifted() => Some(s.action),
            _ => self.history.undo_label(),
        };
        label.map(|l| format!("Undo {l}")).unwrap_or_else(|| "Undo".into())
    }

    pub fn redo_title(&self) -> String {
        self.history.redo_label().map(|l| format!("Redo {l}")).unwrap_or_else(|| "Redo".into())
    }

    pub fn undo(&mut self) {
        if self.stroke.is_some() {
            return; // mid-stroke: the pending patch would no longer match the layer
        }
        // Inside a text box, Ctrl+Z first takes back the typing, a word at a time.
        if let Some(t) = self.text.as_mut() {
            if t.undo_edit() {
                self.invalidate_text();
                return;
            }
        }
        if self.shape.is_some() || self.text.is_some() {
            // Discard the uncommitted object, like Paint's first Ctrl+Z.
            if let Some(s) = self.shape.take() {
                self.invalidate(s.bounds());
            }
            self.invalidate_text();
            self.text = None;
            self.restored_text = None;
            return;
        }
        if let Some(s) = self.selection.take() {
            if s.is_lifted() {
                // Put the pixels back by finishing the patch, then undo it.
                self.selection = Some(s);
                self.commit_selection();
            }
        }
        let before = (self.doc.width, self.doc.height);
        if let Some(label) = self.history.undo(&mut self.doc) {
            self.announce(format!("Undo {label}"));
            self.after_history(before);
            // Undoing "Draw text" makes the text editable again instead of losing it.
            if let Some(r) = self.history.redo_tag::<TextRecord>().cloned() {
                self.reopen_text(r);
            }
        }
    }

    pub fn redo(&mut self) {
        if self.stroke.is_some() {
            return;
        }
        // Inside a text box, redo first puts back typing that undo took away.
        if let Some(t) = self.text.as_mut() {
            if t.redo_edit() {
                self.invalidate_text();
                return;
            }
        }
        // A text box brought back by undo and left as it was: redo draws it again (dropping the
        // box) rather than committing it as a new step, which would clear the redo stack.
        if self.history.redo_tag::<TextRecord>().is_some()
            && self.text.as_ref().zip(self.restored_text.as_ref()).is_some_and(|(t, orig)| t.text == *orig)
        {
            self.invalidate_text();
            self.text = None;
            self.restored_text = None;
        }
        // Nothing to redo while writing: leave the text box open rather than drawing it.
        if self.text.as_ref().is_some_and(|t| !t.text.trim().is_empty()) {
            return;
        }
        self.commit_pending();
        let before = (self.doc.width, self.doc.height);
        if let Some(label) = self.history.redo(&mut self.doc) {
            self.announce(format!("Redo {label}"));
            self.after_history(before);
        }
    }

    fn after_history(&mut self, before: (u32, u32)) {
        // A pixel patch only redraws its rectangle; structural changes redraw everything.
        match self.history.last_rect {
            Some(r) if before == (self.doc.width, self.doc.height) => self.invalidate(r),
            _ => self.invalidate_all(),
        }
        if before != (self.doc.width, self.doc.height) {
            self.canvas.resize_drag = None;
        }
    }

    pub fn copy(&mut self) {
        let img = if let Some(t) = &self.text {
            if let Some(s) = t.selected_text() {
                let _ = io::clipboard_set_text(s);
            }
            return;
        } else if let Some(s) = &self.selection {
            match &s.content {
                Some(c) => {
                    if s.is_transformed() {
                        raster::resize_nearest(c, s.dest.w as u32, s.dest.h as u32)
                    } else {
                        c.clone()
                    }
                }
                None => s.extract(&self.doc.active_layer().pixels),
            }
        } else {
            return;
        };
        match io::clipboard_set_image(&img) {
            Ok(()) => self.announce("Copied"),
            Err(e) => self.error(format!("Couldn't copy to the clipboard.\n{e}")),
        }
    }

    pub fn cut(&mut self) {
        if let Some(t) = self.text.as_mut() {
            if let Some(s) = t.selected_text() {
                let _ = io::clipboard_set_text(s);
                t.backspace(); // removes the selected range
                self.invalidate_text();
            }
            return;
        }
        if self.selection.is_none() {
            return;
        }
        self.copy();
        self.delete_selection();
        self.announce("Cut");
    }

    pub fn delete_selection(&mut self) {
        if let Some(s) = self.selection.take() {
            if s.is_lifted() {
                // Content already off the layer: just drop it.
                self.history.end_selection(&self.doc, "Delete");
            } else {
                self.history.edit_rect(&mut self.doc, "Delete", s.src, |layer| crate::selection::clear_region(layer, s.src, s.mask.as_ref()));
            }
            self.invalidate(s.dest.union(&s.src).inflate(2));
            self.announce("Deleted");
        }
    }

    pub fn paste(&mut self) {
        if let Some(t) = self.text.as_mut() {
            if let Ok(s) = io::clipboard_get_text() {
                t.insert(&s);
            }
            return;
        }
        match io::clipboard_get_image() {
            Ok(Some(p)) => self.paste_pixmap(p),
            Ok(None) => self.notify("There's no picture on the clipboard."),
            Err(e) => self.error(format!("Couldn't paste.\n{e}")),
        }
    }

    /// Paste as a floating selection at the top-left of the visible canvas, growing the canvas
    /// if the picture is larger (as Paint does).
    pub fn paste_pixmap(&mut self, p: tiny_skia::Pixmap) {
        let max = crate::doc::MAX_DIM;
        if p.width() > max || p.height() > max {
            self.error(format!("The picture is too large to paste ({} × {}).", p.width(), p.height()));
            return;
        }
        self.commit_pending();
        self.set_tool(Tool::Select);
        if p.width() > self.doc.width || p.height() > self.doc.height {
            let (w, h) = (p.width().max(self.doc.width), p.height().max(self.doc.height));
            self.history.doc_edit(&mut self.doc, "Resize", |d| d.resize_canvas(w, h));
            self.invalidate_all();
        }
        let (vx, vy) = self.canvas.visible_origin;
        let x = vx.clamp(0, self.doc.width.saturating_sub(p.width()) as i32);
        let y = vy.clamp(0, self.doc.height.saturating_sub(p.height()) as i32);
        self.history.begin_selection(&self.doc);
        let mut s = Selection::floating(p, x, y);
        s.action = "Paste";
        self.invalidate(s.dest);
        self.selection = Some(s);
        self.announce("Pasted");
        let shift = if cfg!(target_os = "macos") { "⇧" } else { "Shift" };
        self.notify(format!("Drag the handles to resize (hold {shift} to keep proportions), or use Resize and skew to resize by numbers."));
    }

    pub fn select_all(&mut self) {
        if let Some(t) = self.text.as_mut() {
            t.select_all();
            return;
        }
        self.commit_pending();
        self.set_tool(Tool::Select);
        // A marquee is drawn over the canvas; the picture itself doesn't change.
        self.selection = Some(Selection::rect(self.doc.bounds()));
        self.announce("Selected all");
    }

    pub fn invert_selection(&mut self) {
        self.commit_shape();
        self.commit_text();
        let Some(s) = self.selection.take() else {
            self.select_all();
            return;
        };
        let mut s = s;
        if s.is_lifted() {
            let key = self.transparent_key();
            if let Some(r) = s.commit(&mut self.doc, key) {
                self.invalidate(r.inflate(2));
            }
            self.history.end_selection(&self.doc, s.action);
        }
        self.selection = s.inverted(self.doc.width, self.doc.height);
        self.announce("Selection inverted");
    }

    pub fn crop(&mut self) {
        self.commit_shape();
        self.commit_text();
        let Some(mut s) = self.selection.take() else { return };
        // Crop keeps the selected pixels of every layer; floating content goes on the active one.
        if s.is_lifted() {
            let key = self.transparent_key();
            s.commit(&mut self.doc, key);
            self.history.end_selection(&self.doc, s.action);
        }
        let r = s.dest.clamp_to(self.doc.width, self.doc.height);
        if r.is_empty() {
            return;
        }
        // A free-form (or inverted) selection keeps its shape when merely moved; a stretched one
        // has been baked into a plain rectangle by the commit above.
        let same_size = (s.dest.w, s.dest.h) == (s.src.w, s.src.h);
        let mask = s.mask.as_ref().filter(|_| same_size).and_then(|m| crate::selection::sub_mask(m, r.x - s.dest.x, r.y - s.dest.y, r.w, r.h));
        self.history.doc_edit(&mut self.doc, "Crop", |d| {
            d.transform_all(|p| {
                let mut c = raster::copy_rect(p, r);
                if let Some(m) = &mask {
                    crate::selection::apply_mask(&mut c, m);
                }
                c
            });
        });
        self.invalidate_all();
        self.announce(format!("Cropped to {} × {} pixels", r.w, r.h));
    }

    /// Apply a pixel transform to the selection if there is one, otherwise the whole image.
    fn image_op(&mut self, label: &'static str, f: impl Fn(&tiny_skia::Pixmap) -> tiny_skia::Pixmap) {
        self.commit_shape();
        self.commit_text();
        self.announce(label);
        if self.selection.is_some() {
            self.lift_selection();
            if let Some(s) = self.selection.as_mut() {
                let before = s.dest;
                s.action = label;
                s.map_content(&f);
                let after = s.dest;
                self.invalidate(before.union(&after).inflate(2));
            }
            return;
        }
        self.history.doc_edit(&mut self.doc, label, |d| d.transform_all(&f));
        self.invalidate_all();
    }

    pub fn rotate(&mut self, degrees: f32) {
        let q = degrees.rem_euclid(360.0);
        // The canvas (or the selection) grows to fit the rotated picture; keep it within the size
        // limit, or the pixel buffer couldn't be allocated.
        let (w, h) = match &self.selection {
            Some(s) => (s.dest.w as f32, s.dest.h as f32),
            None => (self.doc.width as f32, self.doc.height as f32),
        };
        let (s, c) = (q.to_radians().sin().abs(), q.to_radians().cos().abs());
        if (w * c + h * s).max(w * s + h * c) > crate::doc::MAX_DIM as f32 + 0.5 {
            self.error("The rotated picture would be too large.");
            return;
        }
        if (q % 90.0).abs() < 1e-3 {
            let quarters = (q / 90.0).round() as u32;
            self.image_op("Rotate", move |p| raster::rotate_quarter(p, quarters));
        } else {
            let smooth = self.settings.smooth_resize;
            self.image_op("Rotate", move |p| raster::rotate_any(p, q, smooth));
        }
    }

    pub fn flip(&mut self, horizontal: bool) {
        if horizontal {
            self.image_op("Horizontal flip", raster::flip_h);
        } else {
            self.image_op("Vertical flip", raster::flip_v);
        }
    }

    pub fn invert_colors(&mut self) {
        self.image_op("Invert colors", |p| {
            let mut q = p.clone();
            raster::invert(&mut q);
            q
        });
    }

    /// Resize and/or skew the selection, or the whole picture. `smooth` interpolates; otherwise
    /// pixels are repeated or dropped (nearest-neighbour), keeping hard edges and exact colours.
    pub fn resize_image(&mut self, w: u32, h: u32, skew_h: f32, skew_v: f32, smooth: bool) {
        let (w, h) = (w.clamp(1, crate::doc::MAX_DIM), h.clamp(1, crate::doc::MAX_DIM));
        let (sw, sh) = raster::skewed_size(w, h, skew_h, skew_v);
        if sw.max(sh) > crate::doc::MAX_DIM as f32 {
            self.error("The skewed picture would be too large. Try a smaller angle.");
            return;
        }
        // Select all (an unmoved, unmasked selection of the whole canvas) resizes the picture
        // itself; any other selection, including an inverted one, resizes just its content.
        if self.selection.as_ref().is_some_and(|s| s.is_lifted() || s.src != self.doc.bounds() || s.mask.is_some()) {
            self.lift_selection();
            if let Some(s) = self.selection.as_mut() {
                let before = s.dest;
                s.action = if skew_h != 0.0 || skew_v != 0.0 { "Skew" } else { "Resize" };
                s.map_content(|p| {
                    let r = raster::resize_with(p, w, h, smooth);
                    if skew_h != 0.0 || skew_v != 0.0 { raster::skew(&r, skew_h, skew_v, smooth) } else { r }
                });
                let after = s.dest;
                self.invalidate(before.union(&after).inflate(2));
            }
            return;
        }
        self.selection = None;
        self.commit_shape();
        self.commit_text();
        let label = if skew_h != 0.0 || skew_v != 0.0 { "Skew" } else { "Resize" };
        self.history.doc_edit(&mut self.doc, label, |d| {
            d.transform_all(|p| {
                let r = raster::resize_with(p, w, h, smooth);
                if skew_h != 0.0 || skew_v != 0.0 { raster::skew(&r, skew_h, skew_v, smooth) } else { r }
            })
        });
        self.invalidate_all();
    }

    pub fn clear_image(&mut self) {
        self.commit_pending();
        self.history.doc_edit(&mut self.doc, "Clear", |d| {
            for l in &mut d.layers {
                l.pixels_mut().fill(tiny_skia::Color::TRANSPARENT);
            }
        });
        self.invalidate_all();
    }

    // ------------------------------------------------------------------ layers

    pub fn add_layer(&mut self) {
        self.commit_pending();
        let name = self.doc.next_layer_name();
        self.history.doc_edit(&mut self.doc, "Insert layer", |d| {
            let l = crate::doc::Layer::new(name, d.width, d.height);
            d.layers.insert(d.active + 1, l);
            d.active += 1;
        });
        self.invalidate_all();
    }

    pub fn duplicate_layer(&mut self) {
        self.commit_pending();
        self.history.doc_edit(&mut self.doc, "Duplicate layer", |d| {
            let mut l = d.layers[d.active].clone();
            l.name = format!("{} copy", l.name);
            d.layers.insert(d.active + 1, l);
            d.active += 1;
        });
        self.invalidate_all();
    }

    pub fn delete_layer(&mut self) {
        self.commit_pending();
        if self.doc.layers.len() <= 1 {
            self.history.doc_edit(&mut self.doc, "Remove layer", |d| d.layers[0].pixels_mut().fill(tiny_skia::Color::TRANSPARENT));
        } else {
            self.history.doc_edit(&mut self.doc, "Remove layer", |d| {
                d.layers.remove(d.active);
                d.active = d.active.saturating_sub(1).min(d.layers.len() - 1);
            });
        }
        self.invalidate_all();
    }

    pub fn merge_down(&mut self) {
        self.commit_pending();
        if self.doc.active == 0 {
            return;
        }
        self.history.doc_edit(&mut self.doc, "Collapse layer", |d| d.merge_down(d.active));
        self.invalidate_all();
    }

    pub fn move_layer(&mut self, up: bool) {
        self.commit_pending();
        let i = self.doc.active;
        let j = if up { i + 1 } else { i.wrapping_sub(1) };
        if j >= self.doc.layers.len() {
            return;
        }
        self.history.doc_edit(&mut self.doc, "Move layer", |d| {
            d.layers.swap(i, j);
            d.active = j;
        });
        self.invalidate_all();
    }

    pub fn toggle_layer_visibility(&mut self, i: usize) {
        if i >= self.doc.layers.len() {
            return;
        }
        self.commit_pending();
        self.history.doc_edit(&mut self.doc, "Change layer visibility", |d| d.layers[i].visible = !d.layers[i].visible);
        self.invalidate_all();
    }

    pub fn select_layer(&mut self, i: usize) {
        if i != self.doc.active && i < self.doc.layers.len() {
            self.commit_pending();
            self.doc.active = i;
        }
    }

    pub fn flatten_layers(&mut self) {
        self.commit_pending();
        if self.doc.layers.len() < 2 {
            return;
        }
        self.history.doc_edit(&mut self.doc, "Flatten", |d| {
            let mut base = raster::new_pixmap(d.width, d.height);
            for l in d.layers.iter().filter(|l| l.visible) {
                raster::draw_over(&mut base, &l.pixels, 0, 0);
            }
            d.layers = vec![crate::doc::Layer { name: "Layer 1".into(), visible: true, pixels: base.into() }];
            d.active = 0;
        });
        self.invalidate_all();
    }

    pub fn set_background_visible(&mut self, v: bool) {
        // A floating selection must land first, or the snapshot would record its hole.
        self.commit_pending();
        self.history.doc_edit(&mut self.doc, "Change background visibility", |d| d.background_visible = v);
        self.invalidate_all();
    }

    // ------------------------------------------------------------------ view

    pub fn zoom_in(&mut self, at: Option<egui::Pos2>) {
        let z = ZOOM_LEVELS.iter().copied().find(|&z| z > self.zoom * 1.001).unwrap_or(self.zoom);
        self.zoom_request = Some(match at {
            Some(p) => ZoomRequest::At(z, p),
            None => ZoomRequest::To(z),
        });
    }

    pub fn zoom_out(&mut self, at: Option<egui::Pos2>) {
        let z = ZOOM_LEVELS.iter().rev().copied().find(|&z| z < self.zoom * 0.999).unwrap_or(self.zoom);
        self.zoom_request = Some(match at {
            Some(p) => ZoomRequest::At(z, p),
            None => ZoomRequest::To(z),
        });
    }

    pub fn adjust_size(&mut self, delta: f32) {
        if let Some(k) = self.tool.size_kind(&self.settings) {
            let s = self.settings.size(k);
            let step = if s >= 20.0 { 2.0 } else { 1.0 };
            self.settings.set_size(k, s + delta * step);
            let v = self.settings.size(k);
            self.notify(format!("Size {v:.0} px"));
            self.announce(format!("Size {} to {v:.0} pixels", if delta > 0.0 { "increased" } else { "decreased" }));
        } else if self.tool == Tool::Shape {
            self.settings.shape_size = (self.settings.shape_size + delta).clamp(1.0, 50.0);
            if let Some(s) = self.shape.as_mut() {
                s.params.size = self.settings.shape_size;
            }
        }
    }

    // ------------------------------------------------------------------ rendering

    /// Collect everything floating above the active layer.
    fn overlay_rect(&self) -> Rect {
        // Strokes report their own dirty rectangles from `Stroke::finish`.
        let mut r = Rect::new(0, 0, 0, 0);
        if let Some(s) = &self.shape {
            r = r.union(&s.bounds());
        }
        if let Some(s) = &self.selection {
            if s.is_lifted() && !self.selection_drawn_separately() {
                r = r.union(&s.dest.union(&s.src).inflate(1));
            }
        }
        if let Some(t) = &self.text {
            r = r.union(&Rect::new(t.x as i32 - 1, t.y as i32 - 1, t.w as i32 + 3, t.h as i32 + 3));
        }
        r
    }

    fn overlay_state(&self) -> OverlayState {
        let s = &self.settings;
        let background = s.text.fill_background.then_some(s.secondary);
        OverlayState {
            shape: self.shape.as_ref().map(|s| s.key()),
            selection: self
                .selection
                .as_ref()
                .filter(|s| s.is_lifted() && !self.selection_drawn_separately())
                .map(|s| (s.version, s.dest, self.transparent_key())),
            text: self
                .text
                .as_ref()
                .map(|t| (t.x.round() as i32, t.y.round() as i32, t.key(&s.text, s.primary, background, self.doc.dpi, s.smooth_edges))),
        }
    }

    /// A floating selection on the top-most visible layer is drawn as its own texture so that
    /// moving it doesn't recomposite the canvas every frame.
    pub fn selection_drawn_separately(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| {
            s.content.as_ref().is_some_and(|c| c.width() <= self.max_side && c.height() <= self.max_side)
        }) && self.doc.layers.iter().skip(self.doc.active + 1).all(|l| !l.visible)
    }

    pub fn selection_texture(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        let key = self.transparent_key();
        let s = self.selection.as_mut()?;
        s.prepare(key);
        let v = s.version;
        if self.sel_tex.as_ref().map(|(ver, _)| *ver) != Some(v) {
            let p = s.display_pixels(key)?;
            let img = ColorImage::from_rgba_premultiplied([p.width() as usize, p.height() as usize], p.data());
            let opts = TextureOptions { magnification: egui::TextureFilter::Nearest, ..TextureOptions::LINEAR };
            self.sel_tex = Some((v, ctx.load_texture("selection", img, opts)));
        }
        self.sel_tex.as_ref().map(|(_, t)| t.clone())
    }

    /// Bring the canvas textures up to date with everything that changed since last frame.
    pub fn update_canvas(&mut self, ctx: &egui::Context) {
        let size = (self.doc.width, self.doc.height);
        let side = (ctx.input(|i| i.max_texture_side).min(crate::doc::MAX_DIM as usize) as u32).max(256);
        if self.tiles.is_empty() || self.tex_size != size || self.max_side != side {
            self.tiles.clear();
            self.tex_size = size;
            self.max_side = side;
            self.full_dirty = true;
        }
        let state = self.overlay_state();
        if state != self.overlay_state {
            self.overlay_state = state;
            let cur = self.overlay_rect();
            let prev = self.prev_overlay;
            self.invalidate(prev.union(&cur));
            self.prev_overlay = cur;
        }
        let region = if self.full_dirty { self.doc.bounds() } else { self.dirty.clamp_to(size.0, size.1) };
        if !region.is_empty() {
            // Gather overlays.
            let key = self.transparent_key();
            if let Some(s) = self.selection.as_mut() {
                s.prepare(key);
            }
            let (dw, dh) = (self.doc.width, self.doc.height);
            let separate = self.selection_drawn_separately();
            let mut ovs: Vec<Overlay> = Vec::new();
            if let Some(s) = &self.stroke {
                ovs.push(Overlay { pixmap: &s.stroke.out, x: 0, y: 0, opacity: s.stroke.opacity, erase: s.stroke.is_eraser(), transform: None });
            }
            if let Some(sh) = self.shape.as_mut() {
                ovs.extend(sh.overlays(dw, dh));
            }
            if let Some(sel) = self.selection.as_ref().filter(|_| !separate) {
                if let Some(o) = sel.overlay(key) {
                    ovs.push(o);
                }
            }
            if let Some(t) = self.text.as_mut() {
                let bg = self.settings.text.fill_background.then_some(self.settings.secondary);
                let (x, y) = (t.x.round() as i32, t.y.round() as i32);
                let px = t.render(&mut self.text_engine, &self.settings.text, self.settings.primary, bg, self.doc.dpi, self.settings.smooth_edges);
                ovs.push(Overlay { pixmap: px, x, y, opacity: 1.0, erase: false, transform: None });
            }
            let opts = TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                minification: egui::TextureFilter::Linear,
                wrap_mode: egui::TextureWrapMode::ClampToEdge,
                mipmap_mode: None,
            };
            let image = |doc: &Document, r: Rect| {
                // Straight into the texture's memory: both hold premultiplied RGBA.
                let mut pixels = vec![egui::Color32::TRANSPARENT; r.w as usize * r.h as usize];
                let px: &mut [raster::Px] = bytemuck::cast_slice_mut(&mut pixels);
                doc.composite_into(px, r, &ovs);
                // Black-and-white mode shows what saving will write.
                if doc.monochrome {
                    raster::bands(px, r.w as usize, |_, band| raster::monochrome(band));
                }
                ColorImage::new([r.w as usize, r.h as usize], pixels)
            };
            if self.tiles.is_empty() {
                let step = side as usize;
                for y in (0..dh).step_by(step) {
                    for x in (0..dw).step_by(step) {
                        let rect = Rect::new(x as i32, y as i32, side.min(dw - x) as i32, side.min(dh - y) as i32);
                        let tex = ctx.load_texture("canvas", image(&self.doc, rect), opts);
                        self.tiles.push(Tile { rect, tex });
                    }
                }
            } else {
                for t in &mut self.tiles {
                    let r = region.intersect(&t.rect);
                    if r == t.rect {
                        t.tex.set(image(&self.doc, r), opts);
                    } else if !r.is_empty() {
                        t.tex.set_partial([(r.x - t.rect.x) as usize, (r.y - t.rect.y) as usize], image(&self.doc, r), opts);
                    }
                }
            }
        }
        self.full_dirty = false;
        self.dirty = Rect::new(0, 0, 0, 0);
    }

    /// The canvas textures and the document rectangle each one covers.
    pub fn canvas_tiles(&self) -> Vec<(Rect, egui::TextureId)> {
        self.tiles.iter().map(|t| (t.rect, t.tex.id())).collect()
    }

    pub fn thumbnail_texture(&mut self, ctx: &egui::Context) -> TextureHandle {
        if self.thumb_tex.is_none() || self.thumb_gen != self.history.generation {
            let s = (256.0 / self.doc.width.max(self.doc.height) as f32).min(1.0);
            let t = self.doc.thumbnail(((self.doc.width as f32 * s) as u32).max(1), ((self.doc.height as f32 * s) as u32).max(1));
            let img = ColorImage::from_rgba_premultiplied([t.width() as usize, t.height() as usize], t.data());
            match self.thumb_tex.as_mut() {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => self.thumb_tex = Some(ctx.load_texture("thumb", img, TextureOptions::LINEAR)),
            }
            self.thumb_gen = self.history.generation;
        }
        self.thumb_tex.clone().unwrap()
    }

    pub fn layer_thumbnails(&mut self, ctx: &egui::Context) {
        if self.layer_thumbs_gen == self.history.generation && self.layer_thumbs.len() == self.doc.layers.len() {
            return;
        }
        self.layer_thumbs_gen = self.history.generation;
        let s = (64.0 / self.doc.width.max(self.doc.height) as f32).min(1.0);
        let (tw, th) = (((self.doc.width as f32 * s) as u32).max(1), ((self.doc.height as f32 * s) as u32).max(1));
        // Sampled, not resized from full size: cheap enough to redo after every edit. Existing
        // textures are updated in place.
        let mut old = std::mem::take(&mut self.layer_thumbs).into_iter();
        for (i, l) in self.doc.layers.iter().enumerate() {
            let t = raster::thumbnail(&l.pixels, tw, th);
            let img = ColorImage::from_rgba_premultiplied([tw as usize, th as usize], t.data());
            let tex = match old.next().flatten() {
                Some(mut tex) => {
                    tex.set(img, TextureOptions::LINEAR);
                    tex
                }
                None => ctx.load_texture(format!("layer{i}"), img, TextureOptions::LINEAR),
            };
            self.layer_thumbs.push(Some(tex));
        }
    }

    pub fn checker_texture(&mut self, ctx: &egui::Context) -> TextureHandle {
        if self.checker.is_none() {
            let (a, b) = if self.palette.dark { (70u8, 90u8) } else { (255u8, 214u8) };
            let mut img = ColorImage::filled([16, 16], egui::Color32::WHITE);
            for y in 0..16 {
                for x in 0..16 {
                    let v = if (x / 8 + y / 8) % 2 == 0 { a } else { b };
                    img.pixels[y * 16 + x] = egui::Color32::from_gray(v);
                }
            }
            let opts = TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
            self.checker = Some(ctx.load_texture("checker", img, opts));
        }
        self.checker.clone().unwrap()
    }

    // ------------------------------------------------------------------ frame

    pub fn persist_settings(&mut self) {
        if !self.ephemeral {
            self.settings.save();
        }
    }

    /// Keep the window size, maximised state and current tool in the settings, so the next
    /// start looks the same.
    fn remember_window(&mut self, ctx: &egui::Context) {
        let (inner, maximized, fullscreen, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.maximized.unwrap_or(false), v.fullscreen.unwrap_or(false), v.minimized.unwrap_or(false))
        });
        if let Some(r) = inner.filter(|_| !fullscreen && !minimized) {
            let w = match self.settings.window {
                // Keep the size from before maximising, so un-maximising next time restores it.
                Some(old) if maximized => crate::settings::WindowState { maximized, ..old },
                _ => crate::settings::WindowState { width: r.width(), height: r.height(), maximized },
            };
            self.settings.window = Some(w);
        }
        let t = if matches!(self.tool, Tool::Picker | Tool::Magnifier) { self.prev_tool } else { self.tool };
        let name = format!("{t:?}");
        if self.settings.last_tool.as_deref() != Some(name.as_str()) {
            self.settings.last_tool = Some(name);
        }
    }

    /// Open more pictures than this window can hold: each extra one gets its own window.
    fn open_extra_windows(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        for f in files {
            if let Err(e) = crate::platform::open_new_window(Some(&f)) {
                self.error(format!("Couldn't open {} in a new window.\n{e:#}", f.display()));
                break;
            }
        }
    }

    /// Print the picture as it is now, without freezing the window while CUPS takes the job.
    pub fn print_in_background(&mut self, opts: crate::platform::PrintOptions) {
        let mut flat = self.doc.flatten();
        if self.doc.monochrome {
            raster::to_monochrome(&mut flat);
        }
        let (title, dpi) = (self.doc.title(), self.doc.dpi);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = crate::platform::print(&flat, &title, dpi, &opts).map_err(|e| format!("Couldn't print.\n{e:#}"));
            let _ = tx.send(r);
        });
        self.background.push((rx, "Sent to the printer.".into()));
        self.notify("Printing…");
    }

    /// Report work that finished on other threads.
    fn poll_background(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        self.background.retain(|(rx, ok)| match rx.try_recv() {
            Ok(r) => {
                done.push(r.map(|_| ok.clone()));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            match r {
                Ok(msg) => self.notify(msg),
                Err(e) => self.error(e),
            }
        }
        if !self.background.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// Bring back a picture left unsaved by a window that crashed. It comes back unsaved, with its
    /// original file name (if it had one), and is secured in this window's recovery slot at once.
    pub fn restore_recovered(&mut self, entry: &crate::recovery::Entry) {
        match io::load_project(&entry.project) {
            Ok(mut doc) => {
                self.reset_interaction();
                doc.path = entry.meta.original.clone();
                doc.saved_here = false;
                doc.file_size = None;
                self.doc = doc;
                self.history.clear();
                self.history.mark_unsaved();
                self.invalidate_all();
                self.zoom_request = Some(ZoomRequest::Fit);
                if let Some(r) = self.recovery.as_mut() {
                    r.write_now(&self.doc, self.history.generation);
                }
                entry.discard();
                self.notify(format!("Recovered “{}”. Save it to keep it.", entry.meta.title));
            }
            Err(e) => self.error(format!("Couldn't recover “{}”.\n{e:#}", entry.meta.title)),
        }
    }

    /// Restore a recovered picture in a window of its own.
    pub fn restore_in_new_window(&mut self, entry: &crate::recovery::Entry) {
        let r = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--recover").arg(&entry.project).spawn());
        match r {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => self.error(format!("Couldn't open a new window.\n{e}")),
        }
    }

    /// Whether this window holds nothing worth keeping (a fresh, untouched picture).
    pub fn is_pristine(&self) -> bool {
        self.doc.path.is_none() && !self.history.is_dirty() && !self.history.can_undo()
    }

    fn tick_recovery(&mut self, ctx: &egui::Context) {
        // A lifted selection has left a hole in its layer; wait until it lands.
        let lifted = self.selection.as_ref().is_some_and(|s| s.is_lifted());
        if let Some(r) = self.recovery.as_mut().filter(|_| !lifted) {
            // Frames are only drawn when something happens: make sure of one when the copy is due.
            if let Some(wait) = r.tick(&self.doc, self.history.generation, self.history.is_dirty()) {
                ctx.request_repaint_after(wait);
            }
        }
    }

    pub fn new_window(&mut self) {
        if let Err(e) = crate::platform::open_new_window(None) {
            self.error(format!("Couldn't open a new window.\n{e:#}"));
        }
    }

    fn window_title(&self) -> String {
        format!("{}{} - Paint", if self.history.is_dirty() { "*" } else { "" }, self.doc.title())
    }
}

/// A save that may have to stop and ask first (see `PaintApp::save_job`).
pub struct SaveJob {
    pub path: PathBuf,
    pub format: Format,
    /// What the "save changes?" prompt was about to do once saved.
    pub after: Option<After>,
    /// Saving a copy of this (the opened picture's name), for the confirmation message.
    pub copy_of: Option<String>,
}

impl SaveJob {
    pub fn new(path: PathBuf, format: Format, after: Option<After>) -> Self {
        SaveJob { path, format, after, copy_of: None }
    }
}

/// File name for an edited copy of `p` that doesn't exist yet, next to it:
/// "photo.jpg" → "photo (edited).jpg", then "photo (edited 2).jpg", ...
pub fn copy_name(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (1..)
        .map(|n| if n == 1 { format!("{stem} (edited){ext}") } else { format!("{stem} (edited {n}){ext}") })
        .find(|name| !p.with_file_name(name).exists())
        .unwrap()
}

/// While an ordinary text field (a layer name, a hex colour, ...) has focus, turn ⌘/Ctrl+X/C/V
/// (and dedicated Cut/Copy/Paste keys) into the `Cut`/`Copy`/`Paste` events egui's text fields
/// expect, as egui-winit would with `clipboard_shortcuts` on: standard text editing, not one of
/// the app's shortcuts. Everywhere else those keys are free for the user's own shortcuts.
fn clipboard_keys_to_events(ctx: &egui::Context, raw: &mut egui::RawInput) {
    if !ctx.text_edit_focused() {
        return;
    }
    use egui::{Event, Key};
    let is_clip = |key: Key, m: &egui::Modifiers| {
        matches!(key, Key::Cut | Key::Copy | Key::Paste) || (m.command_only() && matches!(key, Key::X | Key::C | Key::V))
    };
    if !raw.events.iter().any(|e| matches!(e, Event::Key { key, modifiers, .. } if is_clip(*key, modifiers))) {
        return;
    }
    let events = std::mem::take(&mut raw.events);
    for e in events {
        match e {
            Event::Key { key, pressed, modifiers, .. } if is_clip(key, &modifiers) => {
                if !pressed {
                    continue;
                }
                raw.events.push(match key {
                    Key::X | Key::Cut => Event::Cut,
                    Key::C | Key::Copy => Event::Copy,
                    _ => Event::Paste(io::clipboard_get_text().unwrap_or_default().replace("\r\n", "\n")),
                });
            }
            other => raw.events.push(other),
        }
    }
}

/// Hand Undo, Copy, Paste, ... chosen from the menu bar to the ordinary text field that has the
/// keyboard, as the key presses or clipboard events it expects.
#[cfg(target_os = "macos")]
fn menu_to_text_field(ctx: &egui::Context, raw: &mut egui::RawInput) {
    if !ctx.text_edit_focused() {
        return;
    }
    use egui::{Event, Key, Modifiers};
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    for a in crate::macos::menu::take_edit_commands() {
        raw.events.push(match a {
            Action::Cut => Event::Cut,
            Action::Copy => Event::Copy,
            Action::Paste => Event::Paste(io::clipboard_get_text().unwrap_or_default().replace("\r\n", "\n")),
            Action::SelectAll => press(Key::A, cmd),
            Action::Undo => press(Key::Z, cmd),
            Action::Redo => press(Key::Z, cmd | Modifiers::SHIFT),
            _ => continue,
        });
    }
}

impl PaintApp {
    fn logic_frame(&mut self, ctx: &egui::Context) {
        // Window close: ask to save first.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !matches!(self.dialog, Some(Dialog::Unsaved { .. })) {
                // Any other dialog (properties, print, ...) gives way to the save prompt.
                self.dialog = None;
                self.request(After::Exit);
            }
        }
        if let Some(t) = self.pending_theme.take() {
            self.set_theme(ctx, t);
        }
        // Full screen can also be left without Paint's command (the green button on macOS, the
        // window manager): bring the tools back then too.
        let fullscreen = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);
        if self.was_fullscreen && !fullscreen {
            self.fullscreen = false;
        }
        self.was_fullscreen = fullscreen;
        // Follow the desktop's light/dark switch while "Use system setting" is selected.
        if self.settings.theme == ThemePref::System {
            if let Some(t) = ctx.system_theme() {
                if (t == egui::Theme::Dark) != self.palette.dark {
                    self.set_theme(ctx, ThemePref::System);
                }
            }
        }
        // Finder "Open With" / Dock drops, and ⌘Q with unsaved changes (see src/macos.rs).
        #[cfg(target_os = "macos")]
        {
            // Same as the window's close button: any other dialog gives way to the save prompt.
            if crate::macos::take_quit_request() && !self.allow_close && !matches!(self.dialog, Some(Dialog::Unsaved { .. })) {
                self.dialog = None;
                self.request(After::Exit);
                // A minimised window would hide the prompt, and Quit would seem to do nothing.
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            // A window holds one picture: the first file opens here, any others in new windows.
            // Files that arrive while a dialog is up wait in the queue until it closes.
            if self.dialog.is_none() {
                let mut files = crate::macos::take_open_requests().into_iter();
                if let Some(p) = files.next() {
                    self.open_extra_windows(files);
                    self.request(After::Open(Some(p)));
                }
            }
            crate::macos::set_unsaved(self.has_unsaved_work());
        }
        #[cfg(target_os = "macos")]
        self.run_menu_commands(ctx);
        if self.script.as_ref().is_some_and(|s| s.finished) {
            self.allow_close = true;
        }
        if !self.ephemeral {
            self.remember_window(ctx);
        }
        self.poll_background(ctx);
        self.tick_recovery(ctx);
        if self.allow_close {
            self.persist_settings();
            if let Some(r) = self.recovery.take() {
                r.finish();
            }
            io::clipboard_shutdown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Only when it changes: every viewport command schedules a repaint, so sending the
        // title each frame would keep the app redrawing forever while idle.
        let title = self.window_title();
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        // Files dropped onto the window open (or import when holding Ctrl).
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
        });
        let mut dropped = dropped.into_iter();
        if let Some(p) = dropped.next() {
            let extra: Vec<PathBuf> = dropped.collect();
            let import = ctx.input(|i| i.modifiers.command);
            if import {
                // One pasted picture floats at a time.
                if !extra.is_empty() {
                    self.notify("Only the first picture was imported.");
                }
                match io::load_pixmap(&p) {
                    Ok(px) => self.paste_pixmap(px),
                    Err(e) => self.error(format!("{e:#}")),
                }
            } else {
                if !extra.is_empty() {
                    self.open_extra_windows(extra);
                }
                self.request(After::Open(Some(p)));
            }
        }

        if let Some((_, t)) = &self.toast {
            if t.elapsed().as_secs_f32() > 3.0 {
                self.toast = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
    }

    fn ui_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        crate::ui::shortcuts::handle(self, &ctx);
        if !self.fullscreen {
            crate::ui::chrome::menu_bar(self, ui);
            crate::ui::toolbar::toolbar(self, ui);
            if self.settings.show_status_bar {
                crate::ui::chrome::status_bar(self, ui);
            }
            if self.settings.show_layers {
                crate::ui::chrome::layers_panel(self, ui);
            }
        }
        crate::ui::canvas::canvas(self, ui);
        crate::ui::dialogs::show(self, &ctx);
        crate::ui::chrome::toast(self, &ctx);
        crate::ui::chrome::announcer(self, &ctx);
        if self.show_thumbnail {
            crate::ui::chrome::thumbnail_window(self, &ctx);
        }
        self.field_had_keyboard = ctx.text_edit_focused();

        #[cfg(target_os = "macos")]
        if !self.ephemeral {
            crate::macos::menu::sync(self.menu_state(&ctx));
        }

        if let Some((path, frames)) = self.screenshot.as_mut() {
            *frames = frames.saturating_sub(1);
            if *frames == 1 {
                let path = path.clone();
                let done = self.screenshot_done.clone();
                let cb = egui::ScreenshotCallback::new(move |img| {
                    let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, rgba) {
                        let _ = buf.save(&path);
                    }
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                });
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
            }
            if self.screenshot_done.load(std::sync::atomic::Ordering::SeqCst) {
                self.allow_close = true;
            }
            ctx.request_repaint();
        }
    }

    /// Run what was chosen from the menu bar (see src/macos/menu.rs).
    #[cfg(target_os = "macos")]
    fn run_menu_commands(&mut self, ctx: &egui::Context) {
        use crate::macos::menu::{self, Choice, Command};
        let commands = menu::take_commands();
        if commands.is_empty() {
            return;
        }
        for c in commands {
            if matches!(c, Command::Run(Action::Minimize)) {
                crate::ui::shortcuts::run(self, ctx, Action::Minimize);
                continue;
            }
            if self.dialog.is_some() || self.allow_close {
                continue;
            }
            // The menu bar also works while the window is minimised: bring it back to show what
            // the command does.
            if ctx.input(|i| i.viewport().minimized) == Some(true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            match c {
                Command::Run(a) => crate::ui::shortcuts::run(self, ctx, a),
                Command::Choose(Choice::SaveAs(f)) => {
                    self.save_as(Some(f));
                }
                Command::Choose(Choice::Theme(pref)) => self.set_theme(ctx, pref),
                Command::OpenRecent(p) => self.request(After::Open(Some(p))),
            }
        }
        // `ui_frame` does this too, but doesn't run while other windows cover this one.
        menu::sync(self.menu_state(ctx));
    }

    #[cfg(target_os = "macos")]
    fn menu_state(&self, ctx: &egui::Context) -> crate::macos::menu::MenuState {
        let s = &self.settings;
        let text_selected = self.text.as_ref().is_some_and(|t| t.selected_text().is_some());
        let switches = [
            (Action::Rulers, s.show_rulers),
            (Action::Gridlines, s.show_grid),
            (Action::StatusBar, s.show_status_bar),
            (Action::Thumbnail, self.show_thumbnail),
            (Action::LayersPanel, s.show_layers),
            (Action::FullScreen, ctx.input(|i| i.viewport().fullscreen).unwrap_or(self.fullscreen)),
        ];
        crate::macos::menu::MenuState {
            dialog: self.dialog.is_some(),
            text_field: ctx.text_edit_focused(),
            recording: matches!(&self.dialog, Some(Dialog::ShortcutEditor(ed)) if ed.recording.is_some()),
            has_selection: self.selection.is_some(),
            can_copy: self.selection.is_some() || text_selected,
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            undo: self.undo_title(),
            redo: self.redo_title(),
            checked: switches.into_iter().filter(|x| x.1).map(|x| x.0).collect(),
            theme: s.theme,
            keys: s.shortcuts.clone(),
            recent: s.recent.clone(),
        }
    }

    /// Run one part of a frame; if it panics, copy the picture to the recovery slot before the
    /// crash carries on, so the work can be restored at the next start.
    fn guarded(&mut self, f: impl FnOnce(&mut PaintApp)) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        if let Err(panic) = r {
            if let Some(rec) = self.recovery.as_mut() {
                if self.history.is_dirty() {
                    rec.write_now(&self.doc, self.history.generation);
                }
            }
            std::panic::resume_unwind(panic);
        }
    }
}

impl eframe::App for PaintApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.guarded(|app| app.logic_frame(ctx));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.guarded(|app| app.ui_frame(ui));
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.persist_settings();
    }

    /// Runs on every way out, including ones that bypass `logic` (⌘Q with nothing unsaved).
    fn on_exit(&mut self) {
        self.persist_settings();
        // Every normal way out gets here; a crash doesn't, and leaves the copy to be recovered.
        if let Some(r) = self.recovery.take() {
            r.finish();
        }
        io::clipboard_shutdown();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.guarded(|app| {
            app.drive_script(ctx, raw);
            clipboard_keys_to_events(ctx, raw);
            #[cfg(target_os = "macos")]
            menu_to_text_field(ctx, raw);
        });
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod driven;

#[cfg(test)]
mod tests {
    #[test]
    fn copy_names_never_clash() {
        let dir = std::env::temp_dir().join(format!("unix-paint-copyname-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("photo.jpg");
        assert_eq!(super::copy_name(&p), "photo (edited).jpg");
        std::fs::write(dir.join("photo (edited).jpg"), b"x").unwrap();
        assert_eq!(super::copy_name(&p), "photo (edited 2).jpg");
        assert_eq!(super::copy_name(&dir.join("noext")), "noext (edited)");
    }
}
