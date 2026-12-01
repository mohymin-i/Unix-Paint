//! OS integration for Linux and macOS: printing through CUPS (`lp`) and setting the desktop
//! wallpaper (GNOME, KDE Plasma, XFCE, feh; macOS through NSWorkspace in `macos.rs`).

use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Command;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperMode {
    Fill,
    Tile,
    Center,
}

fn data_dir() -> PathBuf {
    let d = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("unix-paint");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn write_png(p: &Pixmap, name: &str) -> Result<PathBuf> {
    let path = data_dir().join(name);
    p.save_png(&path).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(cmd).args(args).output().with_context(|| format!("running {cmd}"))?;
    if !out.status.success() {
        bail!("{cmd} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn have(cmd: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).any(|dir| dir.join(cmd).is_file())
}

pub fn set_wallpaper(p: &Pixmap, mode: WallpaperMode) -> Result<()> {
    // A fresh file name each time so desktops notice the change.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    for old in std::fs::read_dir(data_dir())?.flatten() {
        if old.file_name().to_string_lossy().starts_with("wallpaper-") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let name = format!("wallpaper-{stamp}.png");

    #[cfg(target_os = "macos")]
    {
        // macOS only scales pictures, so Tile and Center are rendered at the screen's pixel size
        // (1 picture pixel = 1 screen pixel) and then shown filling the screen.
        let screen = crate::macos::largest_screen_pixels();
        let path = match (mode, screen) {
            (WallpaperMode::Fill, _) | (_, None) => write_png(p, &name)?,
            (_, Some((w, h))) => write_png(&compose_for_screen(p, mode, w, h), &name)?,
        };
        return crate::macos::set_desktop_picture(&path, mode == WallpaperMode::Fill);
    }

    #[allow(unreachable_code)]
    let path = write_png(p, &name)?;
    let path_s = path.to_string_lossy().to_string();

    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    if desktop.contains("kde") && have("plasma-apply-wallpaperimage") {
        // Plasma's fill modes: 2 = scaled & cropped, 3 = tiled, 6 = centered.
        let fill = match mode {
            WallpaperMode::Fill => "2",
            WallpaperMode::Tile => "3",
            WallpaperMode::Center => "6",
        };
        let quoted = path_s.replace('\\', "\\\\").replace('\'', "\\'");
        let script = format!(
            "desktops().forEach(d => {{ d.wallpaperPlugin = 'org.kde.image'; d.currentConfigGroup = ['Wallpaper','org.kde.image','General']; d.writeConfig('Image', 'file://{quoted}'); d.writeConfig('FillMode', {fill}); }})"
        );
        if have("qdbus6") || have("qdbus") {
            let q = if have("qdbus6") { "qdbus6" } else { "qdbus" };
            if run(q, &["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", &script]).is_ok() {
                return Ok(());
            }
        }
        return run("plasma-apply-wallpaperimage", &[&path_s]);
    }
    if desktop.contains("xfce") && have("xfconf-query") {
        let style = match mode {
            WallpaperMode::Fill => "5",
            WallpaperMode::Tile => "2",
            WallpaperMode::Center => "1",
        };
        let out = Command::new("xfconf-query").args(["-c", "xfce4-desktop", "-l"]).output()?;
        let props: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.ends_with("last-image")).map(String::from).collect();
        if props.is_empty() {
            bail!("XFCE has no desktop background to change yet. Pick one once in Desktop Settings, then try again.");
        }
        for prop in &props {
            run("xfconf-query", &["-c", "xfce4-desktop", "-p", prop, "-s", &path_s])?;
            let sp = prop.replace("last-image", "image-style");
            let _ = run("xfconf-query", &["-c", "xfce4-desktop", "-p", &sp, "-s", style]);
        }
        return Ok(());
    }
    let opt = match mode {
        WallpaperMode::Fill => "zoom",
        WallpaperMode::Tile => "wallpaper",
        WallpaperMode::Center => "centered",
    };
    // Each GNOME-derived desktop reads its own settings schema; writing GNOME's elsewhere
    // "succeeds" without changing anything, so only the matching one is used.
    if have("gsettings") {
        if desktop.contains("cinnamon") {
            let uri = file_uri(&path);
            run("gsettings", &["set", "org.cinnamon.desktop.background", "picture-uri", &uri])?;
            let _ = run("gsettings", &["set", "org.cinnamon.desktop.background", "picture-options", opt]);
            return Ok(());
        }
        if desktop.contains("mate") {
            run("gsettings", &["set", "org.mate.background", "picture-filename", &path_s])?;
            let _ = run("gsettings", &["set", "org.mate.background", "picture-options", opt]);
            return Ok(());
        }
        if ["gnome", "unity", "budgie", "pantheon", "cosmic"].iter().any(|d| desktop.contains(d)) {
            let uri = file_uri(&path);
            run("gsettings", &["set", "org.gnome.desktop.background", "picture-uri", &uri])?;
            let _ = run("gsettings", &["set", "org.gnome.desktop.background", "picture-uri-dark", &uri]);
            let _ = run("gsettings", &["set", "org.gnome.desktop.background", "picture-options", opt]);
            return Ok(());
        }
    }
    if have("feh") {
        let flag = match mode {
            WallpaperMode::Fill => "--bg-fill",
            WallpaperMode::Tile => "--bg-tile",
            WallpaperMode::Center => "--bg-center",
        };
        return run("feh", &[flag, &path_s]);
    }
    let name = if desktop.is_empty() { "this desktop".to_string() } else { format!("this desktop ({desktop})") };
    bail!("Paint can't set the background on {name}. Supported: GNOME, KDE Plasma, Cinnamon, MATE, XFCE, Budgie, or any desktop with feh. The picture was saved as {path_s}.")
}

/// `file://` URI for a path, percent-encoding everything but unreserved characters and '/'.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn file_uri(p: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// The picture tiled from the top-left, or centred on black, on a `w` x `h` canvas.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn compose_for_screen(p: &Pixmap, mode: WallpaperMode, w: u32, h: u32) -> Pixmap {
    let (w, h) = (w.clamp(1, crate::doc::MAX_DIM), h.clamp(1, crate::doc::MAX_DIM));
    let mut out = crate::raster::new_pixmap(w, h);
    out.fill(tiny_skia::Color::BLACK);
    let (pw, ph) = (p.width() as i32, p.height() as i32);
    match mode {
        WallpaperMode::Tile => {
            for y in (0..h as i32).step_by(ph as usize) {
                for x in (0..w as i32).step_by(pw as usize) {
                    crate::raster::draw_over(&mut out, p, x, y, 1.0);
                }
            }
        }
        _ => crate::raster::draw_over(&mut out, p, (w as i32 - pw) / 2, (h as i32 - ph) / 2, 1.0),
    }
    out
}

/// Run a command and return its stdout, giving up after `timeout` (a clipboard owner that never
/// answers must not freeze the app). stdout is read on a thread so a large picture can't fill
/// the pipe and deadlock the wait.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn capture(cmd: &str, args: &[&str], timeout: std::time::Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let buf = reader.join().ok()?;
                return (status.success() && !buf.is_empty()).then_some(buf);
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Pick the clipboard type to read: PNG first (lossless, keeps transparency), then other formats
/// the `image` crate decodes, then any other `image/*` type.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn preferred_image_type(types: &str) -> Option<&str> {
    const ORDER: [&str; 12] = [
        "image/png", "image/webp", "image/jpeg", "image/gif", "image/bmp", "image/x-bmp", "image/x-ms-bmp",
        "image/tiff", "image/x-icon", "image/vnd.microsoft.icon", "image/x-tga", "image/qoi",
    ];
    let types: Vec<&str> = types.lines().map(str::trim).filter(|t| !t.is_empty()).collect();
    ORDER.iter().find_map(|o| types.iter().find(|t| t.eq_ignore_ascii_case(o)).copied())
        .or_else(|| types.iter().find(|t| t.starts_with("image/")).copied())
}

/// Encoded picture bytes from the Linux clipboard in any `image/*` format, read with
/// `wl-paste` (Wayland) or `xclip` (X11) when installed. arboard only asks for `image/png`, but
/// many programs offer JPEG, BMP, WebP or GIF instead.
#[cfg(not(target_os = "macos"))]
pub fn clipboard_image_via_tools() -> Option<Vec<u8>> {
    let t = std::time::Duration::from_secs(2);
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland && have("wl-paste") {
        let types = capture("wl-paste", &["--list-types"], t)?;
        let ty = preferred_image_type(&String::from_utf8_lossy(&types))?.to_string();
        return capture("wl-paste", &["--no-newline", "--type", &ty], t);
    }
    if have("xclip") {
        let types = capture("xclip", &["-selection", "clipboard", "-t", "TARGETS", "-o"], t)?;
        let ty = preferred_image_type(&String::from_utf8_lossy(&types))?.to_string();
        return capture("xclip", &["-selection", "clipboard", "-t", &ty, "-o"], t);
    }
    None
}

/// Encoded picture data (PNG or TIFF) for a file the `image` crate can't decode (HEIC, AVIF),
/// from the system: ImageIO on macOS; on Linux, libheif's `heif-convert`, libavif's `avifdec`
/// or ImageMagick when one is installed.
pub fn decode_with_system(path: &std::path::Path) -> Option<Vec<u8>> {
    #[cfg(target_os = "macos")]
    {
        return crate::macos::image_file_data(path);
    }
    #[allow(unreachable_code)]
    {
        let input = path.to_string_lossy().into_owned();
        let t = std::time::Duration::from_secs(30);
        for tool in ["magick", "convert"] {
            if have(tool) {
                if let Some(png) = capture(tool, &[&format!("{input}[0]"), "png:-"], t) {
                    return Some(png);
                }
            }
        }
        let out = std::env::temp_dir().join(format!("unix-paint-decode-{}.png", std::process::id()));
        let out_s = out.to_string_lossy().into_owned();
        for tool in ["heif-convert", "avifdec"] {
            if have(tool) && capture_status(tool, &[&input, &out_s], t) {
                let data = std::fs::read(&out).ok();
                let _ = std::fs::remove_file(&out);
                if data.is_some() {
                    return data;
                }
            }
        }
        None
    }
}

/// Run a command to completion (or until `timeout`) and report whether it succeeded.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn capture_status(cmd: &str, args: &[&str], timeout: std::time::Duration) -> bool {
    use std::process::Stdio;
    let Ok(mut child) = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(std::time::Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Start another Paint window (a separate process), optionally opening `file` in it. Paint
/// holds one picture per window, so this is how several pictures are open at once.
pub fn open_new_window(file: Option<&std::path::Path>) -> Result<()> {
    let exe = std::env::current_exe().context("finding the Paint program")?;
    let mut cmd = Command::new(exe);
    if let Some(f) = file {
        cmd.arg(f);
    }
    let mut child = cmd.spawn().context("starting a new Paint window")?;
    // Reap it when it exits so it doesn't linger as a zombie process.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn list_printers() -> Vec<String> {
    let Ok(out) = Command::new("lpstat").arg("-e").output() else { return vec![] };
    let mut v: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    // Put the default destination first.
    if let Ok(d) = Command::new("lpstat").arg("-d").output() {
        let s = String::from_utf8_lossy(&d.stdout);
        if let Some(def) = s.split(':').nth(1).map(|x| x.trim().to_string()) {
            if let Some(i) = v.iter().position(|p| *p == def) {
                let p = v.remove(i);
                v.insert(0, p);
            }
        }
    }
    v
}

/// Paper sizes offered for printing, by their CUPS media names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Paper {
    A3,
    A4,
    A5,
    Letter,
    Legal,
    Tabloid,
}

impl Paper {
    pub const ALL: [Paper; 6] = [Paper::A4, Paper::Letter, Paper::Legal, Paper::A3, Paper::A5, Paper::Tabloid];

    pub fn name(self) -> &'static str {
        match self {
            Paper::A3 => "A3",
            Paper::A4 => "A4",
            Paper::A5 => "A5",
            Paper::Letter => "Letter",
            Paper::Legal => "Legal",
            Paper::Tabloid => "Tabloid",
        }
    }

    /// Portrait width and height in millimetres.
    pub fn size_mm(self) -> (f32, f32) {
        match self {
            Paper::A3 => (297.0, 420.0),
            Paper::A4 => (210.0, 297.0),
            Paper::A5 => (148.0, 210.0),
            Paper::Letter => (215.9, 279.4),
            Paper::Legal => (215.9, 355.6),
            Paper::Tabloid => (279.4, 431.8),
        }
    }

    /// Letter in the US and Canada (and a few others), A4 elsewhere, from the locale.
    pub fn for_locale() -> Paper {
        let loc = ["LC_PAPER", "LC_ALL", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or_default();
        let letter = ["_US", "_CA", "_MX", "_PH", "_CL", "_CO", "_VE"].iter().any(|c| loc.contains(c));
        if letter { Paper::Letter } else { Paper::A4 }
    }
}

pub struct PrintOptions {
    pub printer: Option<String>,
    pub paper: Paper,
    pub copies: u32,
    pub landscape: bool,
    pub fit: bool,
    pub scale: f32,
    pub center_h: bool,
    pub center_v: bool,
    pub margin_mm: f32,
}

/// CUPS `position` value for the centring choices.
fn position(center_h: bool, center_v: bool) -> &'static str {
    match (center_h, center_v) {
        (true, true) => "center",
        (true, false) => "top",
        (false, true) => "left",
        (false, false) => "top-left",
    }
}

pub fn print(p: &Pixmap, title: &str, dpi: f32, o: &PrintOptions) -> Result<()> {
    if !have("lp") {
        bail!("The `lp` command (CUPS) is not available.");
    }
    let path = write_png(p, "print-job.png")?;
    let copies = o.copies.to_string();
    let margin_pt = ((o.margin_mm / 25.4) * 72.0).round().to_string();
    let mut args: Vec<String> = vec!["-t".into(), title.into(), "-n".into(), copies];
    if let Some(d) = &o.printer {
        args.push("-d".into());
        args.push(d.clone());
    }
    for opt in [
        format!("media={}", o.paper.name()),
        // CUPS knows "landscape" but not "portrait"; orientation-requested=3 is portrait.
        if o.landscape { "landscape".to_string() } else { "orientation-requested=3".to_string() },
        if o.fit { "fit-to-page".to_string() } else { format!("ppi={}", (dpi * 100.0 / o.scale.max(1.0)).round()) },
        format!("page-left={margin_pt}"),
        format!("page-right={margin_pt}"),
        format!("page-top={margin_pt}"),
        format!("page-bottom={margin_pt}"),
        format!("position={}", position(o.center_h, o.center_v)),
    ] {
        args.push("-o".into());
        args.push(opt);
    }
    args.push(path.to_string_lossy().into_owned());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run("lp", &refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;

    #[test]
    fn file_uris_are_percent_encoded() {
        assert_eq!(file_uri(std::path::Path::new("/home/a b/ü#1.png")), "file:///home/a%20b/%C3%BC%231.png");
    }

    #[test]
    fn wallpaper_tiles_and_centres_at_screen_size() {
        let mut p = crate::raster::new_pixmap(3, 2);
        p.fill(Rgba::rgb(255, 0, 0).to_skia());
        let t = compose_for_screen(&p, WallpaperMode::Tile, 7, 5);
        assert_eq!((t.width(), t.height()), (7, 5));
        assert_eq!(crate::raster::get_pixel(&t, 6, 4), Some(Rgba::rgb(255, 0, 0)));
        let c = compose_for_screen(&p, WallpaperMode::Center, 7, 5);
        assert_eq!(crate::raster::get_pixel(&c, 0, 0), Some(Rgba::BLACK));
        assert_eq!(crate::raster::get_pixel(&c, 3, 2), Some(Rgba::rgb(255, 0, 0)));
    }

    #[test]
    fn clipboard_type_preference() {
        assert_eq!(preferred_image_type("TARGETS\nimage/jpeg\nimage/png\ntext/plain"), Some("image/png"));
        assert_eq!(preferred_image_type("image/bmp\nimage/jpeg"), Some("image/jpeg"));
        assert_eq!(preferred_image_type("image/avif\ntext/html"), Some("image/avif"));
        assert_eq!(preferred_image_type("text/plain\nUTF8_STRING"), None);
    }

    #[test]
    fn capture_reads_output_and_times_out() {
        let t = std::time::Duration::from_secs(5);
        assert_eq!(capture("sh", &["-c", "printf abc"], t).as_deref(), Some(&b"abc"[..]));
        let slow = capture("sh", &["-c", "sleep 5"], std::time::Duration::from_millis(100));
        assert!(slow.is_none());
    }

    #[test]
    fn print_position_follows_both_centring_choices() {
        assert_eq!(super::position(true, true), "center");
        assert_eq!(super::position(true, false), "top");
        assert_eq!(super::position(false, true), "left");
        assert_eq!(super::position(false, false), "top-left");
    }
}
