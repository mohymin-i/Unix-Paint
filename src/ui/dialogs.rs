//! Modal dialogs: save prompt, image properties, resize & skew, custom rotation, edit colours,
//! print / page setup, about, keyboard shortcuts, layer rename and messages.

use crate::app::{After, PaintApp};
use crate::color::Rgba;
use crate::icons as ic;
use crate::settings::Units;
use egui::{Color32, Pos2, Sense, Stroke as EStroke, Ui, pos2, vec2};

pub enum Dialog {
    Message { title: String, text: String },
    Unsaved { after: After },
    About,
    /// Choose keyboard shortcuts (opened from Settings, or View → Keyboard shortcuts).
    ShortcutEditor(ShortcutEditor),
    Properties(Props),
    Resize(ResizeState),
    RotateCustom { angle: f32 },
    EditColors(ColorState),
    Print(PrintState),
    RenameLayer { index: usize, name: String },
    /// Saving a picture opened from disk: save a copy or replace the original?
    SaveChoice(SaveChoice),
    /// Before writing: JPEG quality, and what the chosen format will lose.
    SaveOptions(SaveOptionsState),
    /// Unsaved pictures left by windows that crashed.
    Recover(Vec<crate::recovery::Entry>),
    Settings,
}

pub struct ShortcutEditor {
    /// Opened from Settings: going back returns there.
    pub from_settings: bool,
    /// Waiting for the keys of this command.
    pub recording: Option<crate::keymap::Action>,
    pub filter: String,
    /// What the last change did ("⌘K now runs Save (it was Open).").
    pub note: Option<String>,
}

pub struct SaveOptionsState {
    pub job: crate::app::SaveJob,
    pub quality: u8,
    pub ask_quality: bool,
    pub notes: Vec<String>,
    pub offer_project: bool,
    pub dont_warn: bool,
}

pub struct SaveChoice {
    pub as_copy: bool,
    /// Name of the copy without its extension (the format stays the original's).
    pub stem: String,
    pub ext: String,
    pub dont_ask: bool,
    /// What the "save changes?" prompt was about to do (new, open, exit) once saved.
    pub after: Option<After>,
}

pub struct Props {
    pub w_px: f32,
    pub h_px: f32,
    pub units: Units,
    pub dpi: f32,
    pub mono: bool,
    pub transparent: bool,
}

pub struct ResizeState {
    pub by_percent: bool,
    pub w: f32,
    pub h: f32,
    pub keep: bool,
    pub skew_h: f32,
    pub skew_v: f32,
    /// Interpolate (smooth) instead of repeating/dropping pixels. Starts from the setting.
    pub smooth: bool,
    base: (f32, f32),
}

pub struct ColorState {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub hex: String,
    pub secondary: bool,
    original: Rgba,
}

pub struct PrintState {
    /// Page setup only (File → Print → Page setup): no printer or copies, OK saves the setup.
    pub setup_only: bool,
    pub printers: Vec<String>,
    /// Printers are listed on a worker thread (`lpstat` can be slow); this delivers them.
    pub printers_rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    pub printer: usize,
    pub copies: u32,
    pub paper: crate::platform::Paper,
    pub landscape: bool,
    pub fit: bool,
    pub scale: f32,
    pub center_h: bool,
    pub center_v: bool,
    pub margin_mm: f32,
}

impl Dialog {
    pub fn properties(app: &PaintApp) -> Dialog {
        Dialog::Properties(Props {
            w_px: app.doc.width as f32,
            h_px: app.doc.height as f32,
            units: app.settings.units,
            dpi: app.doc.dpi,
            mono: app.doc.monochrome,
            transparent: !app.doc.background_visible,
        })
    }

    pub fn resize(app: &PaintApp) -> Dialog {
        let base = match &app.selection {
            Some(s) => (s.dest.w as f32, s.dest.h as f32),
            None => (app.doc.width as f32, app.doc.height as f32),
        };
        Dialog::Resize(ResizeState { by_percent: true, w: 100.0, h: 100.0, keep: true, skew_h: 0.0, skew_v: 0.0, smooth: app.settings.smooth_resize, base })
    }

    pub fn edit_colors(app: &PaintApp, secondary: bool) -> Dialog {
        let c = if secondary { app.settings.secondary } else { app.settings.primary };
        let (h, s, v) = c.to_hsv();
        Dialog::EditColors(ColorState { h, s, v, hex: c.hex(), secondary, original: c })
    }

    pub fn save_choice(app: &PaintApp, after: Option<After>) -> Dialog {
        let p = app.doc.path.clone().unwrap_or_default();
        let name = std::path::PathBuf::from(crate::app::copy_name(&p));
        let stem = name.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        Dialog::SaveChoice(SaveChoice { as_copy: app.settings.save_edits_as_copy, stem, ext, dont_ask: false, after })
    }

    pub fn shortcut_editor(from_settings: bool) -> Dialog {
        Dialog::ShortcutEditor(ShortcutEditor { from_settings, recording: None, filter: String::new(), note: None })
    }

    pub fn save_options(app: &PaintApp, job: crate::app::SaveJob, notes: Vec<String>, ask_quality: bool) -> Dialog {
        let offer_project = job.format != crate::io::Format::Project && app.doc.layers.len() > 1;
        Dialog::SaveOptions(SaveOptionsState { job, quality: app.settings.jpeg_quality, ask_quality, notes, offer_project, dont_warn: false })
    }

    pub fn print(app: &PaintApp) -> Dialog {
        Dialog::Print(PrintState::new(app, false))
    }

    pub fn page_setup(app: &PaintApp) -> Dialog {
        Dialog::Print(PrintState::new(app, true))
    }
}

impl PrintState {
    fn new(app: &PaintApp, setup_only: bool) -> Self {
        let printers_rx = (!setup_only).then(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::platform::list_printers());
            });
            rx
        });
        let pg = &app.settings.page;
        PrintState {
            setup_only,
            printers: Vec::new(),
            printers_rx,
            printer: 0,
            copies: 1,
            paper: pg.paper,
            landscape: app.doc.width > app.doc.height,
            fit: pg.fit,
            scale: pg.scale,
            center_h: pg.center_h,
            center_v: pg.center_v,
            margin_mm: pg.margin_mm,
        }
    }

    fn page_setup(&self) -> crate::settings::PageSetup {
        crate::settings::PageSetup {
            paper: self.paper,
            fit: self.fit,
            scale: self.scale,
            center_h: self.center_h,
            center_v: self.center_v,
            margin_mm: self.margin_mm,
        }
    }
}

fn units_per_px(u: Units, dpi: f32) -> f32 {
    match u {
        Units::Pixels => 1.0,
        Units::Inches => 1.0 / dpi,
        Units::Centimeters => 2.54 / dpi,
    }
}

/// A right-aligned row of dialog buttons. Its height is fixed: a plain right-to-left layout
/// would stretch to the dialog's remembered height and leave a gap above the buttons.
fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), add).inner
}

fn footer(ui: &mut Ui, primary: &str) -> (bool, bool) {
    ui.add_space(10.0);
    let mut ok = false;
    let mut cancel = false;
    button_row(ui, |ui| {
        if ui.add(egui::Button::new("Cancel").min_size(vec2(96.0, 30.0))).clicked() {
            cancel = true;
        }
        let pal = crate::ui::palette_of(ui);
        let b = egui::Button::new(egui::RichText::new(primary).color(on_accent(&pal))).fill(pal.accent).min_size(vec2(96.0, 30.0));
        if ui.add(b).clicked() {
            ok = true;
        }
    });
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        ok = true;
    }
    (ok, cancel)
}

/// Text colour on an accent-filled button (dark text on the light dark-mode accent).
fn on_accent(p: &crate::ui::theme::Palette) -> Color32 {
    if p.dark { Color32::BLACK } else { Color32::WHITE }
}

fn title(ui: &mut Ui, t: &str) {
    ui.label(egui::RichText::new(t).heading());
    ui.add_space(8.0);
}

pub fn show(app: &mut PaintApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.dialog.take() else { return };
    let mut keep = true;
    let pal = app.palette;
    let frame = egui::Frame::new().fill(pal.panel).corner_radius(10.0).inner_margin(egui::Margin::same(22)).stroke(EStroke::new(1.0, pal.border));
    // One id per kind of dialog, so none inherits the size another one left behind.
    let modal = egui::Modal::new(egui::Id::unique(("dialog", std::mem::discriminant(&dialog)))).frame(frame);
    let resp = modal.show(ctx, |ui| {
        ui.set_min_width(340.0);
        ui.set_max_width(if matches!(dialog, Dialog::EditColors(_)) { 560.0 } else { 440.0 });
        match &mut dialog {
            Dialog::Message { title: t, text } => {
                title(ui, t);
                ui.label(text.as_str());
                ui.add_space(12.0);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("OK").min_size(vec2(96.0, 30.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        keep = false;
                    }
                });
            }
            Dialog::Unsaved { after } => {
                title(ui, "Paint");
                ui.label(format!("Do you want to save changes to {}?", app.doc.title()));
                ui.add_space(14.0);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 30.0))).clicked() {
                        keep = false;
                    }
                    if ui.add(egui::Button::new("Don't save").min_size(vec2(90.0, 30.0))).clicked() {
                        keep = false;
                        // Don't mark the document saved: if the user then cancels the Open
                        // dialog (or the file fails to load) the picture stays and is still unsaved.
                        // New/Open reset the history themselves, and Exit doesn't need it.
                        let a = after.clone();
                        app.proceed(a);
                    }
                    let b = egui::Button::new(egui::RichText::new("Save").color(on_accent(&pal))).fill(pal.accent).min_size(vec2(90.0, 30.0));
                    if ui.add(b).clicked() {
                        keep = false;
                        let a = after.clone();
                        if app.save_then(Some(a.clone())) {
                            app.proceed(a);
                        }
                    }
                });
            }
            Dialog::About => {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(ic::PALETTE).size(40.0).color(pal.accent));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Paint for Unix").heading());
                        ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    });
                });
                ui.add_space(8.0);
                ui.label("A from-scratch rebuild of Windows Paint for Linux and macOS, written in Rust.");
                ui.label(egui::RichText::new("Not affiliated with Microsoft. Icons: Phosphor (MIT).").small().color(pal.text_dim));
                ui.add_space(10.0);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("OK").min_size(vec2(96.0, 30.0))).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Properties(p) => {
                title(ui, "Image properties");
                egui::Grid::new("props").spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    ui.label("Resolution");
                    ui.add(egui::DragValue::new(&mut p.dpi).range(1.0..=9600.0).fixed_decimals(0).suffix(" DPI"))
                        .on_hover_text("Dots per inch: how large the picture prints, and the size in inches or centimeters.");
                    ui.end_row();
                    ui.label("Units");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut p.units, Units::Inches, "Inches");
                        ui.radio_value(&mut p.units, Units::Centimeters, "Centimeters");
                        ui.radio_value(&mut p.units, Units::Pixels, "Pixels");
                    });
                    ui.end_row();
                    let k = units_per_px(p.units, p.dpi);
                    let dec = if p.units == Units::Pixels { 0 } else { 2 };
                    let mut w = p.w_px * k;
                    let mut h = p.h_px * k;
                    ui.label("Width");
                    if ui.add(egui::DragValue::new(&mut w).range(k..=crate::doc::MAX_DIM as f32 * k).fixed_decimals(dec).speed(k)).changed() {
                        p.w_px = (w / k).round().max(1.0);
                    }
                    ui.end_row();
                    ui.label("Height");
                    if ui.add(egui::DragValue::new(&mut h).range(k..=crate::doc::MAX_DIM as f32 * k).fixed_decimals(dec).speed(k)).changed() {
                        p.h_px = (h / k).round().max(1.0);
                    }
                    ui.end_row();
                    ui.label("Colors");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut p.mono, true, "Black and white");
                        ui.radio_value(&mut p.mono, false, "Color");
                    });
                    ui.end_row();
                    ui.label("Transparency");
                    ui.checkbox(&mut p.transparent, "Transparent background");
                    ui.end_row();
                });
                ui.add_space(4.0);
                if ui.button("Default").clicked() {
                    p.w_px = crate::doc::DEFAULT_WIDTH as f32;
                    p.h_px = crate::doc::DEFAULT_HEIGHT as f32;
                }
                let (ok, cancel) = footer(ui, "OK");
                if ok {
                    keep = false;
                    app.commit_pending();
                    app.settings.units = p.units;
                    let (w, h) = (p.w_px as u32, p.h_px as u32);
                    let mono = p.mono;
                    let transparent = p.transparent;
                    let dpi = p.dpi.round().clamp(1.0, 9600.0);
                    if (w, h) != (app.doc.width, app.doc.height) || mono != app.doc.monochrome || transparent == app.doc.background_visible || dpi != app.doc.dpi {
                        app.history.doc_edit(&mut app.doc, "Properties", |d| {
                            d.dpi = dpi;
                            d.resize_canvas(w, h);
                            d.background_visible = !transparent;
                            if mono && !d.monochrome {
                                for l in &mut d.layers {
                                    crate::raster::to_monochrome(l.pixels_mut());
                                }
                            }
                            d.monochrome = mono;
                        });
                        app.invalidate_all();
                    }
                    app.settings.new_width = w;
                    app.settings.new_height = h;
                } else if cancel {
                    keep = false;
                }
            }
            Dialog::Resize(r) => {
                title(ui, "Resize and skew");
                ui.label(egui::RichText::new("Resize").strong());
                ui.horizontal(|ui| {
                    let by_pct = r.by_percent;
                    if ui.radio(by_pct, "Percentage").clicked() && !by_pct {
                        r.by_percent = true;
                        r.w = r.w / r.base.0 * 100.0;
                        r.h = r.h / r.base.1 * 100.0;
                    }
                    if ui.radio(!by_pct, "Pixels").clicked() && by_pct {
                        r.by_percent = false;
                        r.w = (r.base.0 * r.w / 100.0).round();
                        r.h = (r.base.1 * r.h / 100.0).round();
                    }
                });
                let (unit, max_w, max_h) = if r.by_percent {
                    ("%", crate::doc::MAX_DIM as f32 / r.base.0 * 100.0, crate::doc::MAX_DIM as f32 / r.base.1 * 100.0)
                } else {
                    ("px", crate::doc::MAX_DIM as f32, crate::doc::MAX_DIM as f32)
                };
                egui::Grid::new("resize").spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    ui.label(format!("{}  Horizontal", ic::ARROWS_HORIZONTAL));
                    let ch = ui.add(egui::DragValue::new(&mut r.w).range(1.0..=max_w).suffix(unit).fixed_decimals(0)).changed();
                    ui.end_row();
                    ui.label(format!("{}  Vertical", ic::ARROWS_VERTICAL));
                    let cv = ui.add(egui::DragValue::new(&mut r.h).range(1.0..=max_h).suffix(unit).fixed_decimals(0)).changed();
                    ui.end_row();
                    if r.keep {
                        let aspect = if r.by_percent { 1.0 } else { r.base.0 / r.base.1 };
                        if ch {
                            r.h = (r.w / aspect).round().max(1.0);
                        } else if cv {
                            r.w = (r.h * aspect).round().max(1.0);
                        }
                    }
                });
                ui.checkbox(&mut r.keep, "Maintain aspect ratio");
                ui.checkbox(&mut r.smooth, "Smooth (blend pixels)")
                    .on_hover_text("Off keeps hard edges and exact colours, best for pixel art and screenshots.");
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Skew (degrees)").strong());
                egui::Grid::new("skew").spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    ui.label("Horizontal");
                    ui.add(egui::DragValue::new(&mut r.skew_h).range(-89.0..=89.0).suffix("°"));
                    ui.end_row();
                    ui.label("Vertical");
                    ui.add(egui::DragValue::new(&mut r.skew_v).range(-89.0..=89.0).suffix("°"));
                    ui.end_row();
                });
                let (ok, cancel) = footer(ui, "OK");
                if ok {
                    keep = false;
                    let (w, h) = if r.by_percent { (r.base.0 * r.w / 100.0, r.base.1 * r.h / 100.0) } else { (r.w, r.h) };
                    app.resize_image(w.round().max(1.0) as u32, h.round().max(1.0) as u32, r.skew_h, r.skew_v, r.smooth);
                } else if cancel {
                    keep = false;
                }
            }
            Dialog::RotateCustom { angle } => {
                title(ui, "Custom rotation");
                ui.horizontal(|ui| {
                    ui.label("Angle");
                    ui.add(egui::Slider::new(angle, -180.0..=180.0).suffix("°"));
                });
                ui.label(egui::RichText::new("Positive values rotate clockwise. The canvas grows to fit.").small().color(pal.text_dim));
                let (ok, cancel) = footer(ui, "Rotate");
                if ok {
                    keep = false;
                    let a = *angle;
                    app.rotate(a);
                } else if cancel {
                    keep = false;
                }
            }
            Dialog::EditColors(c) => {
                title(ui, "Edit colors");
                ui.horizontal(|ui| {
                    sv_square(ui, c);
                    hue_bar(ui, c);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        let cur = Rgba::from_hsv(c.h, c.s, c.v);
                        let (r, _) = ui.allocate_exact_size(vec2(120.0, 44.0), Sense::hover());
                        let half = r.width() / 2.0;
                        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(half, r.height())), egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, c.original.to_egui());
                        ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(half, 0.0), vec2(half, r.height())), egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, cur.to_egui());
                        ui.add_space(6.0);
                        let mut rgb = [cur.r as i32, cur.g as i32, cur.b as i32];
                        let mut changed = false;
                        egui::Grid::new("rgb").spacing(vec2(8.0, 6.0)).show(ui, |ui| {
                            for (i, n) in ["Red", "Green", "Blue"].iter().enumerate() {
                                ui.label(*n);
                                changed |= ui.add(egui::DragValue::new(&mut rgb[i]).range(0..=255)).changed();
                                ui.end_row();
                            }
                            ui.label("Hex");
                            // Sized explicitly: in a grid a text field only gets the column's (narrow) width.
                            let r = ui.add_sized([92.0, 22.0], egui::TextEdit::singleline(&mut c.hex));
                            if r.changed() {
                                if let Some(p) = Rgba::parse_hex(&c.hex) {
                                    let (h, s, v) = p.to_hsv();
                                    c.h = h;
                                    c.s = s;
                                    c.v = v;
                                }
                            } else if !r.has_focus() {
                                c.hex = Rgba::from_hsv(c.h, c.s, c.v).hex();
                            }
                            ui.end_row();
                        });
                        if changed {
                            let p = Rgba::rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8);
                            let (h, s, v) = p.to_hsv();
                            if s > 0.0 && v > 0.0 {
                                c.h = h;
                            }
                            c.s = s;
                            c.v = v;
                        }
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut c.secondary, false, "Color 1");
                            ui.radio_value(&mut c.secondary, true, "Color 2");
                        });
                    });
                });
                let (ok, cancel) = footer(ui, "Done");
                if ok {
                    keep = false;
                    let col = Rgba::from_hsv(c.h, c.s, c.v);
                    if c.secondary {
                        app.settings.secondary = col;
                    } else {
                        app.settings.primary = col;
                    }
                    app.settings.add_custom_color(col);
                    if let Some(s) = app.shape.as_mut() {
                        s.params.outline_color = app.settings.primary;
                        s.params.fill_color = app.settings.secondary;
                    }
                } else if cancel {
                    keep = false;
                }
            }
            Dialog::Print(p) => {
                title(ui, if p.setup_only { "Page setup" } else { "Print" });
                if let Some(rx) = &p.printers_rx {
                    match rx.try_recv() {
                        Ok(list) => {
                            p.printers = list;
                            p.printers_rx = None;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(100)),
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => p.printers_rx = None,
                    }
                }
                egui::Grid::new("print").spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    if !p.setup_only {
                        ui.label("Printer");
                        if p.printers_rx.is_some() {
                            ui.label(egui::RichText::new("Looking for printers…").color(pal.text_dim));
                        } else if p.printers.is_empty() {
                            ui.label(egui::RichText::new("No printers found (CUPS)").color(pal.text_dim));
                        } else {
                            egui::ComboBox::from_id_salt("printer").selected_text(p.printers[p.printer].clone()).show_ui(ui, |ui| {
                                for (i, n) in p.printers.iter().enumerate() {
                                    ui.selectable_value(&mut p.printer, i, n);
                                }
                            });
                        }
                        ui.end_row();
                        ui.label("Copies");
                        ui.add(egui::DragValue::new(&mut p.copies).range(1..=99));
                        ui.end_row();
                    }
                    ui.label("Paper");
                    egui::ComboBox::from_id_salt("paper").selected_text(p.paper.name()).show_ui(ui, |ui| {
                        for paper in crate::platform::Paper::ALL {
                            ui.selectable_value(&mut p.paper, paper, paper.name());
                        }
                    });
                    ui.end_row();
                    ui.label("Orientation");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut p.landscape, false, "Portrait");
                        ui.radio_value(&mut p.landscape, true, "Landscape");
                    });
                    ui.end_row();
                    ui.label("Scaling");
                    ui.vertical(|ui| {
                        ui.radio_value(&mut p.fit, true, "Fit to page");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut p.fit, false, "Adjust to");
                            ui.add_enabled(!p.fit, egui::DragValue::new(&mut p.scale).range(10.0..=400.0).suffix("% normal size"));
                        });
                    });
                    ui.end_row();
                    ui.label("Centering");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut p.center_h, "Horizontal");
                        ui.checkbox(&mut p.center_v, "Vertical");
                    });
                    ui.end_row();
                    ui.label("Margins");
                    ui.add(egui::DragValue::new(&mut p.margin_mm).range(0.0..=50.0).suffix(" mm"));
                    ui.end_row();
                });
                ui.add_space(6.0);
                print_preview(ui, app, p);
                let (ok, cancel) = footer(ui, if p.setup_only { "OK" } else { "Print" });
                if ok {
                    keep = false;
                    // Paint remembers the page setup between prints.
                    app.settings.page = p.page_setup();
                    app.persist_settings();
                    if !p.setup_only {
                        let opts = crate::platform::PrintOptions {
                            printer: p.printers.get(p.printer).cloned(),
                            paper: p.paper,
                            copies: p.copies,
                            landscape: p.landscape,
                            fit: p.fit,
                            scale: p.scale,
                            center_h: p.center_h,
                            center_v: p.center_v,
                            margin_mm: p.margin_mm,
                        };
                        app.commit_pending();
                        app.print_in_background(opts);
                    }
                } else if cancel {
                    keep = false;
                }
            }
            Dialog::SaveChoice(c) => {
                let original = app.doc.path.clone().unwrap_or_default();
                let original_name = app.doc.title();
                title(ui, "Save changes");
                ui.label(format!("“{original_name}” was opened from your files."));
                ui.add_space(8.0);
                ui.checkbox(&mut c.as_copy, "Save as a copy and keep the original unchanged");
                let target = original.with_file_name(format!("{}{}", c.stem.trim(), c.ext));
                let name_ok = !c.stem.trim().is_empty() && !c.stem.contains('/') && !c.stem.contains('\0');
                if c.as_copy {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.label("Name");
                        ui.add_sized([230.0, 22.0], egui::TextEdit::singleline(&mut c.stem));
                        ui.label(c.ext.as_str());
                    });
                    let warn = |ui: &mut Ui, t: &str| {
                        ui.horizontal(|ui| {
                            ui.add_space(24.0);
                            ui.label(egui::RichText::new(t).small().color(Color32::from_rgb(220, 140, 40)));
                        });
                    };
                    if !name_ok {
                        warn(ui, "Type a name for the copy.");
                    } else if target == original {
                        warn(ui, "That is the original's name, so the original will be replaced.");
                    } else if target.exists() {
                        warn(ui, "A file with this name already exists and will be replaced.");
                    }
                } else {
                    ui.label(egui::RichText::new("Your edits will overwrite the original file.").small().color(pal.text_dim));
                }
                ui.add_space(8.0);
                ui.checkbox(&mut c.dont_ask, "Don't show this again");
                ui.label(egui::RichText::new("Your choice is remembered; change it any time in Settings.").small().color(pal.text_dim));
                ui.add_space(10.0);
                let (mut save, mut save_as) = (false, false);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 30.0))).clicked() {
                        keep = false;
                    }
                    if ui.add(egui::Button::new("Save as…").min_size(vec2(90.0, 30.0))).clicked() {
                        save_as = true;
                    }
                    let b = egui::Button::new(egui::RichText::new("Save").color(on_accent(&pal))).fill(pal.accent).min_size(vec2(90.0, 30.0));
                    if ui.add_enabled(name_ok || !c.as_copy, b).clicked() {
                        save = true;
                    }
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && (name_ok || !c.as_copy) {
                    save = true;
                }
                if save || save_as {
                    keep = false;
                    if c.dont_ask {
                        app.settings.ask_before_saving = false;
                        app.settings.save_edits_as_copy = c.as_copy;
                        app.persist_settings();
                    }
                    let after = c.after.take();
                    // Both paths may stop at the format warning, which then carries `after` on.
                    let saved = if save_as {
                        app.save_as_then(None, after.clone())
                    } else {
                        // `save_then` only opens this dialog for formats it can write.
                        let f = crate::io::Format::from_path(&original).unwrap_or(crate::io::Format::Png);
                        if c.as_copy {
                            app.save_copy(&target, f, after.clone())
                        } else {
                            app.save_job(crate::app::SaveJob::new(original.clone(), f, after.clone()), false)
                        }
                    };
                    if let (true, Some(a)) = (saved, after) {
                        app.proceed(a);
                    }
                }
            }
            Dialog::Recover(entries) => {
                title(ui, "Recover unsaved pictures");
                ui.label("Paint closed unexpectedly. These pictures had changes that weren't saved:");
                ui.add_space(8.0);
                let mut restore = None;
                let mut delete = None;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (i, e) in entries.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&e.meta.title).strong());
                                let from = e.meta.original.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "never saved".into());
                                ui.label(egui::RichText::new(format!("{} · {from}", e.age())).small().color(pal.text_dim));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Delete").clicked() {
                                    delete = Some(i);
                                }
                                if ui.button("Restore").clicked() {
                                    restore = Some(i);
                                }
                            });
                        });
                        ui.separator();
                    }
                });
                if let Some(i) = restore {
                    let e = entries.remove(i);
                    // The first goes into this window while it's still empty; others get their own.
                    if app.is_pristine() {
                        app.restore_recovered(&e);
                    } else {
                        app.restore_in_new_window(&e);
                    }
                }
                if let Some(i) = delete {
                    entries.remove(i).discard();
                }
                ui.add_space(8.0);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("Later").min_size(vec2(90.0, 30.0))).on_hover_text("Ask again next time Paint starts").clicked() {
                        keep = false;
                    }
                    if ui.add(egui::Button::new("Delete all").min_size(vec2(90.0, 30.0))).clicked() {
                        for e in entries.drain(..) {
                            e.discard();
                        }
                    }
                });
                if entries.is_empty() {
                    keep = false;
                }
            }
            Dialog::SaveOptions(o) => {
                let name = o.job.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                title(ui, &format!("Save as {}", o.job.format.label()));
                ui.label(egui::RichText::new(name).color(pal.text_dim));
                ui.add_space(6.0);
                if o.ask_quality {
                    ui.label(egui::RichText::new("Quality").strong());
                    let mut q = o.quality as f32;
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut q, 1.0..=100.0).show_value(false));
                        ui.add(egui::DragValue::new(&mut q).range(1.0..=100.0).suffix(" %"));
                    });
                    o.quality = q.round().clamp(1.0, 100.0) as u8;
                    ui.label(egui::RichText::new("Higher quality keeps more detail but makes a larger file. 90 % suits most photos; 100 % for screenshots with text.").small().color(pal.text_dim));
                    ui.add_space(8.0);
                }
                for n in &o.notes {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(ic::WARNING).color(Color32::from_rgb(220, 140, 40)));
                        ui.label(n.as_str());
                    });
                }
                if !o.notes.is_empty() {
                    ui.add_space(6.0);
                    ui.checkbox(&mut o.dont_warn, "Don't warn me about this again");
                }
                ui.add_space(10.0);
                let (mut save, mut as_project) = (false, false);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 30.0))).clicked() {
                        keep = false;
                    }
                    if o.offer_project && ui.add(egui::Button::new("Save as Paint project…").min_size(vec2(90.0, 30.0))).clicked() {
                        as_project = true;
                    }
                    let b = egui::Button::new(egui::RichText::new("Save").color(on_accent(&pal))).fill(pal.accent).min_size(vec2(90.0, 30.0));
                    if ui.add(b).clicked() {
                        save = true;
                    }
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                if save || as_project {
                    keep = false;
                    if o.dont_warn {
                        app.settings.warn_before_lossy_save = false;
                    }
                    if o.ask_quality {
                        app.settings.jpeg_quality = o.quality;
                    }
                    app.persist_settings();
                    let after = o.job.after.take();
                    let saved = if as_project {
                        app.save_as_then(Some(crate::io::Format::Project), after.clone())
                    } else {
                        let ok = app.finish_save(&o.job, false);
                        if ok && !o.notes.is_empty() {
                            app.losses_accepted = Some((o.job.path.clone(), o.job.format));
                        }
                        ok
                    };
                    if let (true, Some(a)) = (saved, after) {
                        app.proceed(a);
                    }
                }
            }
            Dialog::Settings => {
                title(ui, "Settings");
                let mut open_keys = false;
                egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.7).show(ui, |ui| {
                    ui.label(egui::RichText::new("Saving").strong());
                    ui.checkbox(&mut app.settings.save_edits_as_copy, "Save edits to opened pictures as a copy");
                    ui.label(egui::RichText::new("The original file stays unchanged; the copy goes next to it, e.g. “photo (edited).jpg”.").small().color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.checkbox(&mut app.settings.ask_before_saving, "Ask before saving an opened picture");
                    ui.label(egui::RichText::new("Offers the choice between saving a copy and replacing the original.").small().color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.checkbox(&mut app.settings.warn_before_lossy_save, "Warn before a format loses layers, transparency or colors");
                    ui.horizontal(|ui| {
                        ui.label("JPEG quality");
                        ui.add(egui::DragValue::new(&mut app.settings.jpeg_quality).range(1..=100).suffix(" %"));
                    });
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Drawing").strong());
                    if ui.checkbox(&mut app.settings.smooth_edges, "Smooth edges (anti-aliasing)").changed() {
                        if let Some(s) = app.shape.as_mut() {
                            s.params.smooth = app.settings.smooth_edges;
                        }
                        app.invalidate_all();
                    }
                    ui.label(egui::RichText::new("Brush, calligraphy, marker, shapes and text get soft edges. Off draws hard edges like classic Paint, so the fill bucket leaves no halo.").small().color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.checkbox(&mut app.settings.classic_eraser, "Eraser paints color 2 on the picture");
                    ui.label(egui::RichText::new("Like classic Paint, on the bottom layer when the background is shown. Upper layers, and pictures with a transparent background, are erased to transparency.").small().color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.checkbox(&mut app.settings.smooth_resize, "Smooth resizing and rotation");
                    ui.label(egui::RichText::new("Blends pixels when resizing, stretching, skewing or rotating by an angle. Off keeps pixel art and screenshots sharp.").small().color(pal.text_dim));
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Keyboard").strong());
                    let on = crate::keymap::ACTIONS.iter().filter(|a| crate::keymap::active(&app.settings.shortcuts, a.0).is_some()).count();
                    ui.horizontal(|ui| {
                        if ui.button(format!("{}  Keyboard shortcuts…", ic::KEYBOARD)).clicked() {
                            open_keys = true;
                        }
                        let summary = match on {
                            0 => "None set up".to_string(),
                            1 => "1 shortcut on".to_string(),
                            n => format!("{n} shortcuts on"),
                        };
                        ui.label(egui::RichText::new(summary).color(pal.text_dim));
                    });
                    let hint = if cfg!(target_os = "macos") {
                        "The standard Mac keys are set to start with. Change them, switch them off, or choose keys for any other command."
                    } else {
                        "Choose your own keys for any command. There are none until you set them."
                    };
                    ui.label(egui::RichText::new(hint).small().color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.checkbox(&mut app.settings.esc_saves, "Esc opens Save as");
                    ui.label(egui::RichText::new("When there is nothing to finish, cancel or close. Esc still does that first.").small().color(pal.text_dim));
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Appearance").strong());
                    ui.horizontal(|ui| {
                        for (label, pref) in [("Light", crate::settings::ThemePref::Light), ("Dark", crate::settings::ThemePref::Dark), ("Use system setting", crate::settings::ThemePref::System)] {
                            if ui.radio(app.settings.theme == pref, label).clicked() {
                                app.pending_theme = Some(pref);
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                button_row(ui, |ui| {
                    if ui.add(egui::Button::new("Close").min_size(vec2(96.0, 30.0))).clicked() {
                        keep = false;
                    }
                });
                if open_keys {
                    keep = false;
                    app.dialog = Some(Dialog::shortcut_editor(true));
                }
            }
            Dialog::ShortcutEditor(ed) => {
                shortcut_editor(ui, app, ed, &mut keep);
            }
            Dialog::RenameLayer { index, name } => {
                title(ui, "Rename layer");
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
                r.request_focus();
                let (ok, cancel) = footer(ui, "Rename");
                if ok {
                    keep = false;
                    let (i, n) = (*index, name.clone());
                    if i < app.doc.layers.len() && !n.trim().is_empty() {
                        app.history.doc_edit(&mut app.doc, "Rename layer", |d| d.layers[i].name = n);
                    }
                } else if cancel {
                    keep = false;
                }
            }
        }
    });
    if resp.should_close() && !matches!(dialog, Dialog::Unsaved { .. }) {
        keep = false;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        keep = false;
    }
    if !keep && matches!(dialog, Dialog::Settings | Dialog::ShortcutEditor(_)) {
        // However it was closed (Esc, a click outside, its button).
        app.persist_settings();
    }
    if keep && app.dialog.is_none() {
        app.dialog = Some(dialog);
    }
}

/// File → Settings → Keyboard shortcuts: every command, its keys (if any), and a switch for each.
fn shortcut_editor(ui: &mut Ui, app: &mut PaintApp, ed: &mut ShortcutEditor, keep: &mut bool) {
    use crate::keymap::{self, ACTIONS, Combo};
    let pal = app.palette;
    let mac = cfg!(target_os = "macos");
    title(ui, "Keyboard shortcuts");
    // While waiting for keys, the next key press (with its modifiers) is the shortcut; Esc cancels.
    if let Some(a) = ed.recording {
        let pressed = ui.input_mut(|i| {
            let mut got = None;
            i.events.retain(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if got.is_none() => {
                    got = Some((*key, *modifiers));
                    false
                }
                egui::Event::Text(_) | egui::Event::Key { .. } => false,
                _ => true,
            });
            got
        });
        if let Some((key, m)) = pressed {
            ed.recording = None;
            if key == egui::Key::Escape && m.is_none() {
                ed.note = None;
            } else {
                let c = Combo::new(key, m);
                let label = c.label();
                ed.note = Some(match keymap::assign(&mut app.settings.shortcuts, a, c) {
                    Some(old) => format!("{label} now runs {} (it was {old}).", a.label()),
                    None => format!("{label} now runs {}.", a.label()),
                });
            }
        }
        ui.ctx().request_repaint();
    }
    ui.label(
        egui::RichText::new(format!(
            "{}Click {}, then press the keys. Untick a shortcut to switch it off without forgetting its keys.",
            if mac { "" } else { "No command has keys until you give it some. " },
            if mac { "Set or Change" } else { "Set" },
        ))
        .small()
        .color(pal.text_dim),
    );
    ui.add_space(6.0);
    ui.add(egui::TextEdit::singleline(&mut ed.filter).hint_text(format!("{}  Search commands", ic::MAGNIFYING_GLASS)).desired_width(f32::INFINITY));
    ui.add_space(4.0);
    let filter = ed.filter.trim().to_lowercase();
    let mut set = None;
    let mut clear = None;
    egui::ScrollArea::vertical().max_height(ui.ctx().content_rect().height() * 0.5).show(ui, |ui| {
        let mut group = "";
        for &(a, id, name, g) in ACTIONS {
            if !filter.is_empty() && !name.to_lowercase().contains(&filter) && !g.to_lowercase().contains(&filter) {
                continue;
            }
            if g != group {
                group = g;
                ui.add_space(6.0);
                ui.label(egui::RichText::new(g).small().strong().color(pal.text_dim));
            }
            let binding = app.settings.shortcuts.get(id).cloned();
            let combo = binding.as_ref().and_then(|b| b.combo.clone());
            ui.horizontal(|ui| {
                let mut on = binding.as_ref().is_some_and(|b| b.enabled && b.combo.is_some());
                let r = ui.add_enabled(combo.is_some(), egui::Checkbox::without_text(&mut on)).on_hover_text("Switch this shortcut on or off");
                if r.changed() {
                    if let Some(b) = app.settings.shortcuts.get_mut(id) {
                        b.enabled = on;
                    }
                }
                ui.allocate_ui_with_layout(vec2(170.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(170.0);
                    ui.add(egui::Label::new(name).truncate());
                });
                let keys = if ed.recording == Some(a) {
                    egui::RichText::new("Press keys… (Esc cancels)").color(pal.accent)
                } else if let Some(c) = &combo {
                    let t = egui::RichText::new(c.label()).monospace();
                    if on { t } else { t.color(pal.text_dim).strikethrough() }
                } else {
                    egui::RichText::new("—").color(pal.text_dim)
                };
                ui.allocate_ui_with_layout(vec2(150.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(150.0);
                    ui.add(egui::Label::new(keys));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if combo.is_some() && ui.small_button("Clear").clicked() {
                        clear = Some(id);
                    }
                    let set_label = if combo.is_some() { "Change" } else { "Set" };
                    if ui.small_button(set_label).clicked() {
                        set = Some(a);
                    }
                });
            });
        }
        ui.add_space(8.0);
        egui::CollapsingHeader::new(egui::RichText::new("Mouse and keys that always work").small()).show(ui, |ui| {
            egui::Grid::new("gestures").striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                for (k, d) in crate::ui::shortcuts::GESTURES {
                    ui.label(egui::RichText::new(*k).monospace().small());
                    ui.label(egui::RichText::new(*d).small());
                    ui.end_row();
                }
            });
        });
    });
    if let Some(a) = set {
        ed.recording = Some(a);
        ed.note = Some(format!("Press the keys for {}.", a.label()));
    }
    if let Some(id) = clear {
        app.settings.shortcuts.remove(id);
        ed.note = None;
    }
    ui.add_space(4.0);
    if let Some(n) = &ed.note {
        ui.label(egui::RichText::new(n.as_str()).small().color(pal.text_dim));
    }
    ui.add_space(8.0);
    button_row(ui, |ui| {
        let b = egui::Button::new(egui::RichText::new("Done").color(on_accent(&pal))).fill(pal.accent).min_size(vec2(90.0, 30.0));
        if ui.add(b).clicked() {
            *keep = false;
        }
        if ui.add_enabled(!app.settings.shortcuts.is_empty(), egui::Button::new("Clear all").min_size(vec2(90.0, 30.0))).clicked() {
            app.settings.shortcuts.clear();
            ed.recording = None;
            ed.note = Some("All shortcuts cleared.".into());
        }
        if ui
            .add(egui::Button::new(if mac { "Use the standard Mac keys" } else { "Use Paint's usual keys" }).min_size(vec2(90.0, 30.0)))
            .on_hover_text(if mac {
                "Fill in the usual Mac shortcuts (⌘S, ⌘Z, …) again. You can change or switch off any of them."
            } else {
                "Fill in classic Paint's shortcuts (Ctrl+S, Ctrl+Z, …). You can change or switch off any of them."
            })
            .clicked()
        {
            for (id, b) in keymap::usual_keys() {
                if let Some(c) = b.combo {
                    if let Some(&(a, ..)) = ACTIONS.iter().find(|x| x.1 == id) {
                        keymap::assign(&mut app.settings.shortcuts, a, c);
                    }
                }
            }
            ed.note = Some("The usual shortcuts are filled in.".into());
        }
    });
    if !*keep && ed.from_settings {
        app.dialog = Some(Dialog::Settings);
    }
}

fn print_preview(ui: &mut Ui, app: &mut PaintApp, p: &PrintState) {
    let pal = app.palette;
    let (w, h) = p.paper.size_mm();
    let (pw, ph): (f32, f32) = if p.landscape { (h, w) } else { (w, h) };
    let k = 150.0 / pw.max(ph);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
    let page = egui::Rect::from_center_size(r.center(), vec2(pw * k, ph * k));
    ui.painter().rect_filled(page.translate(vec2(2.0, 3.0)), 2.0, Color32::from_black_alpha(40));
    ui.painter().rect_filled(page, 2.0, Color32::WHITE);
    ui.painter().rect_stroke(page, 2.0, EStroke::new(1.0, pal.border), egui::StrokeKind::Outside);
    let m = p.margin_mm * k;
    let area = page.shrink(m);
    let (iw, ih) = (app.doc.width as f32, app.doc.height as f32);
    let s = if p.fit {
        (area.width() / iw).min(area.height() / ih)
    } else {
        (iw / app.doc.dpi * 25.4 * k * p.scale / 100.0) / iw
    };
    let size = vec2(iw * s, ih * s);
    let x = if p.center_h { area.center().x - size.x / 2.0 } else { area.left() };
    let y = if p.center_v { area.center().y - size.y / 2.0 } else { area.top() };
    let tex = app.thumbnail_texture(ui.ctx());
    // Clipped to the printable area, as an oversized picture is on paper.
    ui.painter().with_clip_rect(area).image(tex.id(), egui::Rect::from_min_size(pos2(x, y), size), egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

fn sv_square(ui: &mut Ui, c: &mut ColorState) {
    let size = vec2(200.0, 200.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let n = 24;
    let mut mesh = egui::Mesh::default();
    for j in 0..=n {
        for i in 0..=n {
            let (s, v) = (i as f32 / n as f32, 1.0 - j as f32 / n as f32);
            let col = Rgba::from_hsv(c.h, s, v).to_egui();
            mesh.colored_vertex(pos2(r.left() + s * r.width(), r.top() + (1.0 - v) * r.height()), col);
        }
    }
    for j in 0..n {
        for i in 0..n {
            let a = (j * (n + 1) + i) as u32;
            let b = a + 1;
            let cc = a + (n + 1) as u32;
            let d = cc + 1;
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, cc);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(p) = resp.interact_pointer_pos() {
        c.s = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
        c.v = 1.0 - ((p.y - r.top()) / r.height()).clamp(0.0, 1.0);
        c.hex = Rgba::from_hsv(c.h, c.s, c.v).hex();
    }
    let p = pos2(r.left() + c.s * r.width(), r.top() + (1.0 - c.v) * r.height());
    ui.painter().circle_stroke(p, 6.0, EStroke::new(2.0, Color32::WHITE));
    ui.painter().circle_stroke(p, 7.0, EStroke::new(1.0, Color32::BLACK));
}

fn hue_bar(ui: &mut Ui, c: &mut ColorState) {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 200.0), Sense::click_and_drag());
    let n = 36;
    let mut mesh = egui::Mesh::default();
    for j in 0..=n {
        let h = j as f32 / n as f32 * 360.0;
        let col = Rgba::from_hsv(h, 1.0, 1.0).to_egui();
        let y = r.top() + j as f32 / n as f32 * r.height();
        mesh.colored_vertex(pos2(r.left(), y), col);
        mesh.colored_vertex(pos2(r.right(), y), col);
    }
    for j in 0..n as u32 {
        let a = j * 2;
        mesh.add_triangle(a, a + 1, a + 3);
        mesh.add_triangle(a, a + 3, a + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(p) = resp.interact_pointer_pos() {
        c.h = ((p.y - r.top()) / r.height()).clamp(0.0, 0.9999) * 360.0;
        c.hex = Rgba::from_hsv(c.h, c.s, c.v).hex();
    }
    let y = r.top() + c.h / 360.0 * r.height();
    let m = egui::Rect::from_center_size(pos2(r.center().x, y), vec2(r.width() + 4.0, 5.0));
    ui.painter().rect_stroke(m, 2.0, EStroke::new(2.0, Color32::WHITE), egui::StrokeKind::Middle);
}
