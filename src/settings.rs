//! Persistent user preferences (the Unix counterpart of Paint's `CAttributeStore` registry
//! profile): per-tool sizes and opacities, colours, view toggles, text style, recent files.

use crate::brush::{BrushKind, Media};
use crate::color::Rgba;
use crate::shapes::ShapeKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TextStyle {
    pub family: String,
    pub size_pt: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// 0 = left, 1 = center, 2 = right
    pub align: u8,
    /// Fill the text box with the secondary colour.
    pub fill_background: bool,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: String::new(),
            size_pt: 11.0,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            align: 0,
            fill_background: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub primary: Rgba,
    pub secondary: Rgba,
    pub custom_colors: Vec<Rgba>,
    pub brush: BrushKind,
    pub shape: ShapeKind,
    pub sizes: HashMap<String, f32>,
    pub opacities: HashMap<String, f32>,
    pub outline: Media,
    pub fill: Media,
    pub shape_size: f32,
    pub transparent_selection: bool,
    pub free_form_select: bool,
    pub text: TextStyle,
    pub show_rulers: bool,
    pub show_grid: bool,
    pub show_status_bar: bool,
    pub show_layers: bool,
    pub theme: ThemePref,
    pub recent: Vec<PathBuf>,
    pub new_width: u32,
    pub new_height: u32,
    pub units: Units,
    /// Saving edits to a picture opened from disk writes a copy and leaves the original alone.
    pub save_edits_as_copy: bool,
    /// Ask (copy or replace?) the first time an opened picture is saved.
    pub ask_before_saving: bool,
    /// Files this app wrote, with their modification time then. Reopening one that hasn't changed
    /// since saves in place again instead of offering to keep "the original".
    pub saved_files: Vec<SavedFile>,
    /// Anti-aliased edges for the brush, calligraphy, marker, solid shapes and text. Off by
    /// default: classic Paint draws hard edges, which also keeps the fill bucket halo-free.
    pub smooth_edges: bool,
    /// Smooth (interpolated) resizing, stretching, skewing and free rotation. Off by default:
    /// nearest-neighbour keeps pixel art and screenshots crisp, as classic Paint did.
    pub smooth_resize: bool,
    /// Fill bucket tolerance in percent (0 = only the exact colour).
    pub fill_tolerance: u8,
    /// On the bottom layer over a visible background, the eraser paints colour 2 like classic
    /// Paint instead of cutting a transparent hole. Upper layers always erase to transparency.
    pub classic_eraser: bool,
    /// JPEG quality used when saving, 1-100 (asked for in Save as).
    pub jpeg_quality: u8,
    /// Ask before saving in a format that loses layers, transparency, colors or size.
    pub warn_before_lossy_save: bool,
    /// Window size (in points) and state when Paint last closed.
    pub window: Option<WindowState>,
    /// The tool in use when Paint last closed ("Pencil", "Brush", ...).
    pub last_tool: Option<String>,
    /// Page setup, used when printing.
    pub page: PageSetup,
    /// Keyboard shortcuts (see `keymap`).
    pub shortcuts: crate::keymap::Keymap,
    /// The standard Mac keys have been filled in once (macOS only; see `add_mac_keys`).
    pub mac_keys_added: bool,
    /// Esc opens "Save as" when there is nothing to finish, cancel or close. On by default on
    /// macOS only: on Linux no key runs a command until the user asks for it.
    pub esc_saves: bool,
    /// Commands shown in the quick-access toolbar next to the menus (action ids).
    pub quick_access: Vec<String>,
    /// The settings as this window last read or wrote them, so saving only overwrites what this
    /// window changed (another Paint window may have saved changes of its own meanwhile).
    #[serde(skip)]
    base: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSetup {
    pub paper: crate::platform::Paper,
    pub fit: bool,
    /// Percent of normal size when not fitting to the page.
    pub scale: f32,
    pub center_h: bool,
    pub center_v: bool,
    pub margin_mm: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup { paper: crate::platform::Paper::for_locale(), fit: true, scale: 100.0, center_h: true, center_v: true, margin_mm: 19.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedFile {
    pub path: PathBuf,
    /// Modification time in milliseconds since the Unix epoch.
    pub modified_ms: u64,
}

/// A file's modification time in milliseconds since the Unix epoch.
pub fn modified_ms(p: &Path) -> Option<u64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Units {
    #[default]
    Pixels,
    Inches,
    Centimeters,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            primary: Rgba::BLACK,
            secondary: Rgba::WHITE,
            custom_colors: Vec::new(),
            brush: BrushKind::Brush,
            shape: ShapeKind::Rectangle,
            sizes: HashMap::new(),
            opacities: HashMap::new(),
            outline: Media::Solid,
            fill: Media::None,
            shape_size: 3.0,
            transparent_selection: false,
            free_form_select: false,
            text: TextStyle::default(),
            show_rulers: false,
            show_grid: false,
            show_status_bar: true,
            show_layers: false,
            theme: ThemePref::System,
            recent: Vec::new(),
            new_width: crate::doc::DEFAULT_WIDTH,
            new_height: crate::doc::DEFAULT_HEIGHT,
            units: Units::Pixels,
            save_edits_as_copy: true,
            ask_before_saving: true,
            saved_files: Vec::new(),
            smooth_edges: false,
            smooth_resize: false,
            fill_tolerance: 0,
            classic_eraser: true,
            jpeg_quality: 92,
            warn_before_lossy_save: true,
            window: None,
            last_tool: None,
            page: PageSetup::default(),
            shortcuts: crate::keymap::Keymap::new(),
            mac_keys_added: false,
            esc_saves: cfg!(target_os = "macos"),
            quick_access: vec!["save".into(), "undo".into(), "redo".into()],
            base: None,
        }
    }
}

const MAX_SAVED_FILES: usize = 100;

fn key(k: BrushKind) -> String {
    format!("{k:?}")
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("unix-paint").join("settings.json"))
    }

    pub fn load() -> Self {
        let mut s = Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default();
        s.sanitize();
        s.base = serde_json::to_value(&s).ok();
        s
    }

    /// On macOS, fill in the standard ⌘ shortcuts the first time Paint runs. Saved straight away,
    /// so that clearing them in one window isn't undone by another that filled them in too.
    pub fn add_mac_keys(&mut self) {
        if cfg!(target_os = "macos") && !self.mac_keys_added {
            crate::keymap::add_mac_keys(&mut self.shortcuts);
            self.mac_keys_added = true;
            self.save();
        }
    }

    /// Read settings JSON, keeping every field that parses: one bad or outdated value only
    /// resets that value, not the whole file.
    pub fn parse(text: &str) -> Self {
        let Ok(serde_json::Value::Object(loaded)) = serde_json::from_str::<serde_json::Value>(text) else {
            return Settings::default();
        };
        if let Ok(s) = serde_json::from_value(serde_json::Value::Object(loaded.clone())) {
            return s;
        }
        let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(Settings::default()) else {
            return Settings::default();
        };
        for (k, v) in loaded {
            let previous = merged.insert(k.clone(), v);
            if serde_json::from_value::<Settings>(serde_json::Value::Object(merged.clone())).is_err() {
                match previous {
                    Some(p) => merged.insert(k, p),
                    None => merged.remove(&k),
                };
            }
        }
        serde_json::from_value(serde_json::Value::Object(merged)).unwrap_or_default()
    }

    /// Bring hand-edited or stale values back into range so they can't break the app.
    pub fn sanitize(&mut self) {
        let max = crate::doc::MAX_DIM;
        self.new_width = self.new_width.clamp(1, max);
        self.new_height = self.new_height.clamp(1, max);
        self.shape_size = if self.shape_size.is_finite() { self.shape_size.clamp(1.0, 50.0) } else { 3.0 };
        self.text.size_pt = if self.text.size_pt.is_finite() { self.text.size_pt.clamp(1.0, 999.0) } else { 11.0 };
        self.text.align = self.text.align.min(2);
        self.primary.a = 255;
        self.secondary.a = 255;
        self.custom_colors.truncate(10);
        self.recent.truncate(10);
        self.saved_files.truncate(MAX_SAVED_FILES);
        self.fill_tolerance = self.fill_tolerance.min(100);
        self.jpeg_quality = self.jpeg_quality.clamp(1, 100);
        self.page.scale = if self.page.scale.is_finite() { self.page.scale.clamp(10.0, 400.0) } else { 100.0 };
        self.page.margin_mm = if self.page.margin_mm.is_finite() { self.page.margin_mm.clamp(0.0, 50.0) } else { 19.0 };
        if let Some(w) = &mut self.window {
            if !(w.width.is_finite() && w.height.is_finite()) {
                self.window = None;
            } else {
                w.width = w.width.clamp(640.0, 16384.0);
                w.height = w.height.clamp(420.0, 16384.0);
            }
        }
    }

    /// Fill tolerance as the largest per-channel difference that still counts as a match.
    pub fn fill_tolerance_channels(&self) -> u8 {
        (self.fill_tolerance.min(100) as u32 * 255 / 100) as u8
    }

    pub fn save(&mut self) {
        if let Some(p) = Self::path() {
            self.save_to(&p);
        }
    }

    /// Write the settings, merged with what's in the file now: only values this window changed
    /// since it last read or wrote the file replace the file's, so two open windows don't undo
    /// each other's changes. Afterwards this window also has the other's changes.
    fn save_to(&mut self, p: &Path) {
        let Ok(serde_json::Value::Object(ours)) = serde_json::to_value(&*self) else { return };
        let theirs = std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        let mut merged = match theirs {
            Some(serde_json::Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        };
        let base = self.base.as_ref().and_then(|b| b.as_object());
        for (k, v) in ours {
            if base.is_none_or(|b| b.get(&k) != Some(&v)) {
                merged.insert(k, v);
            }
        }
        let merged = serde_json::Value::Object(merged);
        let Ok(text) = serde_json::to_string_pretty(&merged) else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write-then-rename so a crash mid-write can't leave a truncated file.
        // The pid keeps two running instances from writing the same temporary file.
        let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, p).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        let mut now = Self::parse(&text);
        now.sanitize();
        now.base = serde_json::to_value(&now).ok();
        *self = now;
    }

    pub fn size(&self, k: BrushKind) -> f32 {
        let (lo, hi) = k.size_range();
        self.sizes.get(&key(k)).copied().unwrap_or(k.default_size()).clamp(lo, hi)
    }

    pub fn set_size(&mut self, k: BrushKind, v: f32) {
        let (lo, hi) = k.size_range();
        self.sizes.insert(key(k), v.round().clamp(lo, hi));
    }

    pub fn opacity(&self, k: BrushKind) -> f32 {
        self.opacities.get(&key(k)).copied().unwrap_or(1.0).clamp(0.01, 1.0)
    }

    pub fn set_opacity(&mut self, k: BrushKind, v: f32) {
        self.opacities.insert(key(k), v.clamp(0.01, 1.0));
    }

    pub fn add_recent(&mut self, p: PathBuf) {
        self.recent.retain(|r| r != &p);
        self.recent.insert(0, p);
        self.recent.truncate(10);
    }

    /// Remember that this app just wrote `p`.
    pub fn note_saved(&mut self, p: &Path) {
        self.saved_files.retain(|f| f.path != p);
        if let Some(modified_ms) = modified_ms(p) {
            self.saved_files.insert(0, SavedFile { path: p.to_path_buf(), modified_ms });
            self.saved_files.truncate(MAX_SAVED_FILES);
        }
    }

    /// Whether `p` is a file this app wrote and nobody has changed since.
    pub fn saved_by_us(&self, p: &Path) -> bool {
        let Some(m) = modified_ms(p) else { return false };
        self.saved_files.iter().any(|f| f.path == p && f.modified_ms == m)
    }

    pub fn add_custom_color(&mut self, c: Rgba) {
        self.custom_colors.retain(|x| *x != c);
        self.custom_colors.insert(0, c);
        self.custom_colors.truncate(10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_field_keeps_the_rest() {
        let s = Settings::parse(r#"{"new_width": 640, "theme": "NoSuchTheme", "show_grid": true}"#);
        assert_eq!(s.new_width, 640);
        assert!(s.show_grid);
        assert_eq!(s.theme, Settings::default().theme);
        assert_eq!(Settings::parse("not json").new_width, Settings::default().new_width);
    }

    #[test]
    fn two_windows_keep_each_others_changes() {
        let dir = std::env::temp_dir().join(format!("unix-paint-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        let _ = std::fs::remove_file(&p);
        let start = |p: &Path| {
            let mut s = std::fs::read_to_string(p).map(|t| Settings::parse(&t)).unwrap_or_default();
            s.base = serde_json::to_value(&s).ok();
            s
        };
        let mut a = start(&p);
        let mut b = start(&p);
        // Window A turns on gridlines and saves; window B, opened earlier, changes the theme.
        a.show_grid = true;
        a.save_to(&p);
        b.theme = ThemePref::Dark;
        b.save_to(&p);
        let disk = start(&p);
        assert!(disk.show_grid, "B's save must not undo A's change");
        assert_eq!(disk.theme, ThemePref::Dark);
        assert!(b.show_grid, "B picks up A's change");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembers_files_it_saved_until_they_change() {
        let dir = std::env::temp_dir().join(format!("unix-paint-saved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("mine.png");
        std::fs::write(&p, b"x").unwrap();
        let mut s = Settings::default();
        assert!(!s.saved_by_us(&p));
        s.note_saved(&p);
        assert!(s.saved_by_us(&p));
        // Someone else rewrites it later: no longer ours.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
        assert!(!s.saved_by_us(&p));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
