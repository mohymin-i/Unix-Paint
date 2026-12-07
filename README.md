# Paint for Unix

A from-scratch rebuild of **Windows 11 Paint** for Linux and macOS, written in Rust
([egui](https://github.com/emilk/egui) for the UI, [tiny-skia](https://github.com/RazrFalcon/tiny-skia)
for rasterising, [cosmic-text](https://github.com/pop-os/cosmic-text) for text).

The feature set and layout follow Paint (version 11.2609.401.0, reverse-engineered with Ghidra;
see [`re/FINDINGS.md`](re/FINDINGS.md)). Where an exact copy isn't possible, the look is a cleaner,
modern take. All artwork is original or open-source: Microsoft's icons, brush textures and other
bitmaps are not used.

## Features

| Area | What's there |
|---|---|
| **Selection** | Rectangle and free-form, select all, invert selection, delete, transparent selection (colour 2 becomes see-through), move, resize with 8 handles (Shift keeps the aspect ratio), Ctrl+drag stamps copies, Shift+drag leaves a trail of copies, arrow-key nudging |
| **Image** | Crop to selection, resize & skew (percent or pixels, keep aspect ratio), rotate 90°/180°/custom angle, flip horizontally/vertically, invert colours. All of these act on the selection when there is one |
| **Tools** | Pencil (hard-edged), fill bucket with adjustable tolerance, text, eraser (paints colour 2 on the picture like classic Paint; right-click replaces colour 1 with colour 2; erases to transparency on upper layers), colour picker (switches back to the previous tool, like Paint), magnifier (left click zooms in, right click zooms out) |
| **Brushes** | Brush, calligraphy brush (45°), calligraphy pen (135°), airbrush (keeps spraying while held), oil, crayon, marker, natural pencil, watercolour. Each has its own size and opacity |
| **Shapes** | All 23 Paint shapes: line, curve (drag, then two bends), oval, rectangle, rounded rectangle, polygon, triangle, right triangle, diamond, pentagon, hexagon, four arrows, 4/5/6-point stars, three callouts, heart, lightning. Shapes stay editable (move, resize, change colours/size/outline/fill) until you click elsewhere. Outline and fill can be none, solid, crayon, marker, oil, natural pencil or watercolour. Shift draws squares/circles and 45° lines |
| **Colours** | Colour 1 / colour 2 with an active slot, the 20-colour Paint palette, 10 custom colours, an Edit colours dialog (HSV square, hue bar, RGB, hex). The right mouse button draws with colour 2 |
| **Text** | Any installed font family, point size, bold/italic/underline/strikethrough, left/centre/right alignment, optional filled background. The text box wraps, grows to fit, and can be moved and resized. Undo inside the box takes back a word at a time and redo puts it back; undoing "Draw text" after clicking away brings the text back for editing. Double-click selects a word; Ctrl+arrows (⌥ on macOS) move by word; on macOS ⌘+arrows jump to the ends of the line or text and ⌘⌫ deletes to the start of the line. Dead keys, compose and CJK input methods work through the system input method |
| **Layers** | Add, duplicate, delete, merge down, reorder, rename, show/hide, background colour and visibility, flatten |
| **View** | Zoom 1–3200% (Ctrl+wheel zooms at the pointer), fit to window, rulers, gridlines (pixel grid at ≥400%), status bar, thumbnail window, full screen, light/dark/system theme |
| **Canvas** | Drag the canvas edges to resize. Pan with Space+drag or the middle mouse button |
| **Files** | Open PNG, JPEG, BMP, GIF, TIFF, WEBP, ICO, TGA, PNM, QOI and SVG; HEIC and AVIF through the system (macOS ImageIO; on Linux `heif-convert`, `avifdec` or ImageMagick). Save as PNG, JPEG (quality asked in Save as), BMP, GIF, TIFF, WEBP, ICO or a layered `.paint` project. Resolution (DPI) is read from and written to PNG, JPEG and BMP. Before saving in a format that loses something (layers, transparency, colours, size) a dialog says what and offers a Paint project instead. Import a picture onto the canvas, recent files, drag and drop (Ctrl+drop pastes), unsaved-changes prompt. Several files open in a window each; File → New window. Saving edits to a picture you opened writes a copy next to it (“photo (edited).jpg”) and leaves the original alone; a dialog before the first save lets you replace the original instead or stop asking, and both choices live in **File → Settings** |
| **Edit** | Undo/redo (50 levels, like Paint), cut/copy/paste through the system clipboard, clear image. Paste accepts PNG, JPEG, GIF, BMP, WebP and TIFF data, anything else macOS can display, and picture files copied in Finder or a file manager; on Linux, formats other than PNG need `wl-paste` (Wayland) or `xclip` (X11). Copy offers PNG (plus TIFF on macOS). A pasted picture can be resized with its handles (Shift keeps proportions), staying crisp unless Settings → Smooth resizing and rotation is on, which resamples it smoothly when you let go; pasting a picture larger than the canvas grows the canvas |
| **System** | Print through CUPS (`lp`): printer, copies, paper size, orientation, fit-to-page or scale, margins, centring, live preview, and a Page setup dialog that is remembered; `unix-paint /p FILE` and `/pt FILE PRINTER` print without opening a window. Set as desktop background (fill/tile/centre) on GNOME, KDE Plasma, Cinnamon, MATE, XFCE, feh and macOS (no permission prompt). Image properties: size in px/in/cm, DPI, black-and-white mode, transparency |
| **Safety** | Unsaved work is copied aside every minute (and when the app crashes); after a crash Paint offers to restore it. Saves are atomic |
| **Accessibility** | Every control is named for screen readers, and commands are announced (Copied, Pasted, Undo …). Customisable quick-access toolbar |

### Classic by default

Windows 11 Paint is often criticised for anti-aliasing everything, blurring pixel art when it
resizes or re-pastes, and leaving halos when you fill. Here drawing is crisp like classic Paint:
hard edges, nearest-neighbour resizing, exact fills. **File → Settings → Drawing** turns on smooth
edges and smooth resizing if you prefer them; the Resize dialog also has its own "Smooth" box.

### Keyboard shortcuts

**File → Settings → Keyboard shortcuts…** lists every command: click *Set* (or *Change*) and press
the keys, or untick a shortcut to switch it off. A few keys always work and aren't shortcuts: typing
and caret keys in a text box, Esc (cancel, deselect, leave full screen), the arrow keys to nudge a
selection, and copy/paste inside text fields. On macOS, Esc opens Save as when there is nothing to
finish, cancel or close; **File → Settings → Esc opens Save as** switches that on or off, on Linux too.

**On Linux** there are none until you choose them; *Use Paint's usual keys* fills in classic Paint's
set to adjust from.

**On macOS** the standard keys are set the first time Paint runs. They never replace keys you chose
yourself, and what you clear or switch off stays that way (*Use the standard Mac keys* brings them
back). The File, Edit and View menus in the menu bar show the keys as you have set them.

| | |
|---|---|
| File | ⌘N new, ⇧⌘N new window, ⌘O open, ⌘S save, ⇧⌘S save as, ⌘P print, ⇧⌘P page setup, ⌘E image properties, ⌘, settings, ⌘W close |
| Edit | ⌘Z undo, ⇧⌘Z redo, ⌘X cut, ⌘C copy, ⌘V paste, ⌘A select all, ⌫ or ⌦ delete selection |
| Image | ⇧⌘X crop, ⌥⌘I resize and skew, ⇧⌘I invert colours |
| View | ⌘+ (or ⌘=) zoom in, ⌘- zoom out, ⌘0 actual size, ⌘9 fit to window, ⌘R rulers, ⌘G gridlines, ⌃⌘F full screen, ⌘M minimise, ⌘/ keyboard shortcuts |
| Tools | [ and ] brush size, ⌘B / ⌘I / ⌘U bold, italic, underline |
| App menu | ⌘Q quit, ⌘H hide, ⌥⌘H hide others |

### Not included

- **Wayland drag and drop**: winit 0.30 doesn't deliver dropped files on native Wayland (X11,
  XWayland and macOS work). Use File → Open or Import.
- **AI features** (Cocreator, Image Creator, generative fill/erase, background removal, stickers,
  coloring book). These depend on Microsoft cloud services and NPU models.
- **Windows-only integration**: OLE embedding, scanner/camera import, the Store codec installer.
- **`.paint` compatibility**: Microsoft's project format lives in `ProjectFile.dll`, which wasn't
  available to analyse. This rebuild's `.paint` files are layered too, but they use their own
  format (documented in `src/io.rs`).

## Building

You need Rust (stable, edition 2024) and a C toolchain for linking.

```sh
cargo build --release
./target/release/unix-paint [FILE]
```

- **Linux:** a normal `cc` is enough. No GTK or other `-dev` packages are needed: file dialogs use
  the XDG desktop portal and the clipboard works on both Wayland and X11. To install for the
  current user (binary, `.desktop` entry, icon): `packaging/install-linux.sh`.
- **macOS** (11 or later, Apple silicon or Intel): install the Xcode command line tools
  (`xcode-select --install`) and Rust, then run `packaging/macos-dmg.sh`. It builds an ad-hoc
  signed `target/Paint.app` and wraps it in `target/Paint-<version>.dmg`: open the disk image and
  drag Paint onto Applications. The app is built for the build Mac's chip: one built on Apple
  silicon runs on every Apple silicon Mac (M1 or later) with macOS 11 or later, but not on Intel.
  By default it has no Developer ID signature, so when the disk image is downloaded or AirDropped
  to another Mac, macOS blocks the first launch: allow it once under System Settings > Privacy &
  Security > Open Anyway. With an Apple Developer Program membership you can sign and notarise
  it instead, so it opens cleanly everywhere: `PAINT_SIGN_IDENTITY="Developer ID Application:
  Your Name (TEAMID)" PAINT_NOTARY_PROFILE=paint-notary packaging/macos-dmg.sh`, after saving
  notarisation credentials once with `xcrun notarytool store-credentials paint-notary`.
  To remove it again, quit Paint and double-click
  *Uninstall Paint.command* on the disk image, or run
  `sh /Applications/Paint.app/Contents/Resources/uninstall.sh` (`--dry-run` lists what it would
  remove). It deletes the app, its settings and crash-recovery copies
  (`~/Library/Application Support/unix-paint`) and the files macOS keeps for it, and asks first.
  (`packaging/macos-bundle.sh` alone just builds the app.) The app opens pictures from Finder
  (Open With, double-click, dropping on the Dock icon) and owns `.paint` projects. The menu bar
  has File, Edit, View and Window menus as well as the ones in the window, and the usual ⌘
  shortcuts work (see [Keyboard shortcuts](#keyboard-shortcuts)), also in the Open and Save
  dialogs. ⌘Q asks to save unsaved changes first. Pinch on a trackpad to zoom. HEIC and AVIF open through ImageIO. Printing goes through the CUPS `lp` that macOS
  includes.

If there's no system C compiler (as on the machine this was developed on), you can use
[Zig](https://ziglang.org) as the linker: point `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER` at a
small wrapper that runs `zig cc -target x86_64-linux-gnu.2.35 "$@"`.

## Testing

```sh
cargo test                                   # unit tests, plus the whole app driven frame by frame without a window
PAINT_MONKEY=400 cargo test --release random_use              # 400 more rounds of random use
cargo test --release bench -- --ignored --nocapture --test-threads 1   # timings on big pictures
./target/release/unix-paint --script tests/scripts/tour.txt   # drive the real UI
```

`src/app_tests.rs` feeds real input events to the app headless and checks what it would put on
screen: after every step of the random-use test the canvas must match a complete redraw, and
undoing then redoing everything must lead back to the same picture. The benchmarks time image
operations, opening and saving, brush strokes and frames on pictures up to 8000×8000.

`--script` replays pointer, keyboard and command input through the real UI and can take
screenshots and save files along the way. The command language is documented in
`src/script.rs`. Scripted runs never read or write your settings; set `UNIX_PAINT_RECOVERY_DIR`
to test crash recovery (`cmd panic`, then `cmd restore` in the next run).

## Project layout

```
src/
  app.rs          application state, commands, texture compositing
  app_tests.rs    the app driven headless: UI behaviour tests, random use, benchmarks
  doc.rs          document: layers over a background, compositing
  history.rs      undo/redo (changed-rectangle patches + whole-document snapshots)
  brush.rs        stroke engine: pencil, 9 brushes, eraser, textured shape media
  shapes.rs       the 23 auto-shapes
  shape_edit.rs   editable pending shapes
  selection.rs    rectangle/free-form/inverted selections, floating content
  text.rs         text box editing and rendering
  raster.rs       blending, flood fill, flip/rotate/resize/skew, invert, conversions (big pictures on several threads)
  io.rs           image formats, .paint projects, clipboard
  keymap.rs       keyboard shortcuts and the standard Mac keys
  recovery.rs     autosave and crash recovery
  platform.rs     printing (CUPS), desktop wallpaper, system image decoders, new windows
  macos.rs        Finder open, Quit, desktop picture, pasteboard, ImageIO (macOS only)
  macos/menu.rs   the menu bar (macOS only)
  settings.rs     persisted preferences (~/.config/unix-paint/ on Linux,
                  ~/Library/Application Support/unix-paint/ on macOS)
  script.rs       scripted UI driver for tests
  ui/             toolbar, canvas, menus/status bar/layers panel, dialogs, theme, shortcuts
re/               reverse-engineering notes and scripts (Ghidra, PE resources)
packaging/        .desktop file, Linux install script, macOS app/.dmg build and uninstall scripts
```

## Credits

Icons: [Phosphor Icons](https://phosphoricons.com) (MIT, see `assets/fonts/PHOSPHOR-LICENSE-MIT.txt`).
Not affiliated with or endorsed by Microsoft. "Paint" and "Windows" are trademarks of Microsoft.
