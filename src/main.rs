//! Paint for Unix — a rebuild of Windows Paint for Linux and macOS.

// Nested `if let`s read more plainly here than let-chains.
#![allow(clippy::collapsible_if)]

mod app;
mod brush;
mod color;
mod doc;
mod history;
mod icons;
mod io;
mod keymap;
#[cfg(target_os = "macos")]
mod macos;
mod platform;
mod raster;
mod recovery;
mod script;
mod selection;
mod settings;
mod shape_edit;
mod shapes;
mod text;
mod ui;

use std::path::PathBuf;

fn main() -> eframe::Result {
    env_logger::init();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut recover: Option<PathBuf> = None;
    // `/p FILE` and `/pt FILE PRINTER`: print without opening a window, as Paint does.
    let mut print_job: Option<(PathBuf, Option<String>)> = None;
    let mut screenshot: Option<(PathBuf, u32)> = None;
    let mut script: Option<script::Script> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            // Hidden: render a few frames, save a screenshot, exit (used for testing).
            "--screenshot" => screenshot = args.next().map(|p| (PathBuf::from(p), 30)),
            // Hidden: replay a UI script (see src/script.rs).
            "--script" => {
                let p = PathBuf::from(args.next().unwrap_or_default());
                match script::Script::load(&p) {
                    Ok(s) => script = Some(s),
                    Err(e) => {
                        eprintln!("can't read script {}: {e}", p.display());
                        std::process::exit(2);
                    }
                }
            }
            // Hidden: write the generated app icon, `--export-icon PATH [SIZE]` (packaging scripts).
            "--export-icon" => {
                let p = PathBuf::from(args.next().unwrap_or_else(|| "unix-paint.png".into()));
                let size = args.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(256).clamp(16, 2048);
                let icon = app_icon_sized(size);
                let img = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba).expect("icon");
                if let Err(e) = img.save(&p) {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
                return Ok(());
            }
            // Hidden: restore a crash-recovery copy in this window (see src/recovery.rs).
            "--recover" => recover = args.next().map(PathBuf::from),
            "/p" | "--print" => print_job = args.next().map(|f| (PathBuf::from(f), None)),
            "/pt" | "--print-to" => {
                let f = args.next();
                let printer = args.next();
                print_job = f.map(|f| (PathBuf::from(f), printer));
            }
            "-h" | "--help" => {
                println!("Usage: unix-paint [FILE...]");
                println!("       unix-paint /p FILE            print FILE on the default printer");
                println!("       unix-paint /pt FILE PRINTER   print FILE on PRINTER");
                println!("       unix-paint --version          show the version");
                println!("Each extra FILE opens in its own window.");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("unix-paint {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            // Very old macOS versions pass a process serial number to apps started from Finder.
            _ if a.starts_with("-psn_") => {}
            _ => files.push(PathBuf::from(a)),
        }
    }
    if let Some((file, printer)) = print_job {
        std::process::exit(print_from_command_line(&file, printer));
    }
    // One picture per window: the first opens here, the others each in a new window.
    let file = (!files.is_empty()).then(|| files.remove(0));
    if script.is_none() && screenshot.is_none() {
        for f in &files {
            if let Err(e) = platform::open_new_window(Some(f)) {
                eprintln!("{e:#}");
            }
        }
    }
    let saved_window = if script.is_none() && screenshot.is_none() { settings::Settings::load().window } else { None };
    // Scripted and screenshot runs stay isolated from Finder and the Quit menu.
    #[cfg(target_os = "macos")]
    if script.is_none() && screenshot.is_none() {
        macos::prepare();
    }
    let icon = app_icon();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Paint")
        .with_app_id("unix-paint")
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([640.0, 420.0])
        .with_icon(icon)
        .with_drag_and_drop(true);
    // Open at the size the window had last time (its position is left to the desktop, which
    // knows which screens are connected now).
    if let Some(w) = saved_window {
        viewport = viewport.with_inner_size([w.width, w.height]).with_maximized(w.maximized);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Cut/copy/paste keys are turned into clipboard events by the app itself (see
        // `PaintApp::raw_input_hook`): egui-winit's own handling only knows PNG/TIFF pictures
        // and sends nothing at all when the clipboard holds another format.
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native("Paint", options, Box::new(move |cc| Ok(Box::new(app::PaintApp::new(cc, file, recover, screenshot, script)))))
}

/// Print a picture with the saved page setup and exit status 0, or report why not (status 1).
fn print_from_command_line(file: &std::path::Path, printer: Option<String>) -> i32 {
    let doc = match io::load(file) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e:#}");
            return 1;
        }
    };
    let mut flat = doc.flatten();
    if doc.monochrome {
        raster::to_monochrome(&mut flat);
    }
    let pg = settings::Settings::load().page;
    let opts = platform::PrintOptions {
        printer,
        paper: pg.paper,
        copies: 1,
        landscape: doc.width > doc.height,
        fit: pg.fit,
        scale: pg.scale,
        center_h: pg.center_h,
        center_v: pg.center_v,
        margin_mm: pg.margin_mm,
    };
    match platform::print(&flat, &doc.title(), doc.dpi, &opts) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Couldn't print {}: {e:#}", file.display());
            1
        }
    }
}

/// A simple original app icon: four overlapping paint drops on a rounded tile.
fn app_icon() -> egui::IconData {
    app_icon_sized(128)
}

fn app_icon_sized(n: u32) -> egui::IconData {
    let mut px = tiny_skia::Pixmap::new(n, n).unwrap();
    let k = n as f32 / 64.0;
    let mut paint = tiny_skia::Paint { anti_alias: true, ..Default::default() };
    let mut pb = tiny_skia::PathBuilder::new();
    shapes::rounded_rect(&mut pb, 2.0 * k, 2.0 * k, 60.0 * k, 60.0 * k, 14.0 * k);
    paint.set_color_rgba8(250, 250, 250, 255);
    px.fill_path(&pb.finish().unwrap(), &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    for (i, (r, g, b)) in [(237, 28, 36), (255, 201, 14), (34, 177, 76), (0, 162, 232)].iter().enumerate() {
        let (cx, cy) = ((22.0 + (i % 2) as f32 * 20.0) * k, (22.0 + (i / 2) as f32 * 20.0) * k);
        paint.set_color_rgba8(*r, *g, *b, 235);
        let c = tiny_skia::PathBuilder::from_circle(cx, cy, 13.0 * k).unwrap();
        px.fill_path(&c, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
    egui::IconData { rgba: px.take_demultiplied(), width: n, height: n }
}
