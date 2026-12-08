//! The stability check (FR-13): a file is handed on only once its size and mtime have stayed the
//! same for 2 seconds, so a file that is still being written (a scanner, a slow copy) is never
//! queued half-finished.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::time::Instant;

/// Size and mtime as last seen, and since when they have been the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Observation {
    size: u64,
    mtime: Option<SystemTime>,
    since: Instant,
}

/// A file whose size and mtime held still for the whole window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StableFile {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

/// Files waiting to become stable, by path.
#[derive(Debug)]
pub struct StabilityTracker {
    window: Duration,
    pending: HashMap<PathBuf, Observation>,
}

impl StabilityTracker {
    pub fn new(window: Duration) -> Self {
        StabilityTracker {
            window,
            pending: HashMap::new(),
        }
    }

    /// Something happened at `path`: start (or restart) waiting if its size or mtime differ from
    /// what was seen before. A path that is gone or not a file is dropped.
    pub fn observe(&mut self, path: &Path, now: Instant) {
        let Some((size, mtime)) = file_metadata(path) else {
            self.pending.remove(path);
            return;
        };
        match self.pending.get_mut(path) {
            Some(seen) if seen.size == size && seen.mtime == mtime => {}
            Some(seen) => {
                *seen = Observation {
                    size,
                    mtime,
                    since: now,
                };
            }
            None => {
                self.pending.insert(
                    path.to_owned(),
                    Observation {
                        size,
                        mtime,
                        since: now,
                    },
                );
            }
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// When the next file is due to be checked again.
    pub fn next_due(&self) -> Option<Instant> {
        self.pending
            .values()
            .map(|seen| seen.since + self.window)
            .min()
    }

    /// Checks every file that is due: unchanged ones are returned and forgotten, changed ones
    /// wait a full window again, vanished ones are dropped.
    pub fn take_stable(&mut self, now: Instant) -> Vec<StableFile> {
        let due: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, seen)| seen.since + self.window <= now)
            .map(|(path, _)| path.clone())
            .collect();
        let mut stable = Vec::new();
        for path in due {
            let seen = self.pending[&path];
            match file_metadata(&path) {
                Some((size, mtime)) if size == seen.size && mtime == seen.mtime => {
                    self.pending.remove(&path);
                    stable.push(StableFile { path, size, mtime });
                }
                Some((size, mtime)) => {
                    self.pending.insert(
                        path,
                        Observation {
                            size,
                            mtime,
                            since: now,
                        },
                    );
                }
                None => {
                    self.pending.remove(&path);
                }
            }
        }
        stable.sort_by(|a, b| a.path.cmp(&b.path));
        stable
    }
}

fn file_metadata(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    let metadata = std::fs::metadata(path).ok()?;
    metadata
        .is_file()
        .then(|| (metadata.len(), metadata.modified().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const WINDOW: Duration = Duration::from_secs(2);

    #[test]
    fn a_file_left_alone_is_stable_after_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"complete").unwrap();
        let start = Instant::now();
        let mut tracker = StabilityTracker::new(WINDOW);

        tracker.observe(&file, start);
        assert_eq!(tracker.next_due(), Some(start + WINDOW));
        assert!(tracker
            .take_stable(start + Duration::from_millis(1_999))
            .is_empty());

        let stable = tracker.take_stable(start + WINDOW);
        assert_eq!(stable.len(), 1);
        assert_eq!(
            (stable[0].path.as_path(), stable[0].size),
            (file.as_path(), 8)
        );
        assert!(tracker.is_empty());
    }

    #[test]
    fn a_file_still_growing_waits_a_full_window_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"part one").unwrap();
        let start = Instant::now();
        let mut tracker = StabilityTracker::new(WINDOW);
        tracker.observe(&file, start);

        std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(b" and part two")
            .unwrap();
        let checked = start + WINDOW;
        assert!(tracker.take_stable(checked).is_empty());
        assert_eq!(tracker.next_due(), Some(checked + WINDOW));

        let stable = tracker.take_stable(checked + WINDOW);
        assert_eq!(stable.len(), 1);
        assert_eq!(stable[0].size, 21);
    }

    #[test]
    fn an_event_for_an_unchanged_file_does_not_restart_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"x").unwrap();
        let start = Instant::now();
        let mut tracker = StabilityTracker::new(WINDOW);
        tracker.observe(&file, start);
        tracker.observe(&file, start + Duration::from_secs(1));
        assert_eq!(tracker.next_due(), Some(start + WINDOW));
    }

    #[test]
    fn vanished_files_and_folders_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("temp.pdf");
        std::fs::write(&file, b"x").unwrap();
        let start = Instant::now();
        let mut tracker = StabilityTracker::new(WINDOW);
        tracker.observe(&file, start);
        tracker.observe(dir.path(), start);
        tracker.observe(&dir.path().join("never-there.pdf"), start);
        std::fs::remove_file(&file).unwrap();

        assert!(tracker.take_stable(start + WINDOW).is_empty());
        assert!(tracker.is_empty());
    }
}
