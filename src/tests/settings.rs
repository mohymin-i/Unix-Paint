//! Preferences: defaults, sanitising hand-edited files, per-brush sizes and opacities.

use crate::brush::BrushKind;
use crate::color::Rgba;
use crate::settings::Settings;

#[test]
fn defaults_are_sane() {
    let s = Settings::default();
    assert_eq!((s.primary, s.secondary), (Rgba::BLACK, Rgba::WHITE));
    assert_eq!((s.new_width, s.new_height), (crate::doc::DEFAULT_WIDTH, crate::doc::DEFAULT_HEIGHT));
    for k in BrushKind::BRUSHES.into_iter().chain([BrushKind::Pencil, BrushKind::Eraser]) {
        assert_eq!(s.size(k), k.default_size());
        assert_eq!(s.opacity(k), 1.0);
    }
}

#[test]
fn partial_and_unknown_json_falls_back_to_defaults() {
    let s: Settings = serde_json::from_str(r#"{"show_grid": true, "some_future_option": 3}"#).unwrap();
    assert!(s.show_grid);
    assert_eq!(s.primary, Rgba::BLACK);
    assert_eq!(s.text.size_pt, 11.0);
    let s: Settings = serde_json::from_str(r#"{"text": {"bold": true}}"#).unwrap();
    assert!(s.text.bold);
    assert_eq!(s.text.size_pt, 11.0, "nested defaults");
}

#[test]
fn serde_roundtrip() {
    let mut s = Settings { primary: Rgba::rgb(1, 2, 3), ..Default::default() };
    s.set_size(BrushKind::Oil, 77.0);
    s.set_opacity(BrushKind::Marker, 0.3);
    s.add_recent("/tmp/a.png".into());
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(back.primary, s.primary);
    assert_eq!(back.size(BrushKind::Oil), 77.0);
    assert_eq!(back.opacity(BrushKind::Marker), 0.3);
    assert_eq!(back.recent, s.recent);
}

#[test]
fn sanitize_repairs_hand_edited_values() {
    let mut s: Settings = serde_json::from_str(
        r#"{"new_width": 0, "new_height": 999999, "shape_size": 1000.0,
            "text": {"size_pt": -4.0, "align": 9},
            "primary": {"r": 1, "g": 2, "b": 3, "a": 0},
            "secondary": {"r": 4, "g": 5, "b": 6, "a": 7}}"#,
    )
    .unwrap();
    s.custom_colors = vec![Rgba::BLACK; 30];
    s.recent = (0..30).map(|i| format!("/tmp/{i}.png").into()).collect();
    s.sanitize();
    assert_eq!((s.new_width, s.new_height), (1, crate::doc::MAX_DIM));
    assert_eq!(s.shape_size, 50.0);
    assert_eq!(s.text.size_pt, 1.0);
    assert_eq!(s.text.align, 2);
    assert_eq!((s.primary, s.secondary.a), (Rgba::rgb(1, 2, 3), 255), "colours must be opaque");
    assert_eq!((s.custom_colors.len(), s.recent.len()), (10, 10));
    // Non-finite numbers (only reachable in memory, JSON can't spell them).
    s.shape_size = f32::NAN;
    s.text.size_pt = f32::INFINITY;
    s.sanitize();
    assert_eq!((s.shape_size, s.text.size_pt), (3.0, 11.0));
}

#[test]
fn sizes_and_opacities_are_clamped_per_brush() {
    let mut s = Settings::default();
    s.set_size(BrushKind::Pencil, 500.0);
    assert_eq!(s.size(BrushKind::Pencil), 50.0);
    s.set_size(BrushKind::Airbrush, 0.0);
    assert_eq!(s.size(BrushKind::Airbrush), 4.0);
    s.set_size(BrushKind::Brush, 7.6);
    assert_eq!(s.size(BrushKind::Brush), 8.0, "sizes are whole pixels");
    // A hand-edited out-of-range size is clamped on read.
    s.sizes.insert("Oil".into(), 9999.0);
    assert_eq!(s.size(BrushKind::Oil), 248.0);
    s.set_opacity(BrushKind::Brush, 0.0);
    assert_eq!(s.opacity(BrushKind::Brush), 0.01, "never fully invisible");
    s.set_opacity(BrushKind::Brush, 7.0);
    assert_eq!(s.opacity(BrushKind::Brush), 1.0);
    // Sizes are per brush.
    s.set_size(BrushKind::Crayon, 100.0);
    assert_eq!(s.size(BrushKind::Marker), BrushKind::Marker.default_size());
}

#[test]
fn recent_files_and_custom_colours_are_mru_lists() {
    let mut s = Settings::default();
    for i in 0..12 {
        s.add_recent(format!("/tmp/{i}.png").into());
    }
    s.add_recent("/tmp/5.png".into());
    assert_eq!(s.recent.len(), 10);
    assert_eq!(s.recent[0], std::path::PathBuf::from("/tmp/5.png"));
    assert_eq!(s.recent.iter().filter(|p| p.ends_with("5.png")).count(), 1, "no duplicates");
    for i in 0..12u8 {
        s.add_custom_color(Rgba::rgb(i, 0, 0));
    }
    s.add_custom_color(Rgba::rgb(3, 0, 0));
    assert_eq!(s.custom_colors.len(), 10);
    assert_eq!(s.custom_colors[0], Rgba::rgb(3, 0, 0));
    assert_eq!(s.custom_colors.iter().filter(|c| **c == Rgba::rgb(3, 0, 0)).count(), 1);
}
