//! Text tool: an editable text box rendered with cosmic-text, rasterised onto the layer on commit.

use crate::color::Rgba;
use crate::raster;
use crate::settings::TextStyle;
use cosmic_text::{
    Align, Attrs, Buffer, Color, Cursor, Family, FontSystem, Metrics, Shaping, Style, SwashCache, UnderlineStyle,
    Weight, Wrap,
};
use tiny_skia::{Pixmap, PremultipliedColorU8};

pub struct TextEngine {
    pub fonts: FontSystem,
    cache: SwashCache,
    pub families: Vec<String>,
    pub default_family: String,
}

impl TextEngine {
    pub fn new() -> Self {
        let fonts = FontSystem::new();
        let mut families: Vec<String> = fonts
            .db()
            .faces()
            .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
            .filter(|n| !n.starts_with('.'))
            .collect();
        families.sort_by_key(|a| a.to_lowercase());
        families.dedup();
        let prefer = ["Segoe UI", "Inter", "Noto Sans", "Cantarell", "Ubuntu", "DejaVu Sans", "Helvetica Neue", "Arial"];
        let default_family = prefer
            .iter()
            .find(|p| families.iter().any(|f| f == *p))
            .map(|s| s.to_string())
            .or_else(|| families.first().cloned())
            .unwrap_or_else(|| "sans-serif".into());
        TextEngine { fonts, cache: SwashCache::new(), families, default_family }
    }

    /// Raw bytes of the regular face of a family, for using it as the UI font, plus the face's
    /// index within the file (macOS ships most fonts as `.ttc` collections).
    pub fn family_bytes(&self, family: &str) -> Option<(Vec<u8>, u32)> {
        let db = self.fonts.db();
        let face = db.faces().find(|f| {
            f.families.iter().any(|(n, _)| n == family) && f.style == fontdb_style_normal() && f.weight.0 == 400
        })?;
        db.with_face_data(face.id, |data, index| (data.to_vec(), index))
    }
}

fn fontdb_style_normal() -> cosmic_text::fontdb::Style {
    cosmic_text::fontdb::Style::Normal
}

pub struct TextBox {
    /// Box position and size in document pixels.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub text: String,
    /// Byte offset of the caret in `text`.
    pub caret: usize,
    /// Selection anchor (byte offset), if a range is selected.
    pub anchor: Option<usize>,
    /// Text the input method is still composing (shown at the caret, not yet part of `text`).
    pub preedit: String,
    buffer: Option<Buffer>,
    /// (text, caret) before each edit, for Ctrl+Z inside the box. Typing a word is one step.
    edits: Vec<(String, usize)>,
    /// (text, caret) that undo took away, for redo inside the box.
    undone: Vec<(String, usize)>,
    /// The last edit was typing a character, so the next one joins its undo step.
    typing: bool,
    /// The last rendering, with what it was made from.
    rendered: Option<(RenderKey, Pixmap)>,
}

pub fn pt_to_px(pt: f32, dpi: f32) -> f32 {
    pt * dpi / 72.0
}

impl TextBox {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        TextBox {
            x,
            y,
            w: w.max(8.0),
            h: h.max(8.0),
            text: String::new(),
            caret: 0,
            anchor: None,
            preedit: String::new(),
            buffer: None,
            edits: Vec::new(),
            undone: Vec::new(),
            typing: false,
            rendered: None,
        }
    }

    /// What's needed to bring this box back for editing after it was drawn onto the canvas.
    pub fn record(&self, style: &TextStyle, color: Rgba, background: Option<Rgba>) -> TextRecord {
        TextRecord { x: self.x, y: self.y, w: self.w, h: self.h, text: self.text.clone(), style: style.clone(), color, background }
    }

    /// A live box with the recorded text, caret at the end.
    pub fn from_record(r: &TextRecord) -> Self {
        let mut t = TextBox::new(r.x, r.y, r.w, r.h);
        t.text = r.text.clone();
        t.caret = t.text.len();
        t
    }

    /// Remember the state before an edit. Consecutive typed characters share one step, so
    /// Ctrl+Z takes back a word at a time rather than a letter.
    fn checkpoint(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.edits.push((self.text.clone(), self.caret));
            if self.edits.len() > 200 {
                self.edits.remove(0);
            }
        }
        self.undone.clear();
        self.typing = typing;
    }

    /// Undo the last edit made in this box. False when there is none left.
    pub fn undo_edit(&mut self) -> bool {
        let Some(state) = self.edits.pop() else { return false };
        self.undone.push((self.text.clone(), self.caret));
        self.restore(state)
    }

    /// Put back the last edit that `undo_edit` took away. False when there is none.
    pub fn redo_edit(&mut self) -> bool {
        let Some(state) = self.undone.pop() else { return false };
        self.edits.push((self.text.clone(), self.caret));
        self.restore(state)
    }

    pub fn can_redo_edit(&self) -> bool {
        !self.undone.is_empty()
    }

    fn restore(&mut self, (text, caret): (String, usize)) -> bool {
        self.text = text;
        self.caret = caret.min(self.text.len());
        self.anchor = None;
        self.typing = false;
        true
    }

    fn attrs<'a>(style: &'a TextStyle, family: &'a str, color: Rgba) -> Attrs<'a> {
        let mut a = Attrs::new().family(Family::Name(family)).color(Color::rgba(color.r, color.g, color.b, color.a));
        if style.bold {
            a = a.weight(Weight::BOLD);
        }
        if style.italic {
            a = a.style(Style::Italic);
        }
        if style.underline {
            a = a.underline(UnderlineStyle::Single);
        }
        if style.strikeout {
            a = a.strikethrough();
        }
        a
    }

    /// Lay out the text; grows the box height to fit like Paint's text box.
    pub fn layout(&mut self, eng: &mut TextEngine, style: &TextStyle, dpi: f32) {
        let px = pt_to_px(style.size_pt, dpi).max(1.0);
        let metrics = Metrics::new(px, (px * 1.25).ceil());
        let family = if style.family.is_empty() { eng.default_family.clone() } else { style.family.clone() };
        let buffer = self.buffer.get_or_insert_with(|| Buffer::new(&mut eng.fonts, metrics));
        buffer.set_metrics(metrics);
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(self.w), None);
        let align = match style.align {
            1 => Align::Center,
            2 => Align::Right,
            _ => Align::Left,
        };
        buffer.set_text(&self.text, &Self::attrs(style, &family, Rgba::BLACK), Shaping::Advanced, Some(align));
        buffer.shape_until_scroll(&mut eng.fonts, false);
        let mut bottom: f32 = metrics.line_height;
        for run in buffer.layout_runs() {
            bottom = bottom.max(run.line_top + run.line_height);
        }
        self.h = self.h.max(bottom + 2.0);
    }

    fn cursor_at(&self, byte: usize) -> Cursor {
        let before = &self.text[..byte.min(self.text.len())];
        let line = before.matches('\n').count();
        let idx = before.rfind('\n').map(|i| before.len() - i - 1).unwrap_or(before.len());
        Cursor::new(line, idx)
    }

    fn byte_of(&self, c: Cursor) -> usize {
        let mut off = 0;
        for (i, l) in self.text.split('\n').enumerate() {
            if i == c.line {
                return off + c.index.min(l.len());
            }
            off += l.len() + 1;
        }
        self.text.len()
    }

    /// Caret rectangle (x, top, height) relative to the box.
    pub fn caret_pos(&self) -> Option<(f32, f32, f32)> {
        let b = self.buffer.as_ref()?;
        let c = self.cursor_at(self.caret);
        let lh = b.metrics().line_height;
        Some(b.cursor_position(&c).map(|(x, y)| (x, y, lh)).unwrap_or((0.0, c.line as f32 * lh, lh)))
    }

    /// Highlight rectangles (x, y, w, h) relative to the box for the selected range.
    pub fn selection_rects(&self) -> Vec<(f32, f32, f32, f32)> {
        let (Some(a), Some(b)) = (self.anchor, self.buffer.as_ref()) else { return vec![] };
        if a == self.caret {
            return vec![];
        }
        let (s, e) = (a.min(self.caret), a.max(self.caret));
        let (cs, ce) = (self.cursor_at(s), self.cursor_at(e));
        let mut out = vec![];
        for run in b.layout_runs() {
            for (x, w) in run.highlight(cs, ce) {
                out.push((x, run.line_top, w.max(4.0), run.line_height));
            }
        }
        out
    }

    pub fn hit(&self, x: f32, y: f32) -> usize {
        match self.buffer.as_ref().and_then(|b| b.hit(x, y)) {
            Some(c) => self.byte_of(c),
            None => self.text.len(),
        }
    }

    fn delete_selection(&mut self) -> bool {
        if let Some(a) = self.anchor.take() {
            if a != self.caret {
                let (s, e) = (a.min(self.caret), a.max(self.caret));
                self.text.replace_range(s..e, "");
                self.caret = s;
                return true;
            }
        }
        false
    }

    pub fn selected_text(&self) -> Option<String> {
        let a = self.anchor?;
        if a == self.caret {
            return None;
        }
        Some(self.text[a.min(self.caret)..a.max(self.caret)].to_string())
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let mut chars = s.chars();
        let one_letter = matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_whitespace());
        self.checkpoint(one_letter && self.selected_text().is_none());
        self.delete_selection();
        self.text.insert_str(self.caret, &s);
        self.caret += s.len();
    }

    pub fn backspace(&mut self) {
        if self.selected_text().is_none() && self.caret == 0 {
            return;
        }
        self.checkpoint(false);
        if self.delete_selection() {
            return;
        }
        let prev = self.text[..self.caret].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
    }

    pub fn delete(&mut self) {
        if self.selected_text().is_none() && self.caret >= self.text.len() {
            return;
        }
        self.checkpoint(false);
        if self.delete_selection() {
            return;
        }
        let next = self.text[self.caret..].char_indices().nth(1).map(|(i, _)| self.caret + i).unwrap_or(self.text.len());
        self.text.replace_range(self.caret..next, "");
    }

    /// Start of the word before the caret (skipping spaces first), like Ctrl+← in editors.
    fn word_start_before(&self, from: usize) -> usize {
        let before = &self.text[..from];
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed.rfind(|c: char| !c.is_alphanumeric()).map(|i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0)
    }

    /// End of the word after the caret (skipping spaces first), like Ctrl+→.
    fn word_end_after(&self, from: usize) -> usize {
        let after = &self.text[from..];
        let skip = after.len() - after.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        let rest = &after[skip..];
        from + skip + rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())
    }

    pub fn word_left(&mut self, extend: bool) {
        let p = self.word_start_before(self.caret);
        self.set_caret(p, extend);
    }

    pub fn word_right(&mut self, extend: bool) {
        let p = self.word_end_after(self.caret);
        self.set_caret(p, extend);
    }

    /// Delete back to the start of the word (Ctrl+Backspace), or the selection.
    pub fn delete_word_back(&mut self) {
        if self.selected_text().is_none() {
            let p = self.word_start_before(self.caret);
            if p == self.caret {
                return;
            }
            self.anchor = Some(p);
        }
        self.backspace();
    }

    /// Delete to the end of the word (Ctrl+Delete), or the selection.
    pub fn delete_word_forward(&mut self) {
        if self.selected_text().is_none() {
            let p = self.word_end_after(self.caret);
            if p == self.caret {
                return;
            }
            self.anchor = Some(p);
        }
        self.backspace();
    }

    /// Delete back to the start of the line (⌘⌫ on macOS), or the selection.
    pub fn delete_line_back(&mut self) {
        if self.selected_text().is_none() {
            let p = self.text[..self.caret].rfind('\n').map(|i| i + 1).unwrap_or(0);
            if p == self.caret {
                return;
            }
            self.anchor = Some(p);
        }
        self.backspace();
    }

    /// Select the word at a point (double-click).
    pub fn select_word_at(&mut self, x: f32, y: f32) {
        let p = self.hit(x, y);
        let is_word = |c: char| c.is_alphanumeric();
        let start = self.text[..p].rfind(|c: char| !is_word(c)).map(|i| i + self.text[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
        let end = p + self.text[p..].find(|c: char| !is_word(c)).unwrap_or(self.text.len() - p);
        self.anchor = Some(start);
        self.caret = end;
        self.typing = false;
    }

    fn set_caret(&mut self, pos: usize, extend: bool) {
        self.typing = false;
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = pos.min(self.text.len());
    }

    pub fn left(&mut self, extend: bool) {
        let p = self.text[..self.caret].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        self.set_caret(p, extend);
    }

    pub fn right(&mut self, extend: bool) {
        let p = self.text[self.caret..].char_indices().nth(1).map(|(i, _)| self.caret + i).unwrap_or(self.text.len());
        self.set_caret(p, extend);
    }

    pub fn home(&mut self, extend: bool) {
        let p = self.text[..self.caret].rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.set_caret(p, extend);
    }

    pub fn end(&mut self, extend: bool) {
        let p = self.text[self.caret..].find('\n').map(|i| self.caret + i).unwrap_or(self.text.len());
        self.set_caret(p, extend);
    }

    /// Move to the very start or end of the text (⌘↑ / ⌘↓ on macOS).
    pub fn text_start(&mut self, extend: bool) {
        self.set_caret(0, extend);
    }

    pub fn text_end(&mut self, extend: bool) {
        self.set_caret(self.text.len(), extend);
    }

    pub fn vertical(&mut self, dir: i32, extend: bool) {
        if let Some((x, y, lh)) = self.caret_pos() {
            let p = self.hit(x + 0.5, y + lh * 0.5 + dir as f32 * lh);
            self.set_caret(p, extend);
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    pub fn click(&mut self, x: f32, y: f32, extend: bool) {
        let p = self.hit(x, y);
        self.set_caret(p, extend);
    }

    /// Everything the rendered box depends on: when it is unchanged, `render` reuses its pixmap.
    pub fn key(&self, style: &TextStyle, color: Rgba, background: Option<Rgba>, dpi: f32, smooth: bool) -> RenderKey {
        RenderKey { text: self.text.clone(), style: style.clone(), color, background, size: (self.w, self.h), dpi, smooth }
    }

    /// Render text (and optional background fill) into a box-sized pixmap. Without `smooth`,
    /// glyph edges are hard (each pixel fully inked or not), like classic Paint's text.
    pub fn render(
        &mut self,
        eng: &mut TextEngine,
        style: &TextStyle,
        color: Rgba,
        background: Option<Rgba>,
        dpi: f32,
        smooth: bool,
    ) -> &Pixmap {
        let key = self.key(style, color, background, dpi, smooth);
        if self.rendered.as_ref().is_none_or(|(k, _)| *k != key) {
            self.layout(eng, style, dpi);
            // Laying out can grow the box to fit the text: keyed by the size it has now, the
            // next frame finds this pixmap instead of rendering it again.
            let key = self.key(style, color, background, dpi, smooth);
            let (w, h) = (self.w.ceil().max(1.0) as u32, self.h.ceil().max(1.0) as u32);
            let mut p = raster::new_pixmap(w, h);
            if let Some(bg) = background {
                p.fill(bg.to_skia());
            }
            let family = if style.family.is_empty() { eng.default_family.clone() } else { style.family.clone() };
            let buffer = self.buffer.as_mut().unwrap();
            buffer.set_text(&self.text, &Self::attrs(style, &family, color), Shaping::Advanced, None);
            let align = match style.align {
                1 => Align::Center,
                2 => Align::Right,
                _ => Align::Left,
            };
            for line in buffer.lines.iter_mut() {
                line.set_align(Some(align));
            }
            let (pw, ph) = (w as i32, h as i32);
            let pixels = p.pixels_mut();
            buffer.draw(&mut eng.fonts, &mut eng.cache, Color::rgba(color.r, color.g, color.b, color.a), |x, y, gw, gh, c| {
                for yy in y..y + gh as i32 {
                    for xx in x..x + gw as i32 {
                        if xx < 0 || yy < 0 || xx >= pw || yy >= ph {
                            continue;
                        }
                        let i = (yy * pw + xx) as usize;
                        let a = if smooth { c.a() } else if c.a() >= 128 { 255 } else { 0 };
                        blend(&mut pixels[i], Rgba { r: c.r(), g: c.g(), b: c.b(), a });
                    }
                }
            });
            self.rendered = Some((key, p));
        }
        &self.rendered.as_ref().unwrap().1
    }
}

/// What a text box rendering depends on.
#[derive(Clone, PartialEq)]
pub struct RenderKey {
    text: String,
    style: TextStyle,
    color: Rgba,
    background: Option<Rgba>,
    size: (f32, f32),
    dpi: f32,
    smooth: bool,
}

/// A text box as it was when drawn onto the canvas, kept with the "Draw text" undo step.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRecord {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub text: String,
    pub style: TextStyle,
    pub color: Rgba,
    pub background: Option<Rgba>,
}

fn blend(dst: &mut PremultipliedColorU8, src: Rgba) {
    if src.a == 0 {
        return;
    }
    let s = src.premul();
    let ia = 255 - s.alpha() as u16;
    let m = |a: u8, b: u8| (a as u16 + (b as u16 * ia + 127) / 255).min(255) as u8;
    let a = m(s.alpha(), dst.alpha());
    let r = m(s.red(), dst.red()).min(a);
    let g = m(s.green(), dst.green()).min(a);
    let b = m(s.blue(), dst.blue()).min(a);
    *dst = PremultipliedColorU8::from_rgba(r, g, b, a).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_ops() {
        let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
        t.insert("héllo");
        t.left(false);
        t.backspace();
        assert_eq!(t.text, "hélo");
        t.home(false);
        t.right(true);
        t.right(true);
        assert_eq!(t.selected_text().as_deref(), Some("hé"));
        t.insert("X");
        assert_eq!(t.text, "Xlo");
        t.insert("\nnext");
        t.select_all();
        t.delete();
        assert_eq!(t.text, "");
    }

    #[test]
    fn undo_inside_the_box_takes_back_words() {
        let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
        for c in "hello world".chars() {
            t.insert(&c.to_string());
        }
        t.backspace();
        assert_eq!(t.text, "hello worl");
        assert!(t.undo_edit());
        assert_eq!(t.text, "hello world");
        assert!(t.undo_edit()); // "world"
        assert_eq!(t.text, "hello ");
        assert!(t.undo_edit()); // the space
        assert!(t.undo_edit()); // "hello"
        assert_eq!(t.text, "");
        assert!(!t.undo_edit());
    }

    #[test]
    fn redo_inside_the_box() {
        let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
        t.insert("one");
        t.insert(" two");
        assert!(!t.redo_edit());
        assert!(t.undo_edit() && t.undo_edit());
        assert!(t.redo_edit());
        assert_eq!((t.text.as_str(), t.caret), ("one", 3));
        assert!(t.redo_edit());
        assert_eq!(t.text, "one two");
        assert!(t.undo_edit());
        assert_eq!(t.text, "one");
        // A new edit drops what could have been redone.
        t.insert("!");
        assert!(!t.redo_edit());
        assert_eq!(t.text, "one!");
    }

    #[test]
    fn line_and_text_ends() {
        let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
        t.insert("first\nsecond");
        t.delete_line_back();
        assert_eq!(t.text, "first\n");
        t.delete_line_back();
        assert_eq!(t.text, "first\n");
        t.text_start(false);
        assert_eq!(t.caret, 0);
        t.text_end(true);
        assert_eq!(t.selected_text().as_deref(), Some("first\n"));
    }

    #[test]
    fn word_navigation_and_deletion() {
        let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
        t.insert("one two  three");
        t.word_left(false);
        assert_eq!(t.caret, 9);
        t.word_left(false);
        assert_eq!(t.caret, 4);
        t.word_right(false);
        assert_eq!(t.caret, 7);
        t.delete_word_back();
        assert_eq!(t.text, "one   three");
        t.home(false);
        t.delete_word_forward();
        assert_eq!(t.text, "   three");
    }

    #[test]
    fn records_round_trip() {
        let mut t = TextBox::new(3.0, 4.0, 50.0, 20.0);
        t.insert("Hi");
        let r = t.record(&TextStyle::default(), Rgba::BLACK, None);
        let u = TextBox::from_record(&r);
        assert_eq!((u.x, u.y, u.w, u.text.as_str(), u.caret), (3.0, 4.0, 50.0, "Hi", 2));
    }

    #[test]
    fn renders_ink() {
        let mut eng = TextEngine::new();
        if eng.families.is_empty() {
            return; // no system fonts available in this environment
        }
        let mut t = TextBox::new(0.0, 0.0, 200.0, 20.0);
        t.insert("Paint");
        let style = TextStyle { size_pt: 24.0, ..Default::default() };
        let p = t.render(&mut eng, &style, Rgba::BLACK, None, 96.0, true);
        assert!(p.pixels().iter().any(|c| c.alpha() > 200));
        assert!(p.pixels().iter().any(|c| c.alpha() > 0 && c.alpha() < 255));
        let p = t.render(&mut eng, &style, Rgba::BLACK, None, 96.0, false);
        assert!(p.pixels().iter().any(|c| c.alpha() == 255));
        assert!(p.pixels().iter().all(|c| c.alpha() == 0 || c.alpha() == 255));
    }

    /// A box too short for its text grows while rendering; the next frame reuses the pixmap.
    #[test]
    fn a_box_that_grows_renders_once() {
        let mut eng = TextEngine::new();
        if eng.families.is_empty() {
            return;
        }
        let mut t = TextBox::new(0.0, 0.0, 200.0, 4.0);
        t.insert("Tall\ntext");
        let style = TextStyle { size_pt: 24.0, ..Default::default() };
        let first = t.render(&mut eng, &style, Rgba::BLACK, None, 96.0, false).height();
        assert!(t.h > 4.0, "the box grew to fit");
        assert_eq!(first, t.h.ceil() as u32);
        let key = t.key(&style, Rgba::BLACK, None, 96.0, false);
        assert!(t.rendered.as_ref().is_some_and(|(k, _)| *k == key), "cached under the size it has now");
    }
}
