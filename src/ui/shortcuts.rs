//! Keyboard handling: the user's own shortcuts (see `keymap`), the keys that always work
//! (Esc, arrow-key nudging), and text-box editing.

use crate::app::{After, PaintApp, Tool, ZoomRequest};
use crate::keymap::{self, Action};
use crate::ui::dialogs::Dialog;
use egui::{Key, Modifiers};

/// Mouse and modifier gestures, which aren't shortcuts and can't be changed (listed in the
/// shortcut editor for reference).
pub const GESTURES: &[(&str, &str)] = &[
    ("Esc", "Finish or cancel the current object, deselect, leave full screen; then Save as, if switched on in Settings"),
    ("Arrow keys", "Nudge a selection (Shift: 10 px)"),
    ("Shift while drawing", "Constrain lines to 45°, shapes to squares and circles"),
    ("Shift while resizing", "Keep a selection's proportions"),
    ("Right mouse button", "Draw with color 2; with the eraser, replace color 1 by color 2"),
    (if cfg!(target_os = "macos") { "⌘+drag a selection" } else { "Ctrl+drag a selection" }, "Stamp a copy"),
    ("Shift+drag a selection", "Leave a trail of copies"),
    (if cfg!(target_os = "macos") { "⌘+scroll / pinch" } else { "Ctrl+wheel / pinch" }, "Zoom at the pointer"),
    ("Space+drag / middle drag", "Pan"),
];

fn sc(ctx: &egui::Context, m: Modifiers, k: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(m, k))
}

/// Take the key presses this frame that match one of the user's shortcuts, in order.
fn take_actions(app: &PaintApp, ctx: &egui::Context) -> Vec<Action> {
    let map = &app.settings.shortcuts;
    if map.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { return true };
            match keymap::find(map, *key, *modifiers) {
                Some(a) => {
                    if !*repeat || a.repeats() {
                        out.push(a);
                    }
                    false
                }
                None => true,
            }
        });
    });
    out
}

/// Run a command (from a shortcut; menus call the same `PaintApp` methods).
pub fn run(app: &mut PaintApp, ctx: &egui::Context, a: Action) {
    match a {
        Action::New => app.request(After::New),
        Action::Open => app.request(After::Open(None)),
        Action::NewWindow => app.new_window(),
        Action::Save => {
            app.save();
        }
        Action::SaveAs => {
            app.save_as(None);
        }
        Action::Print => app.dialog = Some(Dialog::print(app)),
        Action::PageSetup => app.dialog = Some(Dialog::page_setup(app)),
        Action::ImportFile => app.import_file(),
        Action::Properties => app.dialog = Some(Dialog::properties(app)),
        Action::Settings => app.dialog = Some(Dialog::Settings),
        Action::Exit => app.request(After::Exit),
        Action::Undo => app.undo(),
        Action::Redo => app.redo(),
        Action::Cut => app.cut(),
        Action::Copy => app.copy(),
        Action::Paste => app.paste(),
        Action::SelectAll => app.select_all(),
        Action::InvertSelection => app.invert_selection(),
        Action::DeleteSelection => app.delete_selection(),
        Action::Crop => app.crop(),
        Action::Resize => app.dialog = Some(Dialog::resize(app)),
        Action::RotateRight => app.rotate(90.0),
        Action::RotateLeft => app.rotate(270.0),
        Action::Rotate180 => app.rotate(180.0),
        Action::FlipHorizontal => app.flip(true),
        Action::FlipVertical => app.flip(false),
        Action::InvertColors => app.invert_colors(),
        Action::ClearImage => app.clear_image(),
        Action::ZoomIn => app.zoom_in(None),
        Action::ZoomOut => app.zoom_out(None),
        Action::FitToWindow => app.zoom_request = Some(ZoomRequest::Fit),
        Action::ActualSize => app.zoom_request = Some(ZoomRequest::To(1.0)),
        Action::Rulers => app.settings.show_rulers = !app.settings.show_rulers,
        Action::Gridlines => app.settings.show_grid = !app.settings.show_grid,
        Action::StatusBar => app.settings.show_status_bar = !app.settings.show_status_bar,
        Action::Thumbnail => app.show_thumbnail = !app.show_thumbnail,
        Action::LayersPanel => app.settings.show_layers = !app.settings.show_layers,
        Action::FullScreen => {
            // Ask the window: on macOS its green button also enters and leaves full screen.
            app.fullscreen = !ctx.input(|i| i.viewport().fullscreen).unwrap_or(app.fullscreen);
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(app.fullscreen));
        }
        Action::Minimize => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
        Action::ShortcutEditor => app.dialog = Some(Dialog::shortcut_editor(false)),
        Action::Select => {
            app.settings.free_form_select = false;
            app.set_tool(Tool::Select);
        }
        Action::FreeFormSelect => {
            app.settings.free_form_select = true;
            app.set_tool(Tool::Select);
        }
        Action::Pencil => app.set_tool(Tool::Pencil),
        Action::Fill => app.set_tool(Tool::Fill),
        Action::Text => app.set_tool(Tool::Text),
        Action::Eraser => app.set_tool(Tool::Eraser),
        Action::Picker => app.set_tool(Tool::Picker),
        Action::Magnifier => app.set_tool(Tool::Magnifier),
        Action::Brush => app.set_tool(Tool::Brush),
        Action::Shapes => app.set_tool(Tool::Shape),
        Action::SizeDown => app.adjust_size(-1.0),
        Action::SizeUp => app.adjust_size(1.0),
        Action::Bold => app.settings.text.bold = !app.settings.text.bold,
        Action::Italic => app.settings.text.italic = !app.settings.text.italic,
        Action::Underline => app.settings.text.underline = !app.settings.text.underline,
        Action::Strikethrough => app.settings.text.strikeout = !app.settings.text.strikeout,
        Action::AddLayer => app.add_layer(),
        Action::DuplicateLayer => app.duplicate_layer(),
        Action::DeleteLayer => app.delete_layer(),
        Action::MergeDown => app.merge_down(),
    }
    if matches!(a, Action::Bold | Action::Italic | Action::Underline | Action::Strikethrough) {
        app.invalidate_text();
    }
}

pub fn handle(app: &mut PaintApp, ctx: &egui::Context) {
    if app.dialog.is_some() {
        return;
    }
    // Leave keys alone while an egui text field (font size box, a number being typed into a
    // DragValue, ...) has focus. Other focused widgets (a button reached with Tab) must not
    // switch the shortcuts off.
    if ctx.text_edit_focused() {
        return;
    }
    // Esc belongs to an open menu (which closes) or to the text field that has just lost the
    // keyboard to it.
    if ctx.input(|i| i.key_pressed(Key::Escape)) && (egui::Popup::is_any_open(ctx) || app.field_had_keyboard) {
        return;
    }
    if app.fullscreen && sc(ctx, Modifiers::NONE, Key::Escape) {
        app.fullscreen = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        return;
    }

    // Typing goes to the text box first; it passes on keys with Ctrl/⌘ and function keys.
    if app.text.is_some() {
        text_keys(app, ctx);
    }

    for a in take_actions(app, ctx) {
        run(app, ctx, a);
        if app.dialog.is_some() {
            return;
        }
    }

    // Esc always finishes or cancels what's in progress (not a configurable shortcut). With
    // nothing in progress it opens Save as, if that is switched on: on a press of its own, not
    // when the key is held down a little too long to deselect.
    let fresh = ctx.input(|i| {
        i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Escape, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none()))
            && !i.pointer.any_down()
    });
    if sc(ctx, Modifiers::NONE, Key::Escape) {
        if let Some(s) = app.stroke.take() {
            app.invalidate(s.stroke.bbox);
            app.stroke_buffers = Some(s.stroke.into_buffers());
        } else if let Some(s) = app.shape.as_mut() {
            if s.kind == crate::shapes::ShapeKind::Polygon && !s.closed {
                s.pts.pop();
            }
            app.commit_shape();
        } else if app.canvas.cancel_drag() {
            // A selection or text box being drawn out, or the canvas being resized.
        } else if app.selection.is_some() {
            app.deselect();
        } else if fresh && app.settings.esc_saves {
            app.save_as(None);
        }
    }

    // Nudge a selection with the arrow keys.
    if app.selection.is_some() {
        let step = if ctx.input(|i| i.modifiers.shift) { 10 } else { 1 };
        let mut d = (0, 0);
        for (k, v) in [(Key::ArrowLeft, (-step, 0)), (Key::ArrowRight, (step, 0)), (Key::ArrowUp, (0, -step)), (Key::ArrowDown, (0, step))] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k) || i.consume_key(Modifiers::SHIFT, k)) {
                d = v;
            }
        }
        if d != (0, 0) {
            app.lift_selection();
            if let Some(s) = app.selection.as_mut() {
                let before = s.dest;
                s.dest.x += d.0;
                s.dest.y += d.1;
                let after = s.dest;
                app.invalidate(before.union(&after).inflate(2));
            }
        }
    }
}

/// Feed typing to the text box. Text and editing keys are consumed; other keys with Ctrl/⌘ and
/// function keys are left for the shortcuts (save, bold, undo, ...).
fn text_keys(app: &mut PaintApp, ctx: &egui::Context) {
    let events: Vec<egui::Event> = ctx.input(|i| i.events.clone());
    // Which events edited the text; those never also run a shortcut.
    let mut used = vec![false; events.len()];
    for (e, consumed) in events.into_iter().zip(&mut used) {
        let Some(t) = app.text.as_mut() else { break };
        match e {
            // Composed input (dead keys, CJK input methods) arrives as an IME commit.
            egui::Event::Text(s) => {
                t.insert(&s);
                *consumed = true;
            }
            egui::Event::Ime(egui::ImeEvent::Commit(s)) => {
                t.preedit.clear();
                t.insert(&s);
                *consumed = true;
            }
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                t.preedit = text;
                *consumed = true;
            }
            egui::Event::Copy => {
                app.copy();
                *consumed = true;
            }
            egui::Event::Cut => {
                if let Some(s) = t.selected_text() {
                    let _ = crate::io::clipboard_set_text(s);
                    t.backspace();
                }
                *consumed = true;
            }
            egui::Event::Paste(s) => {
                t.insert(&s);
                *consumed = true;
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => {
                let ext = modifiers.shift;
                // ⌘ with the arrows jumps to the ends of the line or the text on macOS.
                let mac_cmd = cfg!(target_os = "macos") && modifiers.mac_cmd;
                // Word-wise moves and deletes: ⌥ on macOS, Ctrl elsewhere.
                let word = if cfg!(target_os = "macos") { modifiers.alt } else { modifiers.ctrl };
                *consumed = true;
                match key {
                    Key::ArrowLeft if mac_cmd => t.home(ext),
                    Key::ArrowRight if mac_cmd => t.end(ext),
                    Key::ArrowUp if mac_cmd => t.text_start(ext),
                    Key::ArrowDown if mac_cmd => t.text_end(ext),
                    Key::Backspace if mac_cmd => t.delete_line_back(),
                    Key::ArrowLeft if word => t.word_left(ext),
                    Key::ArrowRight if word => t.word_right(ext),
                    Key::Backspace if word => t.delete_word_back(),
                    Key::Delete if word => t.delete_word_forward(),
                    Key::Backspace => t.backspace(),
                    Key::Delete => t.delete(),
                    Key::Enter => t.insert("\n"),
                    Key::ArrowLeft => t.left(ext),
                    Key::ArrowRight => t.right(ext),
                    Key::ArrowUp => t.vertical(-1, ext),
                    Key::ArrowDown => t.vertical(1, ext),
                    Key::Home => t.home(ext),
                    Key::End => t.end(ext),
                    Key::Escape => {
                        app.commit_text();
                    }
                    _ => *consumed = false,
                }
            }
            _ => {}
        }
    }
    if used.contains(&true) {
        app.invalidate_text();
    }
    // While typing, plain keys (tool letters, Delete, arrows, Esc) must not reach the global
    // handler; clipboard events were handled above.
    ctx.input_mut(|i| {
        let mut used = used.into_iter();
        i.events.retain(|e| !used.next().unwrap_or(false) && match e {
            egui::Event::Text(_) | egui::Event::Ime(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) | egui::Event::PasteImage(_) => false,
            // Command chords and function keys still reach the shortcuts.
            egui::Event::Key { key, modifiers, .. } => modifiers.command || is_function_key(*key),
            _ => true,
        });
    });
}

fn is_function_key(k: Key) -> bool {
    k.name().strip_prefix('F').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
