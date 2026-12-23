//! Engine test suite: colour maths, raster ops, brushes, shapes, selections, layers, undo,
//! file formats, text and settings. Everything here runs headless (no window or GPU).
//!
//! The per-module `#[cfg(test)]` blocks hold the original smoke tests; this tree holds the
//! broader behavioural, edge-case and colour-accuracy checks.

mod util;

mod brushes;
mod color;
mod doc;
mod history;
mod io;
mod raster;
mod selection;
mod settings;
mod shapes;
mod text;
