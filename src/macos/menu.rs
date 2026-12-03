//! The menu bar at the top of the screen: the same File, Edit and View menus as in the window, plus
//! the Window menu every Mac app has and Settings in the app menu (which winit creates).
//!
//! Choosing an item only queues its command; `PaintApp` runs it on its next frame and afterwards
//! tells `sync` what the menus should show. The keys next to the items are the user's shortcuts,
//! but pressing them normally goes to the window as before (see `MainMenu`), so that recording a
//! shortcut, typing in a text field and holding a key down keep working. In a file dialog the
//! standard editing keys (⌘C, ⌘V, ...) go to the dialog.

use crate::io::Format;
use crate::keymap::{self, ACTIONS, Action, Combo, Keymap};
use crate::settings::ThemePref;
use egui::Key;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSMenu, NSMenuItem, NSPanel, NSWindow};
use objc2_foundation::{NSDictionary, NSInteger, NSNumber, NSProcessInfo, NSString, NSUserDefaults};
use std::path::PathBuf;
use std::sync::Mutex;

/// What the menus show, as of the app's last frame.
#[derive(Clone, Default, PartialEq)]
pub struct MenuState {
    /// A dialog of Paint's own is open.
    pub dialog: bool,
    /// An ordinary text field (in a dialog, the font size, ...) has the keyboard.
    pub text_field: bool,
    /// The shortcut editor is waiting for keys.
    pub recording: bool,
    pub has_selection: bool,
    /// There is something to cut or copy.
    pub can_copy: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// "Undo Draw text", or just "Undo".
    pub undo: String,
    pub redo: String,
    /// The View switches that are on.
    pub checked: Vec<Action>,
    pub theme: ThemePref,
    pub keys: Keymap,
    pub recent: Vec<PathBuf>,
}

pub enum Command {
    Run(Action),
    Choose(Choice),
    OpenRecent(PathBuf),
}

static STATE: Mutex<Option<MenuState>> = Mutex::new(None);
static QUEUE: Mutex<Vec<Command>> = Mutex::new(Vec::new());

/// A command with a fixed choice instead of keys of its own, offered in a submenu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    SaveAs(Format),
    Theme(ThemePref),
}

/// Tags: an action's place in `ACTIONS` plus one, a choice's place in `CHOICES` plus `CHOICE`, or
/// a recent file's place plus `RECENT`.
const CHOICE: NSInteger = 500;
const RECENT_MENU: NSInteger = 999;
const RECENT: NSInteger = 1000;

const CHOICES: &[(Choice, &str)] = &[
    (Choice::SaveAs(Format::Png), "PNG Picture…"),
    (Choice::SaveAs(Format::Jpeg), "JPEG Picture…"),
    (Choice::SaveAs(Format::Bmp), "BMP Picture…"),
    (Choice::SaveAs(Format::Gif), "GIF Picture…"),
    (Choice::SaveAs(Format::Tiff), "TIFF Picture…"),
    (Choice::SaveAs(Format::WebP), "WEBP Picture…"),
    (Choice::SaveAs(Format::Ico), "ICO Icon…"),
    (Choice::SaveAs(Format::Project), "Paint Project…"),
    (Choice::Theme(ThemePref::Light), "Light"),
    (Choice::Theme(ThemePref::Dark), "Dark"),
    (Choice::Theme(ThemePref::System), "Use System Setting"),
];

enum Entry {
    Item(Action, &'static str),
    /// A submenu with the choices this accepts.
    Choose(&'static str, fn(Choice) -> bool),
    OpenRecent,
    Separator,
}
use Entry::{Choose, Item, OpenRecent, Separator};

const FILE: &[Entry] = &[
    Item(Action::New, "New"),
    Item(Action::NewWindow, "New Window"),
    Item(Action::Open, "Open…"),
    OpenRecent,
    Separator,
    Item(Action::Save, "Save"),
    Item(Action::SaveAs, "Save As…"),
    Choose("Save As Type", |c| matches!(c, Choice::SaveAs(_))),
    Separator,
    Item(Action::Properties, "Image Properties…"),
    Separator,
    Item(Action::PageSetup, "Page Setup…"),
    Item(Action::Print, "Print…"),
    Separator,
    Item(Action::Exit, "Close"),
];

const EDIT: &[Entry] = &[
    Item(Action::Undo, "Undo"),
    Item(Action::Redo, "Redo"),
    Separator,
    Item(Action::Cut, "Cut"),
    Item(Action::Copy, "Copy"),
    Item(Action::Paste, "Paste"),
    Item(Action::ImportFile, "Paste from File…"),
    Item(Action::DeleteSelection, "Delete Selection"),
    Separator,
    Item(Action::SelectAll, "Select All"),
    Item(Action::InvertSelection, "Invert Selection"),
    Item(Action::Crop, "Crop to Selection"),
    Separator,
    Item(Action::Resize, "Resize and Skew…"),
    Item(Action::InvertColors, "Invert Colors"),
    Item(Action::ClearImage, "Clear Image"),
];

const VIEW: &[Entry] = &[
    Item(Action::ZoomIn, "Zoom In"),
    Item(Action::ZoomOut, "Zoom Out"),
    Item(Action::FitToWindow, "Fit to Window"),
    Item(Action::ActualSize, "Actual Size"),
    Separator,
    Item(Action::Rulers, "Rulers"),
    Item(Action::Gridlines, "Gridlines"),
    Item(Action::StatusBar, "Status Bar"),
    Item(Action::Thumbnail, "Thumbnail"),
    Item(Action::LayersPanel, "Layers Panel"),
    Separator,
    Item(Action::FullScreen, "Enter Full Screen"),
    Separator,
    Choose("App Theme", |c| matches!(c, Choice::Theme(_))),
    Item(Action::ShortcutEditor, "Keyboard Shortcuts…"),
];

fn state<R>(f: impl FnOnce(&MenuState) -> R) -> R {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

fn push(c: Command) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(c);
    super::wake();
}

/// Commands chosen from the menu bar since the last call.
pub fn take_commands() -> Vec<Command> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Editing commands chosen since the last call, for a text field that has the keyboard. Others
/// stay in the queue.
pub fn take_edit_commands() -> Vec<Action> {
    let mut out = Vec::new();
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| match c {
        Command::Run(a) if edit_selector(*a).is_some() => {
            out.push(*a);
            false
        }
        _ => true,
    });
    out
}

/// The standard Cocoa message for an editing command, understood by every text field.
fn edit_selector(a: Action) -> Option<Sel> {
    Some(match a {
        Action::Undo => sel!(undo:),
        Action::Redo => sel!(redo:),
        Action::Cut => sel!(cut:),
        Action::Copy => sel!(copy:),
        Action::Paste => sel!(paste:),
        Action::SelectAll => sel!(selectAll:),
        _ => return None,
    })
}

/// A system dialog (Open, Save, About) has the keyboard rather than Paint's window.
fn in_panel(app: &NSApplication) -> bool {
    app.modalWindow().is_some() || app.keyWindow().is_some_and(|w| w.downcast_ref::<NSPanel>().is_some())
}

fn enabled(s: &MenuState, a: Action) -> bool {
    if s.text_field && edit_selector(a).is_some() {
        return true;
    }
    if s.dialog {
        return a == Action::Minimize;
    }
    match a {
        Action::Undo => s.can_undo,
        Action::Redo => s.can_redo,
        Action::Cut | Action::Copy => s.can_copy,
        Action::DeleteSelection | Action::Crop => s.has_selection,
        _ => true,
    }
}

// ---------------------------------------------------------------------------------------------
// Keys

/// The characters AppKit uses for keys that don't type one.
const SPECIAL: &[(Key, char)] = &[
    (Key::Enter, '\r'),
    (Key::Tab, '\t'),
    (Key::Space, ' '),
    (Key::Escape, '\u{1b}'),
    (Key::ArrowUp, '\u{f700}'),
    (Key::ArrowDown, '\u{f701}'),
    (Key::ArrowLeft, '\u{f702}'),
    (Key::ArrowRight, '\u{f703}'),
    (Key::Home, '\u{f729}'),
    (Key::End, '\u{f72b}'),
    (Key::PageUp, '\u{f72c}'),
    (Key::PageDown, '\u{f72d}'),
];
/// F1; F2 and up follow.
const F1: u32 = 0xf704;

/// `c` as a menu item's key equivalent. `None` for keys a menu can't show.
fn key_equivalent(c: &Combo) -> Option<(String, NSEventModifierFlags)> {
    let key = c.key()?;
    let special = SPECIAL.iter().find(|x| x.0 == key).map(|x| x.1);
    let function = key.name().strip_prefix('F').and_then(|n| n.parse::<u32>().ok());
    let ch = match key {
        // Menus draw these as ⌫ and ⌦; the keys themselves send other characters (see `key_of`).
        Key::Backspace => '\u{8}',
        Key::Delete => '\u{7f}',
        _ => special.or_else(|| function.and_then(|n| char::from_u32(F1 + n - 1))).or_else(|| {
            let s = key.symbol_or_name();
            // egui draws the minus key as "−" (U+2212).
            let s = if key == Key::Minus { "-" } else { s };
            let mut chars = s.chars();
            chars.next().filter(|_| chars.next().is_none()).map(|c| c.to_ascii_lowercase())
        })?,
    };
    let mut m = NSEventModifierFlags::empty();
    for (on, flag) in [
        (c.command, NSEventModifierFlags::Command),
        (c.shift, NSEventModifierFlags::Shift),
        (c.alt, NSEventModifierFlags::Option),
        (c.ctrl, NSEventModifierFlags::Control),
    ] {
        if on {
            m |= flag;
        }
    }
    Some((ch.to_string(), m))
}

/// The key that typed `chars` (an event's `charactersIgnoringModifiers`).
fn key_of(chars: &str) -> Option<Key> {
    let c = chars.chars().next()?;
    match c {
        '\u{7f}' => Some(Key::Backspace),
        '\u{f728}' => Some(Key::Delete),
        _ if (F1..F1 + 35).contains(&(c as u32)) => Key::from_name(&format!("F{}", c as u32 - F1 + 1)),
        _ => SPECIAL.iter().find(|x| x.1 == c).map(|x| x.0).or_else(|| Key::from_name(chars)),
    }
}

/// The key and modifiers of a key press, as the window would report them to egui.
fn pressed(event: &NSEvent) -> Option<(Key, egui::Modifiers)> {
    let f = event.modifierFlags();
    let cmd = f.contains(NSEventModifierFlags::Command);
    let m = egui::Modifiers {
        alt: f.contains(NSEventModifierFlags::Option),
        ctrl: f.contains(NSEventModifierFlags::Control),
        shift: f.contains(NSEventModifierFlags::Shift),
        mac_cmd: cmd,
        command: cmd,
    };
    let key = event.charactersIgnoringModifiers().and_then(|s| key_of(&s.to_string()));
    // Layouts without Latin letters (Cyrillic, Greek, ...) have them while ⌘ is down.
    let key = key.or_else(|| event.charactersByApplyingModifiers(NSEventModifierFlags::Command).and_then(|s| key_of(&s.to_string())));
    Some((key?, m))
}

/// What ⌘X, ⌘C, ... mean in a file dialog, whatever the user's own shortcuts are.
fn panel_selector(key: Key, m: egui::Modifiers) -> Option<Sel> {
    if !m.command || m.alt || m.ctrl {
        return None;
    }
    Some(match (key, m.shift) {
        (Key::X, false) => sel!(cut:),
        (Key::C, false) => sel!(copy:),
        (Key::V, false) => sel!(paste:),
        (Key::A, false) => sel!(selectAll:),
        (Key::Z, false) => sel!(undo:),
        (Key::Z, true) => sel!(redo:),
        (Key::W, false) => sel!(performClose:),
        _ => return None,
    })
}

/// Where a key press that AppKit offers the menu bar should go.
enum Route {
    /// The menu: a matching item runs.
    Menu,
    /// On to the window, as an ordinary key press.
    Window,
    /// To the system dialog in front, as this message.
    Panel(Sel),
}

fn route(app: &NSApplication, event: &NSEvent) -> Route {
    let key = pressed(event);
    // ⌘Q, ⌘H and ⌥⌘H are the app menu's, always.
    if key.is_some_and(|(k, m)| m.command && !m.shift && !m.ctrl && (k == Key::H || (k == Key::Q && !m.alt))) {
        return Route::Menu;
    }
    let (bound, recording) = state(|s| (key.is_some_and(|(k, m)| keymap::find(&s.keys, k, m).is_some()), s.recording));
    if in_panel(app) {
        match key.and_then(|(k, m)| panel_selector(k, m)) {
            Some(sel) => Route::Panel(sel),
            None if bound => Route::Window,
            None => Route::Menu,
        }
    } else if app.keyWindow().is_some() && (bound || recording) {
        Route::Window
    } else {
        Route::Menu
    }
}

/// Bring an item up to date as its menu opens. Returns whether it is enabled.
fn validate(app: &NSApplication, item: &NSMenuItem) -> bool {
    let panel = in_panel(app);
    let tag = item.tag();
    if tag >= CHOICE {
        let (dialog, theme) = state(|s| (s.dialog, s.theme));
        let on = choice_of(tag) == Some(Choice::Theme(theme));
        item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        return !panel && !dialog;
    }
    let Some(a) = action_of(tag) else { return true };
    // Nothing is asked of AppKit while the state is locked: it could call back here.
    let (title, on, enabled) = state(|s| {
        let on = s.checked.contains(&a);
        let plain = panel || s.text_field;
        let title = match a {
            Action::Undo => Some(if plain { "Undo".to_string() } else { s.undo.clone() }),
            Action::Redo => Some(if plain { "Redo".to_string() } else { s.redo.clone() }),
            Action::FullScreen => Some(if on { "Exit Full Screen" } else { "Enter Full Screen" }.to_string()),
            _ => None,
        };
        (title, on, enabled(s, a))
    });
    match title {
        Some(t) => item.setTitle(&NSString::from_str(&t)),
        None => item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff }),
    }
    if panel {
        // SAFETY: only looks for a responder.
        edit_selector(a).is_some_and(|sel| unsafe { app.targetForAction(sel) }.is_some())
    } else {
        enabled
    }
}

define_class!(
    /// The menu bar. AppKit offers it every key press with ⌘ before the window sees it. Paint's
    /// own shortcuts are passed on to the window; the rest (⌘Q, ⌘H, window tiling, Services) and
    /// keys pressed while no window can take them (minimised) work as in any menu.
    // SAFETY: NSMenu has no subclassing requirements, and `MainMenu` doesn't implement `Drop`.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaintMainMenu"]
    struct MainMenu;

    impl MainMenu {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            match route(&NSApplication::sharedApplication(self.mtm()), event) {
                // SAFETY: the superclass's own method, with its own argument.
                Route::Menu => unsafe { msg_send![super(self), performKeyEquivalent: event] },
                Route::Window => false,
                // SAFETY: standard editing messages, which take the sender as their argument.
                Route::Panel(sel) => unsafe { NSApplication::sharedApplication(self.mtm()).sendAction_to_from(sel, None, None) },
            }
        }
    }
);

define_class!(
    /// Receives the menu items' clicks and decides which are enabled.
    // SAFETY: NSObject has no subclassing requirements, and `Target` doesn't implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaintMenuTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(paintCommand:))]
        fn command(&self, item: &NSMenuItem) {
            let app = NSApplication::sharedApplication(self.mtm());
            let tag = item.tag();
            if tag >= RECENT {
                if let Some(p) = state(|s| s.recent.get((tag - RECENT) as usize).cloned()) {
                    push(Command::OpenRecent(p));
                }
            } else if let Some(c) = choice_of(tag) {
                push(Command::Choose(c));
            } else if let Some(a) = action_of(tag) {
                if !in_panel(&app) {
                    push(Command::Run(a));
                } else if let Some(sel) = edit_selector(a) {
                    // SAFETY: as in `perform_key_equivalent`.
                    unsafe { app.sendAction_to_from(sel, None, Some(item)) };
                }
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            validate(&NSApplication::sharedApplication(self.mtm()), item)
        }

        /// Without this AppKit disables every item while a file dialog is open.
        #[unsafe(method(worksWhenModal))]
        fn works_when_modal(&self) -> bool {
            true
        }
    }
);

fn action_of(tag: NSInteger) -> Option<Action> {
    ACTIONS.get(usize::try_from(tag).ok()?.checked_sub(1)?).map(|x| x.0)
}

fn choice_of(tag: NSInteger) -> Option<Choice> {
    CHOICES.get(usize::try_from(tag.checked_sub(CHOICE)?).ok()?).map(|x| x.0)
}

// ---------------------------------------------------------------------------------------------
// Building and updating

fn command_item(target: &Target, title: &str, tag: NSInteger) -> Retained<NSMenuItem> {
    let mtm = target.mtm();
    // SAFETY: the target implements `paintCommand:`, takes a menu item, and is never freed.
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(sel!(paintCommand:)),
            &NSString::new(),
        );
        item.setTarget(Some(target));
        item.setTag(tag);
        item
    }
}

fn action_item(target: &Target, a: Action, title: &str) -> Retained<NSMenuItem> {
    let i = ACTIONS.iter().position(|x| x.0 == a).expect("every action is listed");
    command_item(target, title, i as NSInteger + 1)
}

/// Add a menu called `title` to `bar` (or, as a submenu, to another menu).
fn add_menu(bar: &NSMenu, title: &str) -> (Retained<NSMenuItem>, Retained<NSMenu>) {
    let mtm = bar.mtm();
    let title = NSString::from_str(title);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    let item = NSMenuItem::new(mtm);
    item.setTitle(&title);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    (item, menu)
}

fn fill(menu: &NSMenu, target: &Target, entries: &[Entry]) {
    for e in entries {
        match e {
            Item(a, title) => menu.addItem(&action_item(target, *a, title)),
            Choose(title, accepts) => {
                let (_, sub) = add_menu(menu, title);
                for (i, (_, title)) in CHOICES.iter().enumerate().filter(|(_, (c, _))| accepts(*c)) {
                    sub.addItem(&command_item(target, title, CHOICE + i as NSInteger));
                }
            }
            OpenRecent => {
                let (item, sub) = add_menu(menu, "Open Recent");
                item.setTag(RECENT_MENU);
                fill_recent(&sub, target, &[]);
            }
            Separator => menu.addItem(&NSMenuItem::separatorItem(menu.mtm())),
        }
    }
}

fn fill_recent(menu: &NSMenu, target: &Target, recent: &[PathBuf]) {
    menu.removeAllItems();
    for (i, p) in recent.iter().enumerate() {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        menu.addItem(&command_item(target, &name, RECENT + i as NSInteger));
    }
    if recent.is_empty() {
        // Without an action it is greyed out.
        let none = NSMenuItem::new(menu.mtm());
        none.setTitle(&NSString::from_str("No Recent Files"));
        menu.addItem(&none);
    }
}

thread_local! {
    /// The target of every item; set once the menus exist. (AppKit doesn't keep targets alive.)
    static TARGET: std::cell::OnceCell<Retained<Target>> = const { std::cell::OnceCell::new() };
}

/// Keep AppKit from adding items that make no sense here. It decides while the application
/// launches, so call this before that.
pub fn prepare() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // View has Paint's own full-screen command (which hides the tools); don't add a second one.
    let off = NSNumber::numberWithBool(false);
    let defaults = NSDictionary::from_slices(&[&*NSString::from_str("NSFullScreenMenuItemEverywhere")], &[off.as_ref() as &AnyObject]);
    // SAFETY: a property-list value, as defaults must be. (Registered, not written to disk.)
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
    // Every window is a process of its own, so windows can't be each other's tabs.
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
}

/// Build the menu bar around the app menu winit made.
pub fn install() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: `init` of NSObject and of NSMenu, neither of which needs more setup.
    let target: Retained<Target> = unsafe { msg_send![super(Target::alloc(mtm).set_ivars(())), init] };
    let bar: Retained<MainMenu> = unsafe { msg_send![super(MainMenu::alloc(mtm).set_ivars(())), init] };

    if let Some(old) = app.mainMenu()
        && let Some(item) = old.itemAtIndex(0)
    {
        old.removeItem(&item);
        bar.addItem(&item);
        if let Some(menu) = item.submenu() {
            // winit names the items after the executable ("Quit unix-paint").
            let process = NSProcessInfo::processInfo().processName().to_string();
            for i in menu.itemArray().iter() {
                i.setTitle(&NSString::from_str(&i.title().to_string().replace(&process, "Paint")));
            }
            // About Paint, separator, Settings…, separator, Services, ...
            if menu.numberOfItems() >= 2 {
                menu.insertItem_atIndex(&action_item(&target, Action::Settings, "Settings…"), 2);
                menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 3);
            }
        }
    }
    for (title, items) in [("File", FILE), ("Edit", EDIT), ("View", VIEW)] {
        fill(&add_menu(&bar, title).1, &target, items);
    }
    let (_, window) = add_menu(&bar, "Window");
    window.addItem(&action_item(&target, Action::Minimize, "Minimize"));
    // SAFETY: NSWindow's own zoom command, found through the responder chain.
    let zoom = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str("Zoom"), Some(sel!(performZoom:)), &NSString::new())
    };
    window.addItem(&zoom);
    app.setMainMenu(Some(&bar));
    app.setWindowsMenu(Some(&window));
    TARGET.with(|t| {
        let _ = t.set(target);
    });
}

/// Remember what the menus should show, and update what AppKit doesn't ask about when a menu
/// opens: the shortcuts and the recent files. Cheap when nothing changed.
pub fn sync(new: MenuState) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref() == Some(&new) {
        return;
    }
    let keys = guard.as_ref().is_none_or(|old| old.keys != new.keys);
    let recent = guard.as_ref().is_none_or(|old| old.recent != new.recent);
    *guard = Some(new.clone());
    // AppKit may ask `Target` about the items it is told of below.
    drop(guard);
    if !(keys || recent) {
        return;
    }
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else { return };
    for menu in bar.itemArray().iter().filter_map(|i| i.submenu()) {
        for item in menu.itemArray().iter() {
            if recent && item.tag() == RECENT_MENU {
                if let Some(m) = item.submenu() {
                    TARGET.with(|t| {
                        if let Some(t) = t.get() {
                            fill_recent(&m, t, &new.recent);
                        }
                    });
                }
            } else if keys
                && item.action() == Some(sel!(paintCommand:))
                && let Some(a) = action_of(item.tag())
            {
                let (key, m) = keymap::active(&new.keys, a).and_then(key_equivalent).unwrap_or((String::new(), NSEventModifierFlags::empty()));
                item.setKeyEquivalent(&NSString::from_str(&key));
                item.setKeyEquivalentModifierMask(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers as M;

    #[test]
    fn every_usual_key_can_be_shown_and_recognised() {
        for b in keymap::usual_keys().values() {
            let c = b.combo.as_ref().unwrap();
            let (s, _) = key_equivalent(c).unwrap_or_else(|| panic!("{}", c.label()));
            if !matches!(c.key(), Some(Key::Backspace | Key::Delete)) {
                assert_eq!(key_of(&s), c.key(), "{}", c.label());
            }
        }
        let f5 = key_equivalent(&Combo::new(Key::F5, M::NONE)).unwrap().0;
        assert_eq!(key_of(&f5), Some(Key::F5));
        assert_eq!(key_equivalent(&Combo::new(Key::F, M::NONE)).unwrap().0, "f");
        assert_eq!(key_of("\u{7f}"), Some(Key::Backspace));
        assert_eq!(key_of("\u{f728}"), Some(Key::Delete));
    }

    #[test]
    fn items_follow_the_app() {
        let mut s = MenuState::default();
        assert!(!enabled(&s, Action::Undo) && !enabled(&s, Action::Cut) && !enabled(&s, Action::Crop));
        assert!(enabled(&s, Action::Paste) && enabled(&s, Action::Save));
        s.has_selection = true;
        assert!(enabled(&s, Action::Crop));
        // A dialog blocks everything but minimising, and editing when it has a text field.
        s.dialog = true;
        assert!(!enabled(&s, Action::Crop) && !enabled(&s, Action::Save) && !enabled(&s, Action::Paste));
        assert!(enabled(&s, Action::Minimize));
        s.text_field = true;
        assert!(enabled(&s, Action::Paste) && enabled(&s, Action::Undo) && !enabled(&s, Action::Save));
    }

    #[test]
    fn tags_tell_the_items_apart() {
        assert!((ACTIONS.len() as NSInteger) < CHOICE && CHOICE + (CHOICES.len() as NSInteger) < RECENT_MENU);
        assert_eq!(action_of(0), None); // separators and submenus
        assert_eq!(action_of(1), Some(ACTIONS[0].0));
        assert_eq!(choice_of(1), None);
        assert_eq!(choice_of(CHOICE), Some(CHOICES[0].0));
        assert_eq!(choice_of(RECENT_MENU), None);
        for f in Format::SAVE_CHOICES {
            assert!(CHOICES.iter().any(|x| x.0 == Choice::SaveAs(f)), "{f:?} is missing");
        }
    }

    #[test]
    fn file_dialogs_get_the_standard_editing_keys() {
        assert_eq!(panel_selector(Key::V, M::COMMAND), Some(sel!(paste:)));
        assert_eq!(panel_selector(Key::Z, M::COMMAND | M::SHIFT), Some(sel!(redo:)));
        assert_eq!(panel_selector(Key::V, M::NONE), None);
        assert_eq!(panel_selector(Key::N, M::COMMAND | M::SHIFT), None);
    }
}
