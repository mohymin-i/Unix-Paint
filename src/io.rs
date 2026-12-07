//! Loading and saving images, the layered `.paint` project format, and the clipboard.

use crate::color::Rgba;
use crate::doc::{Document, Layer};
use crate::raster;
use anyhow::{Context, Result, anyhow, bail};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
    Gif,
    Tiff,
    WebP,
    Ico,
    Project,
}

impl Format {
    pub const SAVE_CHOICES: [Format; 8] =
        [Format::Png, Format::Jpeg, Format::Bmp, Format::Gif, Format::Tiff, Format::WebP, Format::Ico, Format::Project];

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG picture",
            Format::Jpeg => "JPEG picture",
            Format::Bmp => "BMP picture",
            Format::Gif => "GIF picture",
            Format::Tiff => "TIFF picture",
            Format::WebP => "WEBP picture",
            Format::Ico => "ICO icon",
            Format::Project => "Paint project",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Png => &["png"],
            Format::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Format::Bmp => &["bmp", "dib"],
            Format::Gif => &["gif"],
            Format::Tiff => &["tif", "tiff"],
            Format::WebP => &["webp"],
            Format::Ico => &["ico"],
            Format::Project => &["paint"],
        }
    }

    pub fn from_path(p: &Path) -> Option<Format> {
        let ext = p.extension()?.to_string_lossy().to_lowercase();
        Format::SAVE_CHOICES.into_iter().find(|f| f.extensions().contains(&ext.as_str()))
    }

    /// Formats that cannot store an alpha channel (Paint warns that transparency is lost).
    pub fn supports_alpha(self) -> bool {
        !matches!(self, Format::Jpeg | Format::Bmp)
    }

    pub fn supports_layers(self) -> bool {
        self == Format::Project
    }
}

pub const OPEN_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "jfif", "bmp", "dib", "rle", "gif", "tif", "tiff", "webp", "ico", "tga", "pnm", "pbm", "pgm",
    "ppm", "pam", "qoi", "svg", "svgz", "heic", "heif", "avif", "paint",
];

/// Settings that affect how a picture is written.
#[derive(Clone, Copy, Debug)]
pub struct SaveOptions {
    /// JPEG quality, 1-100.
    pub jpeg_quality: u8,
}

impl Default for SaveOptions {
    fn default() -> Self {
        SaveOptions { jpeg_quality: 92 }
    }
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Decode a picture file, honouring the EXIF orientation (photos from phones and cameras).
fn decode(path: &Path) -> Result<Pixmap> {
    let invalid = format!("{} is not a valid picture, or its format is not supported.", path.display());
    match extension(path).as_str() {
        "svg" | "svgz" => return decode_svg(path),
        // HEIC and AVIF decoders are C libraries; the system's own decoder is used instead.
        "heic" | "heif" | "avif" => {
            let data = crate::platform::decode_with_system(path).ok_or_else(|| {
                anyhow!(
                    "{} can't be opened: {}",
                    path.display(),
                    if cfg!(target_os = "macos") {
                        "macOS couldn't read it."
                    } else {
                        "install libheif (heif-convert), libavif (avifdec) or ImageMagick to open HEIC and AVIF pictures."
                    }
                )
            })?;
            return decode_bytes(&data).with_context(|| invalid.clone());
        }
        _ => {}
    }
    let reader = image::ImageReader::open(path).with_context(|| format!("Can't open {}", path.display()))?;
    decode_reader(reader, &invalid)
}

/// Rasterise an SVG drawing at its own size (Paint is a bitmap editor; the result is pixels).
fn decode_svg(path: &Path) -> Result<Pixmap> {
    use std::sync::{Arc, OnceLock};
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    let data = std::fs::read(path).with_context(|| format!("Can't open {}", path.display()))?;
    let fontdb = FONTS
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone();
    let opt = resvg::usvg::Options { resources_dir: path.parent().map(Path::to_path_buf), fontdb, ..Default::default() };
    let tree = resvg::usvg::Tree::from_data(&data, &opt).map_err(|e| anyhow!("{} is not a valid SVG drawing ({e}).", path.display()))?;
    let size = tree.size();
    let max = crate::doc::MAX_DIM as f32;
    let k = (max / size.width()).min(max / size.height()).min(1.0);
    let (w, h) = ((size.width() * k).ceil().max(1.0) as u32, (size.height() * k).ceil().max(1.0) as u32);
    let mut p = raster::new_pixmap(w, h);
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut p.as_mut());
    Ok(p)
}

/// Resolution stored in a PNG (pHYs), JPEG (JFIF density) or BMP header, in dots per inch.
pub fn sniff_dpi(head: &[u8]) -> Option<f32> {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let dpi = if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut i = 8;
        let mut found = None;
        while i + 8 <= head.len() {
            let len = be32(&head[i..]) as usize;
            let kind = &head[i + 4..i + 8];
            if kind == b"pHYs" && len == 9 && i + 17 <= head.len() {
                let d = &head[i + 8..];
                // Unit 1 = per metre; unit 0 only gives the aspect ratio.
                if d[8] == 1 {
                    found = Some(be32(d) as f32 * 0.0254);
                }
                break;
            }
            if kind == b"IDAT" {
                break;
            }
            i += 12 + len;
        }
        found
    } else if head.starts_with(&[0xFF, 0xD8]) {
        // APP0 "JFIF\0": version (2), units (1 = dpi, 2 = dots per cm), X density, Y density.
        let at = head.windows(5).take(64).position(|w| w == b"JFIF\0")?;
        let d = head.get(at + 5..at + 12)?;
        let x = u16::from_be_bytes([d[3], d[4]]) as f32;
        match d[2] {
            1 => Some(x),
            2 => Some(x * 2.54),
            _ => None,
        }
    } else if head.starts_with(b"BM") && head.len() >= 46 {
        let ppm = i32::from_le_bytes([head[38], head[39], head[40], head[41]]);
        (ppm > 0).then_some(ppm as f32 * 0.0254)
    } else {
        None
    };
    dpi.filter(|d| d.is_finite() && *d >= 1.0).map(|d| d.round().clamp(1.0, 9600.0))
}

/// Whether a GIF has more than one frame (only the first is opened and saved).
pub fn is_animated_gif(path: &Path) -> bool {
    use image::AnimationDecoder;
    let Ok(f) = std::fs::File::open(path) else { return false };
    let Ok(d) = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(f)) else { return false };
    d.into_frames().take(2).count() > 1
}

/// Decode encoded picture data of any supported format (clipboard contents).
fn decode_bytes(bytes: &[u8]) -> Result<Pixmap> {
    decode_reader(image::ImageReader::new(std::io::Cursor::new(bytes)), "The clipboard holds a picture in a format Paint can't read.")
}

fn decode_reader<R: std::io::BufRead + std::io::Seek>(reader: image::ImageReader<R>, invalid: &str) -> Result<Pixmap> {
    use image::ImageDecoder;
    let invalid = || invalid.to_string();
    let mut decoder = reader.with_guessed_format()?.into_decoder().with_context(invalid)?;
    let (w, h) = decoder.dimensions();
    if w > crate::doc::MAX_DIM || h > crate::doc::MAX_DIM {
        bail!("The picture is too large ({w} × {h}).");
    }
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).with_context(invalid)?;
    img.apply_orientation(orientation);
    Ok(raster::from_image(img.into_rgba8()))
}

pub fn load(path: &Path) -> Result<Document> {
    let mut doc = if Format::from_path(path) == Some(Format::Project) {
        load_project(path)?
    } else {
        let mut d = Document::from_pixmap(decode(path)?);
        let mut head = vec![0u8; 64 * 1024];
        if let Ok(n) = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) {
            head.truncate(n);
            d.dpi = sniff_dpi(&head).unwrap_or(96.0);
        }
        d
    };
    doc.path = Some(path.to_path_buf());
    doc.file_size = std::fs::metadata(path).ok().map(|m| m.len());
    Ok(doc)
}

pub fn load_pixmap(path: &Path) -> Result<Pixmap> {
    if Format::from_path(path) == Some(Format::Project) {
        return Ok(load_project(path)?.flatten());
    }
    decode(path)
}

/// Write a file through a temporary sibling so a failed save never truncates the original.
fn write_atomically(path: &Path, write: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> Result<()>) -> Result<()> {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.unix-paint-tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let result = (|| {
        let file = std::fs::File::create(&tmp).with_context(|| format!("Can't create {}", path.display()))?;
        let mut w = std::io::BufWriter::new(file);
        write(&mut w)?;
        w.flush()?;
        // Keep the permissions of a file we are replacing.
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, path).with_context(|| format!("Can't write {}", path.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Save the document with default options. Flat formats save the flattened image.
#[cfg_attr(not(test), allow(dead_code))]
pub fn save(doc: &Document, path: &Path, format: Format) -> Result<()> {
    save_with(doc, path, format, &SaveOptions::default())
}

/// Save the document. Flat formats save the flattened image; the resolution is stored where
/// the format allows (PNG, JPEG, BMP).
pub fn save_with(doc: &Document, path: &Path, format: Format, opts: &SaveOptions) -> Result<()> {
    if format == Format::Project {
        return save_project(doc, path);
    }
    let mut flat = doc.flatten();
    if doc.monochrome {
        raster::to_monochrome(&mut flat);
    }
    let rgba = raster::to_image(&flat);
    write_atomically(path, |mut w| {
        match format {
            Format::Jpeg | Format::Bmp => {
                // No alpha: composite onto white like Paint does.
                let rgb = image::DynamicImage::ImageRgba8(flatten_onto(&rgba, Rgba::WHITE)).to_rgb8();
                if format == Format::Jpeg {
                    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, opts.jpeg_quality.clamp(1, 100));
                    enc.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(doc.dpi.round().clamp(1.0, 65535.0) as u16));
                    rgb.write_with_encoder(enc)?;
                } else {
                    let mut bmp = Vec::new();
                    rgb.write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)?;
                    // BITMAPINFOHEADER: horizontal and vertical pixels per metre at offsets 38 and 42.
                    if bmp.len() >= 46 {
                        let ppm = ((doc.dpi / 0.0254).round() as i32).to_le_bytes();
                        bmp[38..42].copy_from_slice(&ppm);
                        bmp[42..46].copy_from_slice(&ppm);
                    }
                    w.write_all(&bmp)?;
                }
            }
            Format::Gif => {
                // Choosing the 256 colours from a sample: on a big photo, looking at every pixel
                // takes many times as long for the same result.
                let speed = (rgba.len() / 4 / 100_000).clamp(1, 10) as i32;
                let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut w, speed);
                enc.encode(rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)?;
            }
            Format::Tiff => rgba.write_to(&mut w, image::ImageFormat::Tiff)?,
            Format::WebP => rgba.write_to(&mut w, image::ImageFormat::WebP)?,
            Format::Ico => {
                let r = if rgba.width() > 256 || rgba.height() > 256 {
                    let s = 256.0 / rgba.width().max(rgba.height()) as f32;
                    image::imageops::resize(
                        &rgba,
                        ((rgba.width() as f32 * s) as u32).max(1),
                        ((rgba.height() as f32 * s) as u32).max(1),
                        image::imageops::FilterType::Lanczos3,
                    )
                } else {
                    rgba
                };
                r.write_to(&mut w, image::ImageFormat::Ico)?
            }
            Format::Png => {
                w.write_all(&encode_png(rgba.into_raw(), doc.width, doc.height, Some(doc.dpi), png::Compression::Balanced)?)?;
            }
            Format::Project => unreachable!(),
        }
        Ok(())
    })
}

/// Plain (not premultiplied) RGBA as a PNG: without the alpha channel if it is solid, which
/// makes a smaller file in less time.
fn encode_png(mut rgba: Vec<u8>, width: u32, height: u32, dpi: Option<f32>, compression: png::Compression) -> Result<Vec<u8>> {
    let solid = rgba.as_chunks::<4>().0.iter().all(|c| c[3] == 255);
    if solid {
        let n = rgba.len() / 4;
        for i in 1..n {
            rgba.copy_within(i * 4..i * 4 + 3, i * 3);
        }
        rgba.truncate(n * 3);
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(if solid { png::ColorType::Rgb } else { png::ColorType::Rgba });
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(compression);
    if let Some(dpi) = dpi {
        let ppu = (dpi / 0.0254).round() as u32;
        enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppu, yppu: ppu, unit: png::Unit::Meter }));
    }
    let mut writer = enc.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    Ok(out)
}

fn flatten_onto(img: &image::RgbaImage, bg: Rgba) -> image::RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let a = p[3] as u32;
        let mix = |c: u8, b: u8| ((c as u32 * a + b as u32 * (255 - a)) / 255) as u8;
        *p = image::Rgba([mix(p[0], bg.r), mix(p[1], bg.g), mix(p[2], bg.b), 255]);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// .paint project: "UNXPAINT" magic, u32 version, u32 json length, JSON header, then each layer
// as u64 length + PNG bytes (bottom to top).

const MAGIC: &[u8; 8] = b"UNXPAINT";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct ProjectHeader {
    width: u32,
    height: u32,
    dpi: f32,
    background: Rgba,
    background_visible: bool,
    active: usize,
    layers: Vec<LayerHeader>,
    // Added after version 1 shipped: optional, so older projects still open.
    #[serde(default)]
    monochrome: bool,
    /// Number used for the last "Layer N" name, so new layers don't repeat a name.
    #[serde(default)]
    layer_counter: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct LayerHeader {
    name: String,
    visible: bool,
}

pub fn save_project(doc: &Document, path: &Path) -> Result<()> {
    write_project(doc, path, png::Compression::Balanced)
}

/// Save a copy that won't be kept long: faster to write, though larger.
pub fn save_project_quickly(doc: &Document, path: &Path) -> Result<()> {
    write_project(doc, path, png::Compression::Fast)
}

fn write_project(doc: &Document, path: &Path, compression: png::Compression) -> Result<()> {
    let header = ProjectHeader {
        width: doc.width,
        height: doc.height,
        dpi: doc.dpi,
        background: doc.background,
        background_visible: doc.background_visible,
        active: doc.active,
        layers: doc.layers.iter().map(|l| LayerHeader { name: l.name.clone(), visible: l.visible }).collect(),
        monochrome: doc.monochrome,
        layer_counter: Some(doc.layer_counter),
    };
    let json = serde_json::to_vec(&header)?;
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    let pngs: Result<Vec<_>> = doc
        .layers
        .par_iter()
        .map(|l| encode_png(raster::demultiplied(&l.pixels), doc.width, doc.height, None, compression))
        .collect();
    for png in pngs? {
        out.extend_from_slice(&(png.len() as u64).to_le_bytes());
        out.extend_from_slice(&png);
    }
    write_atomically(path, |w| Ok(w.write_all(&out)?))
}

pub fn load_project(path: &Path) -> Result<Document> {
    let mut f = std::fs::File::open(path)?;
    let mut data = Vec::new();
    f.read_to_end(&mut data)?;
    let bad = || anyhow!("{} is not a valid Paint project.", path.display());
    if data.len() < 16 || &data[..8] != MAGIC {
        return Err(bad());
    }
    let ver = u32::from_le_bytes(data[8..12].try_into()?);
    if ver > VERSION {
        bail!("This project was made by a newer version of Paint.");
    }
    let jl = u32::from_le_bytes(data[12..16].try_into()?) as usize;
    let json_end = 16usize.checked_add(jl).ok_or_else(bad)?;
    let header: ProjectHeader = serde_json::from_slice(data.get(16..json_end).ok_or_else(bad)?).map_err(|_| bad())?;
    let max = crate::doc::MAX_DIM;
    if header.width == 0 || header.height == 0 || header.width > max || header.height > max {
        return Err(bad());
    }
    let mut off = json_end;
    let mut pngs = Vec::new();
    for lh in header.layers {
        let n = usize::try_from(u64::from_le_bytes(data.get(off..off + 8).ok_or_else(bad)?.try_into()?)).map_err(|_| bad())?;
        off += 8;
        let end = off.checked_add(n).ok_or_else(bad)?;
        pngs.push((lh, data.get(off..end).ok_or_else(bad)?));
        off = end;
    }
    let decode = |(lh, png): (LayerHeader, &[u8])| {
        let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
        let mut pixels = raster::from_image(img.into_rgba8());
        if pixels.width() != header.width || pixels.height() != header.height {
            let mut p = raster::new_pixmap(header.width, header.height);
            raster::put_rect(&mut p, &pixels, 0, 0);
            pixels = p;
        }
        Some(Layer { name: lh.name, visible: lh.visible, pixels: pixels.into() })
    };
    let layers: Vec<Layer> = pngs.into_par_iter().map(decode).collect::<Option<_>>().ok_or_else(bad)?;
    if layers.is_empty() {
        return Err(bad());
    }
    let mut doc = Document::new(header.width, header.height);
    doc.layers = layers;
    doc.active = header.active.min(doc.layers.len() - 1);
    doc.background = header.background;
    doc.background_visible = header.background_visible;
    doc.dpi = if header.dpi.is_finite() { header.dpi.clamp(1.0, 9600.0) } else { 96.0 };
    doc.monochrome = header.monochrome;
    // Older projects didn't store the counter: continue after the highest "Layer N" name.
    let highest = doc.layers.iter().filter_map(|l| l.name.strip_prefix("Layer ")?.parse::<u32>().ok()).max().unwrap_or(0);
    doc.layer_counter = header.layer_counter.unwrap_or(0).max(highest).max(doc.layers.len() as u32);
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------
// Clipboard

//
// One `arboard::Clipboard` lives for the whole session. On X11 the copied data is served by
// this process, so a clipboard that is dropped right after `set_image` loses its contents
// unless a clipboard manager happens to be running.

thread_local! {
    static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> = const { std::cell::RefCell::new(None) };
    /// The last copied picture, used when the system clipboard is unavailable.
    static LOCAL_COPY: std::cell::RefCell<Option<Pixmap>> = const { std::cell::RefCell::new(None) };
}

fn with_clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> std::result::Result<T, arboard::Error>) -> Result<T> {
    CLIPBOARD.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(arboard::Clipboard::new()?);
        }
        Ok(f(c.as_mut().unwrap())?)
    })
}

/// Release the clipboard before exiting (on X11 this hands the contents to the clipboard manager).
pub fn clipboard_shutdown() {
    CLIPBOARD.with(|c| c.borrow_mut().take());
}

pub fn clipboard_set_text(s: String) -> Result<()> {
    with_clipboard(|cb| cb.set_text(s))
}

pub fn clipboard_get_text() -> Result<String> {
    with_clipboard(|cb| cb.get_text())
}

pub fn clipboard_set_image(p: &Pixmap) -> Result<()> {
    // macOS: PNG and TIFF side by side (arboard writes TIFF only, which some apps don't read).
    #[cfg(target_os = "macos")]
    {
        let rgba = raster::to_image(p);
        let (mut png, mut tiff) = (std::io::Cursor::new(Vec::new()), std::io::Cursor::new(Vec::new()));
        let encoded = rgba.write_to(&mut png, image::ImageFormat::Png).is_ok() && rgba.write_to(&mut tiff, image::ImageFormat::Tiff).is_ok();
        if encoded && crate::macos::pasteboard_set_image(png.get_ref(), tiff.get_ref()) {
            LOCAL_COPY.with(|l| l.borrow_mut().take());
            return Ok(());
        }
    }
    let bytes = raster::demultiplied(p);
    let img = arboard::ImageData { width: p.width() as usize, height: p.height() as usize, bytes: bytes.into() };
    match with_clipboard(|cb| cb.set_image(img)) {
        Ok(()) => {
            LOCAL_COPY.with(|l| l.borrow_mut().take());
            Ok(())
        }
        Err(e) => {
            // Copy and paste keep working inside the app even without a system clipboard.
            log::warn!("system clipboard unavailable: {e}");
            LOCAL_COPY.with(|l| *l.borrow_mut() = Some(p.clone()));
            Ok(())
        }
    }
}

/// Turn a `file://` URI (as file managers put on the clipboard) or a plain path into a path.
fn path_from_clipboard_text(text: &str) -> Option<std::path::PathBuf> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let Some(rest) = line.strip_prefix("file://") else { return Some(line.into()) };
    // Skip an optional host ("file://localhost/…") and decode %XX escapes.
    let rest = &rest[rest.find('/')?..];
    let raw = rest.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (raw[i], raw.get(i + 1).copied().and_then(hex), raw.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                bytes.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, _, _) => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned().into())
}

/// The picture on the clipboard, looked for in this order:
/// 1. files copied in a file manager (the picture in the file, at full quality, any format
///    Paint opens — also what Finder's ⌘C gives, rather than the file's icon);
/// 2. picture data in any format the platform offers (macOS: PNG, JPEG, GIF, BMP, WebP, TIFF or
///    anything macOS can render; Linux: `image/png`, then other `image/*` types via
///    `wl-paste`/`xclip` when installed);
/// 3. a file path or `file://` URI copied as text;
/// 4. the last picture copied in this app, when the system clipboard is unavailable.
pub fn clipboard_get_image() -> Result<Option<Pixmap>> {
    let local = || LOCAL_COPY.with(|l| l.borrow().clone());
    if let Ok(files) = with_clipboard(|cb| cb.get().file_list()) {
        let mut failure = None;
        for f in files.iter().filter(|f| f.is_file()) {
            match load_pixmap(f) {
                Ok(p) => return Ok(Some(p)),
                Err(_) => {
                    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    failure = Some(anyhow!("The copied file “{name}” is not a picture Paint can open."));
                }
            }
        }
        if let Some(e) = failure {
            return Err(e);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(bytes) = crate::macos::pasteboard_image_data() {
        return decode_bytes(&bytes).map(Some);
    }
    let err = match with_clipboard(|cb| cb.get_image()) {
        Ok(img) => {
            let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
                .ok_or_else(|| anyhow!("bad clipboard image"))?;
            return Ok(Some(raster::from_image(rgba)));
        }
        Err(e) => e,
    };
    #[cfg(not(target_os = "macos"))]
    if let Some(bytes) = crate::platform::clipboard_image_via_tools() {
        if let Ok(p) = decode_bytes(&bytes) {
            return Ok(Some(p));
        }
    }
    if let Ok(text) = clipboard_get_text() {
        if let Some(path) = path_from_clipboard_text(&text).filter(|p| p.is_file()) {
            return load_pixmap(&path).map(Some);
        }
    }
    match (local(), err.downcast_ref::<arboard::Error>()) {
        (Some(p), _) => Ok(Some(p)),
        (None, Some(arboard::Error::ContentNotAvailable)) => Ok(None),
        (None, _) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("unix-paint-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn project_roundtrip() {
        let mut d = Document::new(16, 8);
        d.layers[0].pixels_mut().pixels_mut()[3] = Rgba::rgb(1, 2, 3).premul();
        d.layers.push(Layer::new("Top", 16, 8));
        d.layers[1].visible = false;
        d.background = Rgba::rgb(9, 9, 9);
        d.monochrome = true;
        d.layer_counter = 7;
        let p = tmpdir().join("a.paint");
        save(&d, &p, Format::Project).unwrap();
        let mut e = load(&p).unwrap();
        assert_eq!(e.layers.len(), 2);
        assert_eq!(e.layers[1].name, "Top");
        assert!(!e.layers[1].visible);
        assert_eq!(e.background, Rgba::rgb(9, 9, 9));
        assert_eq!(raster::get_pixel(&e.layers[0].pixels, 3, 0), Some(Rgba::rgb(1, 2, 3)));
        assert!(e.monochrome);
        assert_eq!(e.next_layer_name(), "Layer 8");
    }

    #[test]
    fn resolution_round_trips() {
        let dir = tmpdir();
        for (f, ext) in [(Format::Png, "png"), (Format::Jpeg, "jpg"), (Format::Bmp, "bmp")] {
            let mut d = Document::new(8, 8);
            d.dpi = 300.0;
            let p = dir.join(format!("dpi.{ext}"));
            save(&d, &p, f).unwrap();
            assert_eq!(load(&p).unwrap().dpi, 300.0, "{ext}");
        }
        // No resolution stored: Paint's default.
        let p = dir.join("plain.gif");
        save(&Document::new(4, 4), &p, Format::Gif).unwrap();
        assert_eq!(load(&p).unwrap().dpi, 96.0);
    }

    #[test]
    fn jpeg_quality_is_used() {
        let dir = tmpdir();
        let mut d = Document::new(64, 64);
        for (i, px) in d.layers[0].pixels_mut().pixels_mut().iter_mut().enumerate() {
            *px = Rgba::rgb((i * 7) as u8, (i * 13) as u8, (i * 29) as u8).premul();
        }
        let size = |q: u8| {
            let p = dir.join(format!("q{q}.jpg"));
            save_with(&d, &p, Format::Jpeg, &SaveOptions { jpeg_quality: q }).unwrap();
            std::fs::metadata(&p).unwrap().len()
        };
        assert!(size(30) < size(95));
    }

    #[test]
    fn svg_opens_at_its_size() {
        let p = tmpdir().join("d.svg");
        std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="20" height="20" fill="#ff0000"/></svg>"##).unwrap();
        let d = load(&p).unwrap();
        assert_eq!((d.width, d.height), (40, 20));
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 5, 5), Some(Rgba::rgb(255, 0, 0)));
        assert_eq!(raster::get_pixel(&d.layers[0].pixels, 30, 5).unwrap().a, 0);
    }

    #[test]
    fn version_1_projects_without_new_fields_still_open() {
        let p = tmpdir().join("old.paint");
        let header = r#"{"width":2,"height":2,"dpi":96.0,"background":{"r":255,"g":255,"b":255,"a":255},"background_visible":true,"active":0,"layers":[{"name":"Layer 3","visible":true}]}"#;
        let png = raster::new_pixmap(2, 2).encode_png().unwrap();
        let mut data = MAGIC.to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(header.len() as u32).to_le_bytes());
        data.extend_from_slice(header.as_bytes());
        data.extend_from_slice(&(png.len() as u64).to_le_bytes());
        data.extend_from_slice(&png);
        std::fs::write(&p, &data).unwrap();
        let mut d = load(&p).unwrap();
        assert!(!d.monochrome);
        assert_eq!(d.next_layer_name(), "Layer 4");
    }

    #[test]
    fn malformed_project_is_rejected_not_panicking() {
        let dir = tmpdir();
        let p = dir.join("bad.paint");
        for header in [r#"{"width":0,"height":8,"dpi":96.0,"background":{"r":0,"g":0,"b":0,"a":255},"background_visible":true,"active":0,"layers":[{"name":"a","visible":true}]}"#,
                       r#"{"width":4000000000,"height":8,"dpi":96.0,"background":{"r":0,"g":0,"b":0,"a":255},"background_visible":true,"active":0,"layers":[{"name":"a","visible":true}]}"#] {
            let mut data = MAGIC.to_vec();
            data.extend_from_slice(&VERSION.to_le_bytes());
            data.extend_from_slice(&(header.len() as u32).to_le_bytes());
            data.extend_from_slice(header.as_bytes());
            data.extend_from_slice(&u64::MAX.to_le_bytes());
            std::fs::write(&p, &data).unwrap();
            assert!(load(&p).is_err());
        }
    }

    #[test]
    fn clipboard_uris_are_decoded() {
        let p = |s| path_from_clipboard_text(s).unwrap();
        assert_eq!(p("file:///tmp/my%20pic.png\n"), std::path::PathBuf::from("/tmp/my pic.png"));
        assert_eq!(p("file://localhost/tmp/a.png"), std::path::PathBuf::from("/tmp/a.png"));
        assert_eq!(p("/tmp/100%.png"), std::path::PathBuf::from("/tmp/100%.png"));
    }

    #[test]
    fn failed_save_leaves_no_temp_file() {
        let dir = tmpdir().join("nosuchdir");
        let d = Document::new(4, 4);
        assert!(save(&d, &dir.join("x.png"), Format::Png).is_err());
        // A directory of its own: other tests save into the shared one concurrently.
        let dir = tmpdir().join("atomic");
        std::fs::create_dir_all(&dir).unwrap();
        save(&d, &dir.join("clean.png"), Format::Png).unwrap();
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("unix-paint-tmp")));
    }

    #[test]
    fn clipboard_bytes_decode_in_any_format() {
        let mut rgba = image::RgbaImage::new(6, 4);
        for p in rgba.pixels_mut() {
            *p = image::Rgba([10, 200, 30, 255]);
        }
        for f in [image::ImageFormat::Png, image::ImageFormat::Jpeg, image::ImageFormat::Bmp, image::ImageFormat::Gif, image::ImageFormat::Tiff, image::ImageFormat::WebP] {
            let mut buf = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8().write_to(&mut buf, f).unwrap();
            let p = decode_bytes(buf.get_ref()).unwrap_or_else(|e| panic!("{f:?}: {e}"));
            assert_eq!((p.width(), p.height()), (6, 4), "{f:?}");
            let c = raster::get_pixel(&p, 2, 2).unwrap();
            assert!(c.g > 150 && c.r < 60, "{f:?} {c:?}");
        }
        assert!(decode_bytes(b"not a picture").is_err());
    }

    #[test]
    fn flat_formats_roundtrip_size() {
        let mut d = Document::new(20, 10);
        d.layers[0].pixels_mut().fill(Rgba::rgb(200, 10, 10).to_skia());
        for f in [Format::Png, Format::Jpeg, Format::Bmp, Format::Gif, Format::Tiff, Format::WebP] {
            let p = tmpdir().join(format!("x.{}", f.extensions()[0]));
            save(&d, &p, f).unwrap();
            let e = load(&p).unwrap_or_else(|err| panic!("{f:?}: {err}"));
            assert_eq!((e.width, e.height), (20, 10), "{f:?}");
            let c = raster::get_pixel(&e.layers[0].pixels, 5, 5).unwrap();
            assert!((c.r as i32 - 200).abs() < 8 && c.g < 30, "{f:?} {c:?}");
        }
    }
}
