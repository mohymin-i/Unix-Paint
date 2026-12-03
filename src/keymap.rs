//! Keyboard shortcuts. Every command can be given a key combination in File → Settings →
//! Keyboard shortcuts, and each can be switched off without losing its keys. On Linux none has
//! one to start with; on macOS the standard ⌘ keys (⌘Z, ⌘C, ⌘+, ...) are filled in the first time
//! (see `add_mac_keys`).
//!
//! Some keys are not shortcuts and always work: typing and moving the caret in a text box,
//! Esc (cancel, deselect, leave full screen, close a dialog), the arrow keys nudging a selection,
//! copy/paste inside ordinary text fields, and modifier keys held while dragging.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    New,
    Open,
    NewWindow,
    Save,
    SaveAs,
    Print,
    PageSetup,
    ImportFile,
    Properties,
    Settings,
    Exit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    InvertSelection,
    DeleteSelection,
    Crop,
    Resize,
    RotateRight,
    RotateLeft,
    Rotate180,
    FlipHorizontal,
    FlipVertical,
    InvertColors,
    ClearImage,
    ZoomIn,
    ZoomOut,
    FitToWindow,
    ActualSize,
    Rulers,
    Gridlines,
    StatusBar,
    Thumbnail,
    LayersPanel,
    FullScreen,
    Minimize,
    ShortcutEditor,
    Select,
    FreeFormSelect,
    Pencil,
    Fill,
    Text,
    Eraser,
    Picker,
    Magnifier,
    Brush,
    Shapes,
    SizeDown,
    SizeUp,
    Bold,
    Italic,
    Underline,
    Strikethrough,
    AddLayer,
    DuplicateLayer,
    DeleteLayer,
    MergeDown,
}

/// (action, stable id used in the settings file, name shown to the user, group)
pub const ACTIONS: &[(Action, &str, &str, &str)] = &[
    (Action::New, "new", "New", "File"),
    (Action::Open, "open", "Open", "File"),
    (Action::NewWindow, "new_window", "New window", "File"),
    (Action::Save, "save", "Save", "File"),
    (Action::SaveAs, "save_as", "Save as", "File"),
    (Action::Print, "print", "Print", "File"),
    (Action::PageSetup, "page_setup", "Page setup", "File"),
    (Action::ImportFile, "import_file", "Import / paste from file", "File"),
    (Action::Properties, "properties", "Image properties", "File"),
    (Action::Settings, "settings", "Settings", "File"),
    (Action::Exit, "exit", "Exit", "File"),
    (Action::Undo, "undo", "Undo", "Edit"),
    (Action::Redo, "redo", "Redo", "Edit"),
    (Action::Cut, "cut", "Cut", "Edit"),
    (Action::Copy, "copy", "Copy", "Edit"),
    (Action::Paste, "paste", "Paste", "Edit"),
    (Action::SelectAll, "select_all", "Select all", "Edit"),
    (Action::InvertSelection, "invert_selection", "Invert selection", "Edit"),
    (Action::DeleteSelection, "delete_selection", "Delete selection", "Edit"),
    (Action::Crop, "crop", "Crop to selection", "Image"),
    (Action::Resize, "resize", "Resize and skew", "Image"),
    (Action::RotateRight, "rotate_right", "Rotate right 90°", "Image"),
    (Action::RotateLeft, "rotate_left", "Rotate left 90°", "Image"),
    (Action::Rotate180, "rotate_180", "Rotate 180°", "Image"),
    (Action::FlipHorizontal, "flip_horizontal", "Flip horizontal", "Image"),
    (Action::FlipVertical, "flip_vertical", "Flip vertical", "Image"),
    (Action::InvertColors, "invert_colors", "Invert colors", "Image"),
    (Action::ClearImage, "clear_image", "Clear image", "Image"),
    (Action::ZoomIn, "zoom_in", "Zoom in", "View"),
    (Action::ZoomOut, "zoom_out", "Zoom out", "View"),
    (Action::FitToWindow, "fit_to_window", "Fit to window", "View"),
    (Action::ActualSize, "actual_size", "Actual size (100%)", "View"),
    (Action::Rulers, "rulers", "Rulers", "View"),
    (Action::Gridlines, "gridlines", "Gridlines", "View"),
    (Action::StatusBar, "status_bar", "Status bar", "View"),
    (Action::Thumbnail, "thumbnail", "Thumbnail", "View"),
    (Action::LayersPanel, "layers_panel", "Layers panel", "View"),
    (Action::FullScreen, "full_screen", "Full screen", "View"),
    (Action::Minimize, "minimize", "Minimize window", "View"),
    (Action::ShortcutEditor, "shortcut_editor", "Keyboard shortcuts", "View"),
    (Action::Select, "tool_select", "Rectangular selection", "Tools"),
    (Action::FreeFormSelect, "tool_free_form_select", "Free-form selection", "Tools"),
    (Action::Pencil, "tool_pencil", "Pencil", "Tools"),
    (Action::Fill, "tool_fill", "Fill with color", "Tools"),
    (Action::Text, "tool_text", "Text", "Tools"),
    (Action::Eraser, "tool_eraser", "Eraser", "Tools"),
    (Action::Picker, "tool_picker", "Color picker", "Tools"),
    (Action::Magnifier, "tool_magnifier", "Magnifier", "Tools"),
    (Action::Brush, "tool_brush", "Brush", "Tools"),
    (Action::Shapes, "tool_shapes", "Shapes", "Tools"),
    (Action::SizeDown, "size_down", "Decrease size", "Tools"),
    (Action::SizeUp, "size_up", "Increase size", "Tools"),
    (Action::Bold, "text_bold", "Bold", "Text"),
    (Action::Italic, "text_italic", "Italic", "Text"),
    (Action::Underline, "text_underline", "Underline", "Text"),
    (Action::Strikethrough, "text_strikethrough", "Strikethrough", "Text"),
    (Action::AddLayer, "layer_add", "Add layer", "Layers"),
    (Action::DuplicateLayer, "layer_duplicate", "Duplicate layer", "Layers"),
    (Action::DeleteLayer, "layer_delete", "Delete layer", "Layers"),
    (Action::MergeDown, "layer_merge_down", "Merge down", "Layers"),
];

impl Action {
    pub fn id(self) -> &'static str {
        ACTIONS.iter().find(|a| a.0 == self).map(|a| a.1).unwrap_or("")
    }

    pub fn label(self) -> &'static str {
        ACTIONS.iter().find(|a| a.0 == self).map(|a| a.2).unwrap_or("")
    }

    /// Actions that repeat while their keys are held down.
    pub fn repeats(self) -> bool {
        matches!(self, Action::ZoomIn | Action::ZoomOut | Action::SizeDown | Action::SizeUp | Action::Undo | Action::Redo)
    }
}

/// A key with modifiers. `command` is Ctrl on Linux and ⌘ on macOS; `ctrl` is the separate
/// Control key on macOS (always false elsewhere).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combo {
    /// egui's name for the key ("S", "F5", "ArrowLeft", "Plus", ...).
    pub key: String,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub ctrl: bool,
}

impl Combo {
    pub fn new(key: egui::Key, m: egui::Modifiers) -> Combo {
        let mac = cfg!(target_os = "macos");
        Combo {
            key: key.name().to_string(),
            // egui sets `command` for ⌘ on macOS and for Ctrl elsewhere.
            command: m.command || m.mac_cmd || (!mac && m.ctrl),
            shift: m.shift,
            alt: m.alt,
            ctrl: mac && m.ctrl,
        }
    }

    pub fn key(&self) -> Option<egui::Key> {
        egui::Key::from_name(&self.key)
    }

    /// Exactly these modifiers and this key (Ctrl+S doesn't fire for Ctrl+Shift+S).
    pub fn matches(&self, key: egui::Key, m: egui::Modifiers) -> bool {
        self.key() == Some(key) && *self == Combo::new(key, m)
    }

    /// How the combination is written on this platform: "Ctrl+Shift+S", or "⇧⌘S" on macOS.
    pub fn label(&self) -> String {
        let key = match self.key() {
            Some(k) => key_symbol(k),
            None => self.key.clone(),
        };
        if cfg!(target_os = "macos") {
            let mut s = String::new();
            for (on, sym) in [(self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.command, "⌘")] {
                if on {
                    s.push_str(sym);
                }
            }
            s + &key
        } else {
            let mut parts: Vec<&str> = Vec::new();
            for (on, name) in [(self.command, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")] {
                if on {
                    parts.push(name);
                }
            }
            parts.push(&key);
            parts.join("+")
        }
    }
}

fn key_symbol(k: egui::Key) -> String {
    use egui::Key;
    let mac = cfg!(target_os = "macos");
    match k {
        Key::ArrowLeft => "←".into(),
        Key::ArrowRight => "→".into(),
        Key::ArrowUp => "↑".into(),
        Key::ArrowDown => "↓".into(),
        Key::Backspace if mac => "⌫".into(),
        Key::Delete if mac => "⌦".into(),
        Key::Enter if mac => "↩".into(),
        Key::Tab if mac => "⇥".into(),
        Key::PageUp => "PgUp".into(),
        Key::PageDown => "PgDn".into(),
        Key::Plus => "+".into(),
        Key::Minus => "-".into(),
        Key::Equals => "=".into(),
        Key::Comma => ",".into(),
        Key::Period => ".".into(),
        Key::OpenBracket => "[".into(),
        Key::CloseBracket => "]".into(),
        Key::Slash => "/".into(),
        Key::Backslash => "\\".into(),
        Key::Semicolon => ";".into(),
        Key::Quote => "'".into(),
        Key::Backtick => "`".into(),
        other => other.symbol_or_name().to_string(),
    }
}

/// One command's shortcut: its keys (if any were chosen) and whether it is switched on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub combo: Option<Combo>,
    pub enabled: bool,
}

/// All shortcuts, by action id. Commands without keys are simply missing.
pub type Keymap = BTreeMap<String, Binding>;

/// The keys that run `a`, when it has some and is switched on.
pub fn active(map: &Keymap, a: Action) -> Option<&Combo> {
    let b = map.get(a.id())?;
    if b.enabled { b.combo.as_ref() } else { None }
}

/// The command that a key press runs, if any.
pub fn find(map: &Keymap, key: egui::Key, m: egui::Modifiers) -> Option<Action> {
    let bound = |key, m| ACTIONS.iter().map(|x| x.0).find(|&a| active(map, a).is_some_and(|c| c.matches(key, m)));
    bound(key, m).or_else(|| mac_twin(key, m).and_then(|(key, m)| bound(key, m)))
}

/// On a Mac some keys stand for each other, unless a command uses the pressed one itself: ⌘+ is
/// typed as ⌘=, ⇧⌘= or on the keypad, and the delete key is Backspace (⌫) on every keyboard but
/// also Delete (⌦) on full-size ones.
fn mac_twin(key: egui::Key, m: egui::Modifiers) -> Option<(egui::Key, egui::Modifiers)> {
    use egui::Key;
    if !cfg!(target_os = "macos") {
        return None;
    }
    let unshifted = egui::Modifiers { shift: false, ..m };
    match key {
        Key::Plus | Key::Equals if m.command => Some((Key::Plus, unshifted)),
        Key::Minus if m.command => Some((Key::Minus, unshifted)),
        Key::Backspace => Some((Key::Delete, m)),
        Key::Delete => Some((Key::Backspace, m)),
        _ => None,
    }
}

/// The keys shown next to `a` in menus and tooltips ("" when it has none, or is off).
pub fn label(map: &Keymap, a: Action) -> String {
    active(map, a).map(Combo::label).unwrap_or_default()
}

/// "Save" or "Save (Ctrl+S)" for a tooltip.
pub fn tip(map: &Keymap, text: &str, a: Action) -> String {
    match active(map, a) {
        Some(c) => format!("{text} ({})", c.label()),
        None => text.to_string(),
    }
}

/// Give `a` the keys `combo` and switch it on. Another action using the same keys loses them;
/// its name is returned.
pub fn assign(map: &mut Keymap, a: Action, combo: Combo) -> Option<&'static str> {
    let mut taken_from = None;
    for (id, b) in map.iter_mut() {
        if id != a.id() && b.combo.as_ref() == Some(&combo) {
            b.combo = None;
            b.enabled = false;
            taken_from = ACTIONS.iter().find(|x| x.1 == id.as_str()).map(|x| x.2);
        }
    }
    map.insert(a.id().to_string(), Binding { combo: Some(combo), enabled: true });
    taken_from
}

/// The usual shortcuts on this system, offered as a one-click starting point in the editor:
/// classic Paint's on Linux, the Mac's on macOS.
pub fn usual_keys() -> Keymap {
    if cfg!(target_os = "macos") { mac_preset() } else { paint_preset() }
}

/// Fill in the standard Mac keys for every command the user hasn't given (or denied) keys yet,
/// leaving alone keys already used for something else. Done once, so that shortcuts cleared or
/// switched off later stay that way.
pub fn add_mac_keys(map: &mut Keymap) {
    for (id, b) in mac_preset() {
        if !map.contains_key(&id) && !map.values().any(|x| x.combo == b.combo) {
            map.insert(id, b);
        }
    }
}

/// What a Mac user expects: the system's own keys first (⌘W closes, ⇧⌘Z redoes, ⌘, opens
/// Settings, ⌘+ and ⌘- zoom as in Preview), and Paint's where macOS has no convention. ⌘Q, ⌘H and
/// ⌥⌘H belong to the app menu.
fn mac_preset() -> Keymap {
    use egui::{Key, Modifiers as M};
    let cmd = M::COMMAND;
    let cmd_shift = M::COMMAND | M::SHIFT;
    let cmd_opt = M::COMMAND | M::ALT;
    keymap_of(&[
        (Action::New, Key::N, cmd),
        (Action::NewWindow, Key::N, cmd_shift),
        (Action::Open, Key::O, cmd),
        (Action::Save, Key::S, cmd),
        (Action::SaveAs, Key::S, cmd_shift),
        (Action::Print, Key::P, cmd),
        (Action::PageSetup, Key::P, cmd_shift),
        (Action::Properties, Key::E, cmd),
        (Action::Settings, Key::Comma, cmd),
        (Action::Exit, Key::W, cmd),
        (Action::Undo, Key::Z, cmd),
        (Action::Redo, Key::Z, cmd_shift),
        (Action::Cut, Key::X, cmd),
        (Action::Copy, Key::C, cmd),
        (Action::Paste, Key::V, cmd),
        (Action::SelectAll, Key::A, cmd),
        (Action::DeleteSelection, Key::Backspace, M::NONE),
        (Action::Crop, Key::X, cmd_shift),
        (Action::Resize, Key::I, cmd_opt),
        (Action::InvertColors, Key::I, cmd_shift),
        (Action::ZoomIn, Key::Plus, cmd),
        (Action::ZoomOut, Key::Minus, cmd),
        (Action::ActualSize, Key::Num0, cmd),
        (Action::FitToWindow, Key::Num9, cmd),
        (Action::Rulers, Key::R, cmd),
        (Action::Gridlines, Key::G, cmd),
        (Action::FullScreen, Key::F, cmd | M::CTRL),
        (Action::Minimize, Key::M, cmd),
        (Action::ShortcutEditor, Key::Slash, cmd),
        (Action::SizeDown, Key::OpenBracket, M::NONE),
        (Action::SizeUp, Key::CloseBracket, M::NONE),
        (Action::Bold, Key::B, cmd),
        (Action::Italic, Key::I, cmd),
        (Action::Underline, Key::U, cmd),
    ])
}

fn paint_preset() -> Keymap {
    use egui::{Key, Modifiers as M};
    let cmd = M::COMMAND;
    let cmd_shift = M::COMMAND | M::SHIFT;
    keymap_of(&[
        (Action::New, Key::N, cmd),
        (Action::Open, Key::O, cmd),
        (Action::Save, Key::S, cmd),
        (Action::SaveAs, Key::F12, M::NONE),
        (Action::Print, Key::P, cmd),
        (Action::Properties, Key::E, cmd),
        (Action::Undo, Key::Z, cmd),
        (Action::Redo, Key::Y, cmd),
        (Action::Cut, Key::X, cmd),
        (Action::Copy, Key::C, cmd),
        (Action::Paste, Key::V, cmd),
        (Action::SelectAll, Key::A, cmd),
        (Action::DeleteSelection, Key::Delete, M::NONE),
        (Action::Crop, Key::X, cmd_shift),
        (Action::Resize, Key::W, cmd),
        (Action::InvertColors, Key::I, cmd_shift),
        (Action::ClearImage, Key::N, cmd_shift),
        (Action::ZoomIn, Key::PageUp, cmd),
        (Action::ZoomOut, Key::PageDown, cmd),
        (Action::Rulers, Key::R, cmd),
        (Action::Gridlines, Key::G, cmd),
        (Action::FullScreen, Key::F11, M::NONE),
        (Action::ShortcutEditor, Key::F1, M::NONE),
        (Action::Bold, Key::B, cmd),
        (Action::Italic, Key::I, cmd),
        (Action::Underline, Key::U, cmd),
    ])
}

fn keymap_of(list: &[(Action, egui::Key, egui::Modifiers)]) -> Keymap {
    list.iter().map(|&(a, k, m)| (a.id().to_string(), Binding { combo: Some(Combo::new(k, m)), enabled: true })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};

    #[test]
    fn ids_are_unique_and_every_action_is_listed() {
        let mut ids: Vec<&str> = ACTIONS.iter().map(|a| a.1).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ACTIONS.len());
        assert_eq!(Action::Underline.id(), "text_underline");
    }

    #[test]
    fn nothing_is_bound_by_default() {
        let map = Keymap::new();
        for &(a, ..) in ACTIONS {
            assert!(active(&map, a).is_none());
        }
        assert!(crate::settings::Settings::default().shortcuts.is_empty());
    }

    #[test]
    fn matching_is_exact() {
        let save = Combo::new(Key::S, Modifiers::COMMAND);
        assert!(save.matches(Key::S, Modifiers::COMMAND));
        assert!(!save.matches(Key::S, Modifiers::COMMAND | Modifiers::SHIFT));
        assert!(!save.matches(Key::S, Modifiers::NONE));
        assert!(!save.matches(Key::D, Modifiers::COMMAND));
    }

    #[test]
    fn assigning_moves_keys_and_disabling_keeps_them() {
        let mut map = Keymap::new();
        let k = Combo::new(Key::K, Modifiers::COMMAND);
        assert_eq!(assign(&mut map, Action::Save, k.clone()), None);
        assert_eq!(active(&map, Action::Save), Some(&k));
        assert_eq!(assign(&mut map, Action::Open, k.clone()), Some("Save"));
        assert_eq!(active(&map, Action::Save), None);
        map.get_mut(Action::Open.id()).unwrap().enabled = false;
        assert_eq!(active(&map, Action::Open), None);
        assert_eq!(map[Action::Open.id()].combo, Some(k));
    }

    #[test]
    fn settings_round_trip() {
        for map in [paint_preset(), mac_preset()] {
            let json = serde_json::to_string(&map).unwrap();
            let back: Keymap = serde_json::from_str(&json).unwrap();
            assert_eq!(back, map);
            assert!(active(&back, Action::Save).unwrap().matches(Key::S, Modifiers::COMMAND));
        }
    }

    #[test]
    fn presets_use_each_combination_once() {
        for map in [paint_preset(), mac_preset()] {
            for (id, b) in &map {
                assert!(!map.iter().any(|(other, x)| other != id && x.combo == b.combo), "{id} shares its keys");
            }
        }
    }

    #[test]
    fn mac_keys_respect_what_the_user_chose() {
        let mut map = Keymap::new();
        // ⌘Z runs something else, and Copy is switched off with keys of its own.
        assign(&mut map, Action::ClearImage, Combo::new(Key::Z, Modifiers::COMMAND));
        assign(&mut map, Action::Copy, Combo::new(Key::K, Modifiers::COMMAND));
        map.get_mut(Action::Copy.id()).unwrap().enabled = false;
        add_mac_keys(&mut map);
        assert_eq!(find(&map, Key::Z, Modifiers::COMMAND), Some(Action::ClearImage));
        assert_eq!(active(&map, Action::Undo), None);
        assert_eq!(active(&map, Action::Copy), None);
        assert_eq!(find(&map, Key::X, Modifiers::COMMAND), Some(Action::Cut));
        assert_eq!(find(&map, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT), Some(Action::Redo));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_key_twins() {
        let mut map = mac_preset();
        let (cmd, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        for (k, m) in [(Key::Plus, cmd), (Key::Plus, cmd | shift), (Key::Equals, cmd), (Key::Equals, cmd | shift)] {
            assert_eq!(find(&map, k, m), Some(Action::ZoomIn));
        }
        assert_eq!(find(&map, Key::Minus, cmd | shift), Some(Action::ZoomOut));
        assert_eq!(find(&map, Key::Equals, Modifiers::NONE), None);
        assert_eq!(find(&map, Key::Backspace, Modifiers::NONE), Some(Action::DeleteSelection));
        assert_eq!(find(&map, Key::Delete, Modifiers::NONE), Some(Action::DeleteSelection));
        // A command that uses the key itself comes first.
        assign(&mut map, Action::Resize, Combo::new(Key::Equals, cmd));
        assert_eq!(find(&map, Key::Equals, cmd), Some(Action::Resize));
        assert_eq!(find(&map, Key::Plus, cmd), Some(Action::ZoomIn));
    }
}
