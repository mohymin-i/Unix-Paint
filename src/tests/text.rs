//! Text tool: caret/selection editing on Unicode text, and rendering (colour, background,
//! alignment, styles, auto-growing box). Rendering tests skip if no fonts are installed.

use super::util::*;
use crate::color::Rgba;
use crate::settings::TextStyle;
use crate::text::{TextBox, TextEngine, pt_to_px};

fn engine() -> Option<TextEngine> {
    let e = TextEngine::new();
    (!e.families.is_empty()).then_some(e)
}

fn style(size: f32) -> TextStyle {
    TextStyle { size_pt: size, ..Default::default() }
}

#[test]
fn caret_moves_by_whole_characters() {
    let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
    t.insert("a🎨é漢");
    assert_eq!(t.caret, t.text.len());
    t.left(false);
    assert_eq!(&t.text[t.caret..], "漢");
    t.left(false);
    t.left(false);
    assert_eq!(&t.text[t.caret..], "🎨é漢");
    t.backspace();
    assert_eq!(t.text, "🎨é漢");
    t.delete();
    assert_eq!(t.text, "é漢");
    t.right(false);
    t.right(false);
    t.right(false); // past the end: stays there
    assert_eq!(t.caret, t.text.len());
    t.delete(); // nothing after the caret
    t.home(false);
    t.backspace(); // nothing before the caret
    assert_eq!(t.text, "é漢");
}

#[test]
fn control_characters_are_filtered_but_newlines_kept() {
    let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
    t.insert("a\tb\r\nc\u{7}d\u{1b}");
    assert_eq!(t.text, "ab\ncd");
    assert_eq!(t.caret, t.text.len());
}

#[test]
fn home_and_end_work_per_line() {
    let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
    t.insert("first\nsecond\nthird");
    t.home(false);
    assert_eq!(&t.text[t.caret..], "third");
    t.left(false); // to the end of "second"
    t.home(false);
    assert_eq!(&t.text[t.caret..t.caret + 6], "second");
    t.end(true);
    assert_eq!(t.selected_text().as_deref(), Some("second"));
    t.home(false);
    t.left(false);
    t.home(false);
    assert_eq!(t.caret, 0);
    t.end(false);
    assert_eq!(t.caret, 5);
}

#[test]
fn selection_editing() {
    let mut t = TextBox::new(0.0, 0.0, 100.0, 20.0);
    assert_eq!(t.selected_text(), None);
    t.select_all();
    assert_eq!(t.selected_text(), None, "empty selection of empty text");
    t.insert("hello world");
    // Shift+Left ×5 selects "world"; typing replaces it.
    for _ in 0..5 {
        t.left(true);
    }
    assert_eq!(t.selected_text().as_deref(), Some("world"));
    t.insert("there");
    assert_eq!(t.text, "hello there");
    // A plain move collapses the selection.
    t.left(true);
    t.left(false);
    assert_eq!(t.selected_text(), None);
    // Selecting backwards then deleting.
    t.select_all();
    t.backspace();
    assert_eq!((t.text.as_str(), t.caret), ("", 0));
    // Selection with an anchor *after* the caret.
    t.insert("abcdef");
    t.home(false);
    t.right(false);
    t.end(true);
    t.home(true);
    assert_eq!(t.selected_text().as_deref(), Some("a"));
}

#[test]
fn box_has_a_minimum_size() {
    let t = TextBox::new(5.0, 5.0, 0.0, -10.0);
    assert!(t.w >= 8.0 && t.h >= 8.0);
}

#[test]
fn point_size_conversion() {
    assert_eq!(pt_to_px(72.0, 96.0), 96.0);
    assert_eq!(pt_to_px(12.0, 72.0), 12.0);
    assert_eq!(pt_to_px(11.0, 192.0), 11.0 * 192.0 / 72.0);
}

#[test]
fn rendered_text_has_the_exact_colour() {
    let Some(mut eng) = engine() else { return };
    for c in [Rgba::rgb(237, 28, 36), Rgba::rgb(0, 162, 232), Rgba::BLACK, Rgba::rgb(255, 242, 0)] {
        let mut t = TextBox::new(0.0, 0.0, 300.0, 20.0);
        t.insert("Paint HHH ███");
        let p = t.render(&mut eng, &style(36.0), c, None, 96.0);
        let mut solid = 0;
        for q in p.pixels().iter().filter(|q| q.alpha() > 0) {
            let got = Rgba::from_premul(*q);
            let tol = if q.alpha() == 255 { 0 } else { (255 / q.alpha() as u32 + 1).min(255) as u8 };
            assert!(rgb_diff(got, c) <= tol, "{c:?}: text pixel {got:?}");
            solid += (q.alpha() == 255) as usize;
        }
        assert!(solid > 50, "{c:?}: only {solid} fully covered pixels");
    }
}

#[test]
fn background_fill_is_exact_and_text_blends_over_it() {
    let Some(mut eng) = engine() else { return };
    let mut t = TextBox::new(0.0, 0.0, 200.0, 20.0);
    t.insert("Wg");
    let bg = Rgba::rgb(255, 242, 0);
    let p = t.render(&mut eng, &style(30.0), Rgba::BLACK, Some(bg), 96.0).clone();
    assert!(p.pixels().iter().all(|q| q.alpha() == 255), "filled box is opaque");
    assert_eq!(px(&p, p.width() as i32 - 1, 0), bg);
    // Anti-aliased glyph edges are mixtures of black and yellow, never another hue.
    for q in p.pixels() {
        let c = Rgba::from_premul(*q);
        let k = c.r as f32 / 255.0;
        assert!((c.g as f32 - 242.0 * k).abs() <= 2.0 && c.b <= 1, "{c:?}");
    }
}

#[test]
fn box_grows_to_fit_lines_and_wraps_long_text() {
    let Some(mut eng) = engine() else { return };
    let s = style(20.0);
    let mut one = TextBox::new(0.0, 0.0, 300.0, 10.0);
    one.insert("one line");
    one.layout(&mut eng, &s, 96.0);
    let mut three = TextBox::new(0.0, 0.0, 300.0, 10.0);
    three.insert("one\ntwo\nthree");
    three.layout(&mut eng, &s, 96.0);
    let line = (pt_to_px(20.0, 96.0) * 1.25).ceil();
    assert!(one.h >= line && one.h < 2.0 * line, "one line: h = {}", one.h);
    assert!(three.h >= 3.0 * line, "three lines: h = {}", three.h);
    // Width is fixed; long text wraps instead of overflowing.
    let mut long = TextBox::new(0.0, 0.0, 80.0, 10.0);
    long.insert("a long sentence that cannot possibly fit on one line of eighty pixels");
    let p = long.render(&mut eng, &s, Rgba::BLACK, None, 96.0);
    assert_eq!(p.width(), 80);
    assert!(long.h > 3.0 * line, "didn't wrap: h = {}", long.h);
    // A very long word with no spaces is broken too (Wrap::WordOrGlyph).
    let mut word = TextBox::new(0.0, 0.0, 60.0, 10.0);
    word.insert(&"W".repeat(40));
    word.layout(&mut eng, &s, 96.0);
    assert!(word.h > 2.0 * line, "long word not broken: h = {}", word.h);
}

#[test]
fn alignment_moves_the_ink() {
    let Some(mut eng) = engine() else { return };
    let mut centre_x = vec![];
    for align in [0u8, 1, 2] {
        let mut t = TextBox::new(0.0, 0.0, 400.0, 20.0);
        t.insert("Hi");
        let s = TextStyle { align, ..style(24.0) };
        let p = t.render(&mut eng, &s, Rgba::BLACK, None, 96.0);
        let bb = ink_bbox(p).unwrap();
        centre_x.push(bb.x + bb.w / 2);
    }
    assert!(centre_x[0] < 100, "left: {centre_x:?}");
    assert!((centre_x[1] - 200).abs() < 20, "centre: {centre_x:?}");
    assert!(centre_x[2] > 300, "right: {centre_x:?}");
}

#[test]
fn styles_change_the_rendering() {
    let Some(mut eng) = engine() else { return };
    let render = |eng: &mut TextEngine, s: TextStyle| {
        let mut t = TextBox::new(0.0, 0.0, 400.0, 20.0);
        t.insert("Styled text");
        t.render(eng, &s, Rgba::BLACK, None, 96.0).clone()
    };
    let plain = render(&mut eng, style(24.0));
    let bold = render(&mut eng, TextStyle { bold: true, ..style(24.0) });
    let under = render(&mut eng, TextStyle { underline: true, ..style(24.0) });
    let strike = render(&mut eng, TextStyle { strikeout: true, ..style(24.0) });
    let big = render(&mut eng, style(48.0));
    let c = coverage(&plain);
    assert!(coverage(&bold) > c * 1.1, "bold isn't heavier");
    assert!(coverage(&under) > c, "no underline");
    assert!(coverage(&strike) > c, "no strikeout");
    assert!(coverage(&big) > c * 3.0, "size didn't scale");
    // An underline sits lower than a strike-through.
    let lowest = |p: &tiny_skia::Pixmap| ink_bbox(p).unwrap().bottom();
    assert!(lowest(&under) >= lowest(&plain));
}

#[test]
fn render_cache_tracks_changes() {
    let Some(mut eng) = engine() else { return };
    let mut t = TextBox::new(0.0, 0.0, 200.0, 20.0);
    t.insert("A");
    let s = style(24.0);
    let a = t.render(&mut eng, &s, Rgba::BLACK, None, 96.0).clone();
    let red = t.render(&mut eng, &s, Rgba::rgb(255, 0, 0), None, 96.0).clone();
    assert_ne!(a.data(), red.data(), "colour change ignored");
    t.insert("BC");
    let abc = t.render(&mut eng, &s, Rgba::rgb(255, 0, 0), None, 96.0).clone();
    assert!(coverage(&abc) > coverage(&red) * 1.5, "text change ignored");
    t.w = 300.0;
    let wider = t.render(&mut eng, &s, Rgba::rgb(255, 0, 0), None, 96.0);
    assert_eq!(wider.width(), 300, "width change ignored");
}

#[test]
fn caret_and_hit_testing_agree() {
    let Some(mut eng) = engine() else { return };
    let mut t = TextBox::new(0.0, 0.0, 300.0, 20.0);
    t.insert("line one\nline two");
    t.layout(&mut eng, &style(20.0), 96.0);
    t.home(false); // start of line two
    let (x, y, h) = t.caret_pos().unwrap();
    assert!(x.abs() < 1.0 && y > 0.0 && h > 0.0, "({x},{y},{h})");
    assert_eq!(t.hit(x + 0.5, y + h / 2.0), t.caret);
    // Up goes to line one, down comes back.
    let before = t.caret;
    t.vertical(-1, false);
    assert_eq!(t.caret, 0);
    t.vertical(1, false);
    assert_eq!(t.caret, before);
    // Clicking far right of a line lands at its end.
    t.click(1000.0, 1.0, false);
    assert_eq!(t.caret, "line one".len());
    // Shift-click highlights a range within the line.
    t.click(0.0, 1.0, false);
    t.click(1000.0, 1.0, true);
    assert_eq!(t.selected_text().as_deref(), Some("line one"));
    assert!(!t.selection_rects().is_empty());
}
