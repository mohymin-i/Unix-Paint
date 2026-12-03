//! macOS integration: application events that winit doesn't forward — files opened from Finder
//! ("Open With", double-click, dropping onto the Dock icon) and the Quit command (⌘Q, the app
//! menu, logging out) — setting the desktop picture, and reading/writing pictures on the
//! pasteboard in more formats than arboard handles (it only reads TIFF).
//!
//! winit owns the `NSApplicationDelegate`, so the two delegate methods are added to its class at
//! runtime. That has to happen before AppKit delivers the files a launch was asked to open, which
//! is before eframe creates the app, so `prepare` (called from `main`) does it when the
//! application posts `NSApplicationWillFinishLaunchingNotification`. The callbacks only queue
//! requests; `PaintApp` picks them up on its next frame.

pub mod menu;

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2::AnyThread;
use objc2_app_kit::{
    NSApplication, NSApplicationWillFinishLaunchingNotification, NSImage, NSImageScaling, NSPasteboard,
    NSPasteboardTypePNG, NSPasteboardTypeTIFF, NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageScalingKey,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSString, NSURL};
use std::path::Path;
use std::ptr::NonNull;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static CTX: OnceLock<egui::Context> = OnceLock::new();
static OPEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static QUIT: AtomicBool = AtomicBool::new(false);
/// Whether quitting right now would lose work (kept up to date by the app every frame).
static UNSAVED: AtomicBool = AtomicBool::new(false);

const NS_TERMINATE_CANCEL: usize = 0;
const NS_TERMINATE_NOW: usize = 1;

fn wake() {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

extern "C-unwind" fn open_urls(_this: &AnyObject, _sel: Sel, _app: &AnyObject, urls: &NSArray<NSURL>) {
    let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path()).collect();
    log::debug!("application:openURLs: {paths:?}");
    if let Ok(mut q) = OPEN.lock() {
        q.extend(paths);
    }
    wake();
}

extern "C-unwind" fn should_terminate(_this: &AnyObject, _sel: Sel, _app: &AnyObject) -> usize {
    log::debug!("applicationShouldTerminate: unsaved={}", UNSAVED.load(Ordering::SeqCst));
    if UNSAVED.load(Ordering::SeqCst) {
        // Let the app ask "Save changes?" and close itself afterwards. (NSTerminateLater would
        // let a logout wait for the answer, but AppKit then spins a nested run loop inside
        // winit's event handling, which winit doesn't support; cancelling is the safe choice.)
        QUIT.store(true, Ordering::SeqCst);
        wake();
        NS_TERMINATE_CANCEL
    } else {
        // Nothing to lose: quit straight away (settings are written in `App::on_exit`).
        NS_TERMINATE_NOW
    }
}

/// Arrange for the delegate methods to be added as soon as the application starts launching.
/// Call from `main`, before eframe starts the event loop.
pub fn prepare() {
    menu::prepare();
    let block = block2::RcBlock::new(|_: NonNull<NSNotification>| install_methods());
    // SAFETY: the block only touches AppKit on the main thread, where this notification is posted
    // (`queue: None` runs it synchronously on the posting thread).
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
            None,
            &block,
        )
    };
    // The observer lives for the whole process.
    std::mem::forget(observer);
}

/// Give the callbacks a way to wake the UI, and set up the menu bar. Also installs the methods if
/// `prepare` didn't run.
pub fn attach(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    install_methods();
    menu::install();
}

fn install_methods() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        log::warn!("no NSApplication delegate; Finder open and Quit hooks not installed");
        return;
    };
    let obj: &AnyObject = delegate.as_ref();
    let cls = obj.class() as *const AnyClass as *mut AnyClass;
    // SAFETY: the implementations match the selectors' Objective-C signatures, given by the
    // type encodings ("v@:@@" = void (id self, SEL _cmd, id app, NSArray *urls); "Q@:@" =
    // NSUInteger (id self, SEL _cmd, id app)). `class_addMethod` leaves existing methods alone,
    // so running this twice is harmless.
    unsafe {
        let imp: Imp = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>), Imp>(open_urls);
        class_addMethod(cls, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
        let imp: Imp = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> usize, Imp>(should_terminate);
        class_addMethod(cls, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr());
    }
}

pub fn set_unsaved(v: bool) {
    UNSAVED.store(v, Ordering::SeqCst);
}

/// Files Finder asked us to open since the last call.
pub fn take_open_requests() -> Vec<PathBuf> {
    OPEN.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// True once after the user chose Quit while there were unsaved changes.
pub fn take_quit_request() -> bool {
    QUIT.swap(false, Ordering::SeqCst)
}

// ---------------------------------------------------------------------------------------------
// Desktop picture. NSWorkspace sets it directly: no Automation permission prompt (unlike asking
// System Events through `osascript`), and the scaling can be chosen.

/// Size in pixels of the largest screen, for pre-rendering tiled or centred wallpapers.
pub fn largest_screen_pixels() -> Option<(u32, u32)> {
    let mtm = MainThreadMarker::new()?;
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let (f, k) = (s.frame(), s.backingScaleFactor());
            ((f.size.width * k).round() as u32, (f.size.height * k).round() as u32)
        })
        .max_by_key(|&(w, h)| w as u64 * h as u64)
}

/// Show the picture at `path` on every screen, scaled to cover the screen (cropping the
/// overflow when `clip`) or, without `clip`, to fit inside it.
pub fn set_desktop_picture(path: &Path, clip: bool) -> anyhow::Result<()> {
    let mtm = MainThreadMarker::new().ok_or_else(|| anyhow::anyhow!("must run on the main thread"))?;
    let url = NSURL::from_file_path(path).ok_or_else(|| anyhow::anyhow!("bad path {}", path.display()))?;
    let scaling = NSNumber::numberWithUnsignedInteger(NSImageScaling::ScaleProportionallyUpOrDown.0);
    let clipping = NSNumber::numberWithBool(clip);
    // SAFETY: the option keys are AppKit's own constants, with the value types it documents.
    let options = unsafe {
        NSDictionary::from_slices(
            &[NSWorkspaceDesktopImageScalingKey, NSWorkspaceDesktopImageAllowClippingKey],
            &[scaling.as_ref() as &AnyObject, clipping.as_ref() as &AnyObject],
        )
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let screens = NSScreen::screens(mtm);
    if screens.is_empty() {
        anyhow::bail!("no screens found");
    }
    for screen in screens.iter() {
        // SAFETY: `options` maps option keys to the documented value types.
        unsafe { workspace.setDesktopImageURL_forScreen_options_error(&url, &screen, &options) }
            .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Pasteboard pictures.

/// Encoded picture data on the general pasteboard: the first of the formats the `image` crate
/// decodes that is present (PNG first, as it is lossless and keeps transparency), otherwise
/// whatever macOS itself can render (HEIC, PDF, ...) converted to TIFF.
pub fn pasteboard_image_data() -> Option<Vec<u8>> {
    let pb = NSPasteboard::generalPasteboard();
    // SAFETY: the type constants are AppKit's; the other names are standard UTIs.
    unsafe {
        if let Some(d) = pb.dataForType(NSPasteboardTypePNG) {
            return Some(d.to_vec());
        }
        for uti in ["public.jpeg", "com.compuserve.gif", "com.microsoft.bmp", "org.webmproject.webp"] {
            if let Some(d) = pb.dataForType(&NSString::from_str(uti)) {
                return Some(d.to_vec());
            }
        }
        if let Some(d) = pb.dataForType(NSPasteboardTypeTIFF) {
            return Some(d.to_vec());
        }
    }
    // Last resort: let NSImage read whatever image representation is there.
    let image = NSImage::initWithPasteboard(NSImage::alloc(), &pb)?;
    image.TIFFRepresentation().map(|d| d.to_vec())
}

/// A picture file decoded by macOS itself (HEIC, AVIF, ...), as TIFF data.
pub fn image_file_data(path: &Path) -> Option<Vec<u8>> {
    let url = NSURL::from_file_path(path)?;
    let image = NSImage::initWithContentsOfURL(NSImage::alloc(), &url)?;
    image.TIFFRepresentation().map(|d| d.to_vec())
}

/// Put a picture on the pasteboard as both PNG and TIFF, so every app finds a format it reads.
pub fn pasteboard_set_image(png: &[u8], tiff: &[u8]) -> bool {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    // SAFETY: the data objects are fresh copies; the types are AppKit's constants.
    unsafe {
        let a = pb.setData_forType(Some(&NSData::with_bytes(png)), NSPasteboardTypePNG);
        let b = pb.setData_forType(Some(&NSData::with_bytes(tiff)), NSPasteboardTypeTIFF);
        a || b
    }
}
