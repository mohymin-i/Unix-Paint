//! Colour model: HSV/hex conversions, premultiplication, egui/tiny-skia interop, palette.

use super::util::*;
use crate::color::{DEFAULT_PALETTE, Rgba};

#[test]
fn hsv_of_primaries_and_secondaries() {
    let cases = [
        (Rgba::rgb(255, 0, 0), 0.0),
        (Rgba::rgb(255, 255, 0), 60.0),
        (Rgba::rgb(0, 255, 0), 120.0),
        (Rgba::rgb(0, 255, 255), 180.0),
        (Rgba::rgb(0, 0, 255), 240.0),
        (Rgba::rgb(255, 0, 255), 300.0),
    ];
    for (c, hue) in cases {
        let (h, s, v) = c.to_hsv();
        assert!((h - hue).abs() < 1e-3, "{c:?}: hue {h}");
        assert_eq!((s, v), (1.0, 1.0), "{c:?}");
        assert_eq!(Rgba::from_hsv(hue, 1.0, 1.0), c);
    }
}

#[test]
fn hsv_of_greys_has_no_saturation() {
    for g in [0u8, 1, 127, 128, 254, 255] {
        let (h, s, v) = Rgba::rgb(g, g, g).to_hsv();
        assert_eq!((h, s), (0.0, 0.0));
        assert!((v - g as f32 / 255.0).abs() < 1e-6);
    }
}

#[test]
fn hsv_roundtrip_over_the_whole_cube() {
    // Every 15th level per channel: 18³ ≈ 5800 colours, including both ends.
    let levels: Vec<u8> = (0..=255u16).step_by(15).map(|v| v as u8).chain([255]).collect();
    for &r in &levels {
        for &g in &levels {
            for &b in &levels {
                let c = Rgba::rgb(r, g, b);
                let (h, s, v) = c.to_hsv();
                assert!((0.0..360.0).contains(&h) && (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&v), "{c:?}");
                assert_rgb_close(Rgba::from_hsv(h, s, v), c, 1);
            }
        }
    }
}

#[test]
fn from_hsv_wraps_hue_and_clamps_out_of_range_input() {
    assert_eq!(Rgba::from_hsv(360.0, 1.0, 1.0), Rgba::rgb(255, 0, 0));
    assert_eq!(Rgba::from_hsv(720.0 + 120.0, 1.0, 1.0), Rgba::rgb(0, 255, 0));
    assert_eq!(Rgba::from_hsv(-120.0, 1.0, 1.0), Rgba::rgb(0, 0, 255));
    // Just under a full turn is still red-ish, not a wrapped sextant.
    let c = Rgba::from_hsv(359.999, 1.0, 1.0);
    assert!(c.r == 255 && c.g == 0 && c.b <= 1, "{c:?}");
    // Values outside [0, 1] saturate instead of wrapping around u8.
    assert_eq!(Rgba::from_hsv(0.0, 0.0, 2.0), Rgba::WHITE);
    assert_eq!(Rgba::from_hsv(0.0, 0.0, -1.0), Rgba::BLACK);
    assert_eq!(Rgba::from_hsv(200.0, 1.0, 0.0), Rgba::BLACK);
    assert_eq!(Rgba::from_hsv(123.0, 0.0, 1.0), Rgba::WHITE);
    // Output is always opaque.
    assert_eq!(Rgba::from_hsv(42.0, 0.5, 0.5).a, 255);
}

#[test]
fn hex_formatting_is_uppercase_and_zero_padded() {
    assert_eq!(Rgba::rgb(0x0a, 0x0b, 0x0c).hex(), "#0A0B0C");
    assert_eq!(Rgba::BLACK.hex(), "#000000");
    assert_eq!(Rgba::WHITE.hex(), "#FFFFFF");
    // Alpha isn't part of the hex form.
    assert_eq!(Rgba { r: 1, g: 2, b: 3, a: 4 }.hex(), "#010203");
}

#[test]
fn hex_parsing_accepts_common_spellings() {
    let want = Some(Rgba::rgb(0x12, 0xab, 0xef));
    for s in ["#12abef", "#12ABEF", "12abef", "  #12AbEf\n", "\t12abef "] {
        assert_eq!(Rgba::parse_hex(s), want, "{s:?}");
    }
}

#[test]
fn hex_parsing_rejects_malformed_input() {
    for s in ["", "#", "#12345", "#1234567", "#GGGGGG", "#12 345", "##12abef", "+12345", "-12345", "ééé", "#0x1234", "#１２３４５６"] {
        assert_eq!(Rgba::parse_hex(s), None, "{s:?}");
    }
}

#[test]
fn hex_roundtrip_for_every_palette_colour() {
    for c in DEFAULT_PALETTE {
        assert_eq!(Rgba::parse_hex(&c.hex()), Some(c));
    }
}

#[test]
fn premultiply_is_exact_for_opaque_and_transparent() {
    for v in 0..=255u8 {
        let c = Rgba::rgb(v, 255 - v, v / 2);
        let p = c.premul();
        assert_eq!((p.red(), p.green(), p.blue(), p.alpha()), (c.r, c.g, c.b, 255));
        assert_eq!(Rgba::from_premul(p), c);
    }
    let p = Rgba { r: 255, g: 128, b: 7, a: 0 }.premul();
    assert_eq!((p.red(), p.green(), p.blue(), p.alpha()), (0, 0, 0, 0));
}

#[test]
fn premultiply_roundtrip_error_is_bounded_by_alpha() {
    // Premultiplying to 8 bits loses log2(255/a) bits; the round trip must stay within that.
    for a in [16u8, 32, 64, 128, 192, 254] {
        let tol = (255.0 / a as f32).ceil() as u8;
        for v in (0..=255u16).step_by(5) {
            let c = Rgba { r: v as u8, g: 255 - v as u8, b: 128, a };
            let back = Rgba::from_premul(c.premul());
            assert_eq!(back.a, a);
            assert!(rgb_diff(back, c) <= tol, "a={a}: {c:?} -> {back:?}");
        }
    }
}

#[test]
fn premultiplied_channels_never_exceed_alpha() {
    for a in 0..=255u8 {
        let p = Rgba { r: 255, g: 255, b: 255, a }.premul();
        assert!(p.red() <= a && p.green() <= a && p.blue() <= a);
    }
}

#[test]
fn egui_and_skia_interop_preserve_colour() {
    for c in DEFAULT_PALETTE {
        assert_eq!(Rgba::from_egui(c.to_egui()), c, "egui");
        assert_eq!(c.to_skia().to_color_u8(), tiny_skia::ColorU8::from_rgba(c.r, c.g, c.b, c.a), "skia");
    }
    // Semi-transparent colours survive egui's premultiplied storage to within rounding.
    let c = Rgba { r: 200, g: 100, b: 50, a: 128 };
    let back = Rgba::from_egui(c.to_egui());
    assert_eq!(back.a, 128);
    assert_rgb_close(back, c, 2);
}

#[test]
fn default_palette_matches_paint() {
    assert_eq!(DEFAULT_PALETTE.len(), 20);
    assert_eq!(DEFAULT_PALETTE[0], Rgba::BLACK);
    assert_eq!(DEFAULT_PALETTE[10], Rgba::WHITE);
    // Windows Paint's well-known swatches.
    assert_eq!(DEFAULT_PALETTE[3], Rgba::rgb(237, 28, 36), "red");
    assert_eq!(DEFAULT_PALETTE[7], Rgba::rgb(0, 162, 232), "turquoise");
    for c in DEFAULT_PALETTE {
        assert_eq!(c.a, 255);
    }
    let unique: std::collections::HashSet<_> = DEFAULT_PALETTE.iter().collect();
    assert_eq!(unique.len(), 20, "duplicate swatch");
}
