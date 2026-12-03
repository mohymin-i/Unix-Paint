//! Crash recovery (the counterpart of Paint's RestartRecovery): while a picture has unsaved
//! changes, a copy is written every minute (and when the app panics) to
//! `<data dir>/unix-paint/recovery/<id>.paint`, with `<id>.json` describing it. Each running
//! window holds a lock on its `<id>.lock`; at startup, recovery files whose lock is free belong to
//! a window that didn't close normally, and are offered back.

use crate::doc::Document;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often unsaved work is copied.
pub const INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Meta {
    /// The file the picture came from or was last saved as, if any.
    pub original: Option<PathBuf>,
    pub title: String,
    /// When the copy was written, in seconds since the Unix epoch.
    pub saved_unix: u64,
}

/// Unsaved work left behind by a window that didn't close normally.
#[derive(Clone, Debug)]
pub struct Entry {
    pub project: PathBuf,
    pub meta: Meta,
}

impl Entry {
    fn sibling(&self, ext: &str) -> PathBuf {
        self.project.with_extension(ext)
    }

    /// Read the entry whose picture is at `project`.
    pub fn at(project: &Path) -> Option<Entry> {
        let meta = serde_json::from_slice(&std::fs::read(project.with_extension("json")).ok()?).ok()?;
        Some(Entry { project: project.to_path_buf(), meta })
    }

    /// Delete the recovered copy and its description.
    pub fn discard(&self) {
        for p in [self.project.clone(), self.sibling("json"), self.sibling("lock")] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// "5 minutes ago", "2 days ago", ...
    pub fn age(&self) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let s = now.saturating_sub(self.meta.saved_unix);
        let (n, unit) = match s {
            0..60 => return "just now".into(),
            60..3600 => (s / 60, "minute"),
            3600..86400 => (s / 3600, "hour"),
            _ => (s / 86400, "day"),
        };
        format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
    }
}

/// Where copies go. `UNIX_PAINT_RECOVERY_DIR` overrides it (and turns recovery on in scripted
/// test runs, which otherwise leave the user's data alone).
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("UNIX_PAINT_RECOVERY_DIR") {
        return Some(PathBuf::from(d));
    }
    dirs::data_dir().map(|d| d.join("unix-paint").join("recovery"))
}

/// This window's recovery slot.
pub struct Recovery {
    project: PathBuf,
    /// Held (locked) for as long as the window is open.
    _lock: File,
    last_generation: u64,
    last_write: Instant,
    /// A copy is being written on a worker thread.
    writing: Arc<AtomicBool>,
}

impl Recovery {
    /// Claim a recovery slot for this window. `None` if the directory can't be used.
    pub fn start() -> Option<Recovery> {
        Self::start_in(&dir()?)
    }

    fn start_in(dir: &Path) -> Option<Recovery> {
        std::fs::create_dir_all(dir).ok()?;
        let started = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis();
        let id = format!("{}-{started}", std::process::id());
        let lock = File::create(dir.join(format!("{id}.lock"))).ok()?;
        lock.try_lock().ok()?;
        Some(Recovery {
            project: dir.join(format!("{id}.paint")),
            _lock: lock,
            last_generation: u64::MAX,
            last_write: Instant::now(),
            writing: Arc::new(AtomicBool::new(false)),
        })
    }

    fn meta(doc: &Document) -> Meta {
        Meta {
            original: doc.path.clone(),
            title: doc.title(),
            saved_unix: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        }
    }

    /// Call every frame. Copies the picture in the background when it has unsaved changes that
    /// haven't been copied yet and the interval has passed; removes the copy once there are no
    /// unsaved changes. `generation` changes with every edit.
    pub fn tick(&mut self, doc: &Document, generation: u64, unsaved: bool) {
        if !unsaved {
            if self.last_generation != u64::MAX {
                self.clear();
            }
            return;
        }
        if generation == self.last_generation || self.last_write.elapsed() < INTERVAL || self.writing.load(Ordering::SeqCst) {
            return;
        }
        self.last_generation = generation;
        self.last_write = Instant::now();
        self.writing.store(true, Ordering::SeqCst);
        // Layers are shared, not copied; the worker only reads them.
        let doc = doc.clone();
        let (project, writing) = (self.project.clone(), self.writing.clone());
        std::thread::spawn(move || {
            if let Err(e) = write(&doc, &project) {
                log::warn!("couldn't write the recovery copy: {e:#}");
            }
            writing.store(false, Ordering::SeqCst);
        });
    }

    /// Write the copy right away, on this thread (when the app is about to crash, or to secure
    /// a picture just recovered).
    pub fn write_now(&mut self, doc: &Document, generation: u64) {
        match write(doc, &self.project) {
            Ok(()) => {
                self.last_generation = generation;
                self.last_write = Instant::now();
            }
            Err(e) => log::warn!("couldn't write the recovery copy: {e:#}"),
        }
    }

    /// Remove this window's copy (the picture was saved, discarded or closed normally).
    pub fn clear(&mut self) {
        self.last_generation = u64::MAX;
        let _ = std::fs::remove_file(&self.project);
        let _ = std::fs::remove_file(self.project.with_extension("json"));
    }

    /// Clear and give up the slot (the window is closing normally).
    pub fn finish(mut self) {
        self.clear();
        let _ = std::fs::remove_file(self.project.with_extension("lock"));
    }
}

fn write(doc: &Document, project: &Path) -> anyhow::Result<()> {
    crate::io::save_project(doc, project)?;
    let meta = serde_json::to_vec(&Recovery::meta(doc))?;
    let json = project.with_extension("json");
    let tmp = project.with_extension("json.tmp");
    std::fs::write(&tmp, meta)?;
    std::fs::rename(&tmp, &json)?;
    Ok(())
}

/// Recovery copies left by windows that are no longer running, newest first.
pub fn orphans() -> Vec<Entry> {
    dir().map(|d| orphans_in(&d)).unwrap_or_default()
}

fn orphans_in(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<Entry> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "paint"))
        .filter_map(|p| Entry::at(&p))
        .filter(|e| {
            // A window that is still open holds its lock.
            match File::options().write(true).open(e.sibling("lock")) {
                Ok(f) => f.try_lock().is_ok(),
                Err(_) => true,
            }
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.meta.saved_unix));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_offered_only_after_their_window_is_gone() {
        let dir = std::env::temp_dir().join(format!("unix-paint-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut doc = Document::new(8, 8);
        doc.layers[0].pixels_mut().fill(tiny_skia::Color::BLACK);
        let mut r = Recovery::start_in(&dir).unwrap();
        r.write_now(&doc, 1);
        // Still open (locked): not an orphan.
        assert!(orphans_in(&dir).is_empty());
        let project = r.project.clone();
        // Simulate a crash: the lock is released without cleaning up.
        drop(r);
        // A process that another test is starting just now briefly holds a copy of the lock.
        let mut found = orphans_in(&dir);
        for _ in 0..100 {
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            found = orphans_in(&dir);
        }
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].project, project);
        let back = crate::io::load_project(&found[0].project).unwrap();
        assert_eq!(crate::raster::get_pixel(&back.layers[0].pixels, 3, 3), Some(crate::color::Rgba::BLACK));
        found[0].discard();
        assert!(orphans_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clean_close_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("unix-paint-recovery-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut r = Recovery::start_in(&dir).unwrap();
        r.write_now(&Document::new(4, 4), 1);
        r.finish();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
