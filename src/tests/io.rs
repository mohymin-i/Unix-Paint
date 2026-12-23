//! File formats: colour fidelity per format, alpha handling, the .paint project format,
//! malformed input, and save safety.

use super::util::*;
use crate::color::{DEFAULT_PALETTE, Rgba};
use crate::doc::{Document, Layer};
use crate::io::{self, Format};
use crate::raster;
use std::path::Path;
use std::sync::Arc;

fn palette_doc() -> Document {
    Document::from_pixmap(palette_image(8))
}

fn check_palette(d: &Document, tol: u8, what: &str) {
    assert_eq!((d.width, d.height), (40, 32), "{what}");
    let flat = d.flatten();
    for (i, c) in DEFAULT_PALETTE.iter().enumerate() {
        // Sample the middle of each cell (JPEG blurs the edges).
        let (x, y) = ((i % 5) as i32 * 8 + 4, (i / 5) as i32 * 8 + 4);
        let got = px(&flat, x, y);
        assert_eq!(got.a, 255, "{what}: swatch {i}");
        assert!(rgb_diff(got, *c) <= tol, "{what}: swatch {i} {c:?} came back as {got:?} (±{tol})");
    }
}

#[test]
fn lossless_formats_keep_every_palette_colour_exactly() {
    let dir = tmpdir("lossless");
    for f in [Format::Png, Format::Bmp, Format::Tiff, Format::WebP, Format::Ico, Format::Project] {
        let p = dir.join(format!("pal.{}", f.extensions()[0]));
        io::save(&palette_doc(), &p, f).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        let d = io::load(&p).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        check_palette(&d, 0, &format!("{f:?}"));
        assert_eq!(d.path.as_deref(), Some(p.as_path()));
        assert_eq!(d.file_size, std::fs::metadata(&p).ok().map(|m| m.len()));
    }
}

#[test]
fn lossy_formats_stay_close() {
    let dir = tmpdir("lossy");
    for (f, tol) in [(Format::Jpeg, 12), (Format::Gif, 8)] {
        let p = dir.join(format!("pal.{}", f.extensions()[0]));
        io::save(&palette_doc(), &p, f).unwrap();
        check_palette(&io::load(&p).unwrap(), tol, &format!("{f:?}"));
    }
}

#[test]
fn alpha_survives_formats_that_support_it() {
    let dir = tmpdir("alpha");
    let mut d = Document::new(4, 1);
    d.background_visible = false;
    let shades = [0u8, 64, 128, 255];
    for (i, a) in shades.iter().enumerate() {
        d.layers[0].pixels_mut().pixels_mut()[i] = Rgba { r: 255, g: 0, b: 0, a: *a }.premul();
    }
    for f in [Format::Png, Format::Tiff, Format::WebP, Format::Project] {
        assert!(f.supports_alpha());
        let p = dir.join(format!("a.{}", f.extensions()[0]));
        io::save(&d, &p, f).unwrap();
        let e = io::load(&p).unwrap();
        assert!(!e.background_visible, "{f:?}: transparent image should load with the background hidden");
        for (i, a) in shades.iter().enumerate() {
            let c = px(&e.layers[0].pixels, i as i32, 0);
            assert_eq!(c.a, *a, "{f:?} pixel {i}");
            if *a > 0 {
                assert_rgb_close(c, Rgba::rgb(255, 0, 0), 2);
            }
        }
    }
}

#[test]
fn formats_without_alpha_flatten_onto_white() {
    let dir = tmpdir("noalpha");
    let mut d = Document::new(3, 1);
    d.background_visible = false;
    d.layers[0].pixels_mut().pixels_mut()[1] = Rgba { r: 0, g: 0, b: 0, a: 128 }.premul();
    d.layers[0].pixels_mut().pixels_mut()[2] = Rgba::rgb(0, 0, 255).premul();
    for f in [Format::Bmp, Format::Jpeg] {
        assert!(!f.supports_alpha());
        let p = dir.join(format!("w.{}", f.extensions()[0]));
        io::save(&d, &p, f).unwrap();
        let e = io::load(&p).unwrap().flatten();
        let tol = if f == Format::Jpeg { 40 } else { 1 };
        assert_rgb_close(px(&e, 0, 0), Rgba::WHITE, if f == Format::Jpeg { 40 } else { 0 });
        let mid = px(&e, 1, 0);
        assert!(mid.r.abs_diff(127) <= tol && mid.a == 255, "{f:?}: half-black on white = {mid:?}");
        if f == Format::Bmp {
            assert_eq!(px(&e, 2, 0), Rgba::rgb(0, 0, 255));
        }
    }
}

#[test]
fn monochrome_documents_save_pure_black_and_white() {
    let dir = tmpdir("mono");
    let mut d = palette_doc();
    d.monochrome = true;
    let p = dir.join("m.png");
    io::save(&d, &p, Format::Png).unwrap();
    let e = io::load(&p).unwrap().flatten();
    assert!(e.pixels().iter().all(|c| {
        let c = Rgba::from_premul(*c);
        c == Rgba::BLACK || c == Rgba::WHITE
    }));
    assert_eq!(px(&e, 4, 4), Rgba::BLACK);
    assert_eq!(px(&e, 8 + 4, 2 * 8 + 4), Rgba::WHITE, "light grey (swatch 11) becomes white");
    assert_eq!(px(&e, 4 * 8 + 4, 8 + 4), Rgba::BLACK, "purple (swatch 9) becomes black");
}

#[test]
fn ico_is_limited_to_256_pixels() {
    let dir = tmpdir("ico");
    let d = Document::from_pixmap(raster::filled(600, 300, Rgba::rgb(0, 162, 232)));
    let p = dir.join("big.ico");
    io::save(&d, &p, Format::Ico).unwrap();
    let e = io::load(&p).unwrap();
    assert_eq!((e.width, e.height), (256, 128), "aspect ratio kept");
    assert_rgb_close(px(&e.flatten(), 128, 64), Rgba::rgb(0, 162, 232), 1);
}

#[test]
fn flat_save_excludes_hidden_layers() {
    let dir = tmpdir("hidden");
    let mut d = Document::new(2, 1);
    let mut top = Layer::new("top", 2, 1);
    top.pixels_mut().fill(Rgba::BLACK.to_skia());
    top.visible = false;
    d.layers.push(top);
    let p = dir.join("h.png");
    io::save(&d, &p, Format::Png).unwrap();
    assert_eq!(px(&io::load(&p).unwrap().flatten(), 0, 0), Rgba::WHITE);
}

#[test]
fn project_roundtrip_keeps_everything() {
    let dir = tmpdir("project");
    let mut d = Document::new(9, 5);
    d.layers[0].name = "Ünïcødé layer 🎨".into();
    d.layers[0].pixels = Arc::new(raster::resize_nearest(&palette_image(1), 9, 5));
    let mut l2 = Layer::new("Second", 9, 5);
    l2.pixels_mut().pixels_mut()[4] = Rgba { r: 1, g: 2, b: 3, a: 255 }.premul();
    l2.visible = false;
    d.layers.push(l2);
    d.layers.push(Layer::new("Third", 9, 5));
    d.active = 1;
    d.background = Rgba::rgb(12, 34, 56);
    d.background_visible = false;
    d.dpi = 300.0;
    let p = dir.join("project.paint");
    io::save(&d, &p, Format::Project).unwrap();
    let e = io::load(&p).unwrap();
    assert_eq!((e.width, e.height, e.active, e.dpi), (9, 5, 1, 300.0));
    assert_eq!((e.background, e.background_visible), (d.background, false));
    assert_eq!(e.layers.len(), 3);
    for (a, b) in d.layers.iter().zip(&e.layers) {
        assert_eq!((&a.name, a.visible), (&b.name, b.visible));
        assert_eq!(a.pixels.data(), b.pixels.data(), "layer {} pixels", a.name);
    }
    // load_pixmap flattens a project.
    assert_eq!(io::load_pixmap(&p).unwrap().data(), e.flatten().data());
}

fn project_bytes(header: &str, layers: &[Vec<u8>]) -> Vec<u8> {
    let mut v = b"UNXPAINT".to_vec();
    v.extend_from_slice(&1u32.to_le_bytes());
    v.extend_from_slice(&(header.len() as u32).to_le_bytes());
    v.extend_from_slice(header.as_bytes());
    for l in layers {
        v.extend_from_slice(&(l.len() as u64).to_le_bytes());
        v.extend_from_slice(l);
    }
    v
}

fn header(w: u32, h: u32, active: usize, layers: usize) -> String {
    let ls: Vec<String> = (0..layers).map(|i| format!(r#"{{"name":"L{i}","visible":true}}"#)).collect();
    format!(
        r#"{{"width":{w},"height":{h},"dpi":96.0,"background":{{"r":255,"g":255,"b":255,"a":255}},"background_visible":true,"active":{active},"layers":[{}]}}"#,
        ls.join(",")
    )
}

#[test]
fn project_loader_repairs_recoverable_problems() {
    let dir = tmpdir("repair");
    let p = dir.join("r.paint");
    // Layer PNG smaller than the canvas, and an out-of-range active layer.
    let png = raster::filled(2, 2, Rgba::BLACK).encode_png().unwrap();
    std::fs::write(&p, project_bytes(&header(4, 3, 9, 1), &[png])).unwrap();
    let d = io::load(&p).unwrap();
    assert_eq!((d.width, d.height, d.active), (4, 3, 0));
    assert_eq!(px(&d.layers[0].pixels, 1, 1), Rgba::BLACK);
    assert_eq!(px(&d.layers[0].pixels, 3, 2).a, 0, "padded with transparency");
}

#[test]
fn malformed_projects_are_errors_not_panics() {
    let dir = tmpdir("malformed");
    let p = dir.join("bad.paint");
    let png = raster::filled(4, 3, Rgba::BLACK).encode_png().unwrap();
    let good = project_bytes(&header(4, 3, 0, 1), std::slice::from_ref(&png));
    let mut newer = good.clone();
    newer[8..12].copy_from_slice(&99u32.to_le_bytes());
    let mut huge_json_len = good.clone();
    huge_json_len[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("short", b"UNXPAINT".to_vec()),
        ("wrong magic", { let mut v = good.clone(); v[0] = b'X'; v }),
        ("newer version", newer),
        ("json length past the end", huge_json_len),
        ("bad json", project_bytes("{not json", std::slice::from_ref(&png))),
        ("no layers", project_bytes(&header(4, 3, 0, 0), &[])),
        ("missing layer data", project_bytes(&header(4, 3, 0, 2), std::slice::from_ref(&png))),
        ("truncated layer", { let mut v = good.clone(); v.truncate(v.len() - 10); v }),
        ("garbage layer", project_bytes(&header(4, 3, 0, 1), &[vec![1, 2, 3, 4]])),
        ("zero size", project_bytes(&header(0, 3, 0, 1), std::slice::from_ref(&png))),
        ("too big", project_bytes(&header(100_000, 3, 0, 1), std::slice::from_ref(&png))),
    ];
    for (what, bytes) in cases {
        std::fs::write(&p, bytes).unwrap();
        let r = std::panic::catch_unwind(|| io::load(Path::new(&p)));
        match r {
            Ok(Ok(_)) => panic!("{what}: loaded"),
            Ok(Err(_)) => {}
            Err(_) => panic!("{what}: panicked"),
        }
    }
    std::fs::write(&p, &good).unwrap();
    assert!(io::load(&p).is_ok(), "control case");
}

#[test]
fn bad_picture_files_are_errors() {
    let dir = tmpdir("badpic");
    assert!(io::load(&dir.join("does-not-exist.png")).is_err());
    let p = dir.join("text.png");
    std::fs::write(&p, "this is not a picture").unwrap();
    assert!(io::load(&p).is_err());
    let p = dir.join("empty.jpg");
    std::fs::write(&p, []).unwrap();
    assert!(io::load(&p).is_err());
    // A PNG truncated half way.
    let png = raster::filled(64, 64, Rgba::BLACK).encode_png().unwrap();
    let p = dir.join("half.png");
    std::fs::write(&p, &png[..png.len() / 2]).unwrap();
    assert!(io::load(&p).is_err());
}

#[test]
fn content_is_detected_regardless_of_extension() {
    // Paint opens a PNG that was renamed .jpg.
    let dir = tmpdir("sniff");
    let p = dir.join("really-a-png.jpg");
    std::fs::write(&p, palette_image(8).encode_png().unwrap()).unwrap();
    check_palette(&io::load(&p).unwrap(), 0, "renamed png");
}

#[test]
fn format_lookup_by_extension() {
    for (name, want) in [
        ("a.png", Some(Format::Png)),
        ("a.PNG", Some(Format::Png)),
        ("a.JpEg", Some(Format::Jpeg)),
        ("a.jfif", Some(Format::Jpeg)),
        ("a.dib", Some(Format::Bmp)),
        ("a.tif", Some(Format::Tiff)),
        ("a.webp", Some(Format::WebP)),
        ("a.ico", Some(Format::Ico)),
        ("my.picture.paint", Some(Format::Project)),
        ("a.psd", None),
        ("noext", None),
        (".png", None), // a hidden file called ".png" has no extension
    ] {
        assert_eq!(Format::from_path(Path::new(name)), want, "{name}");
    }
    // No extension is claimed by two formats.
    let mut seen = std::collections::HashSet::new();
    for f in Format::SAVE_CHOICES {
        for e in f.extensions() {
            assert!(seen.insert(*e), "{e} listed twice");
        }
        assert!(!f.label().is_empty());
        assert_eq!(f.supports_layers(), f == Format::Project);
    }
}

#[test]
fn saving_keeps_existing_permissions_and_unicode_names() {
    let dir = tmpdir("perms");
    let p = dir.join("Ünï cødé 图片.png");
    io::save(&palette_doc(), &p, Format::Png).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        io::save(&palette_doc(), &p, Format::Png).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    }
    check_palette(&io::load(&p).unwrap(), 0, "unicode name");
    // No temp files left behind.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn a_failed_save_keeps_the_original_file() {
    let dir = tmpdir("keep");
    let p = dir.join("keep.png");
    io::save(&palette_doc(), &p, Format::Png).unwrap();
    let before = std::fs::read(&p).unwrap();
    // A 0-sized GIF can't fail, so force a failure by making the directory read-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let r = io::save(&Document::new(3, 3), &p, Format::Png);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        if r.is_err() {
            assert_eq!(std::fs::read(&p).unwrap(), before, "original was damaged");
        } // (running as root, the write succeeds; nothing to check)
    }
}
