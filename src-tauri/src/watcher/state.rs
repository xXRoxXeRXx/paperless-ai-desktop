//! Which Watched Folders the native watcher observes (ported from Lymic's `watcher/state.rs`).

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct WatcherState {
    watcher: RecommendedWatcher,
    watched_paths: HashSet<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum WatchRegistration {
    Registered,
    AlreadyWatched,
    /// The folder is not there (unplugged drive, share offline); it is not watched.
    PathUnavailable,
}

impl WatcherState {
    pub fn new(watcher: RecommendedWatcher) -> Self {
        Self {
            watcher,
            watched_paths: HashSet::new(),
        }
    }

    /// Watches `path` recursively if it is an existing folder.
    pub fn watch_path(&mut self, path: &Path) -> notify::Result<WatchRegistration> {
        self.reconcile_path(path, path.is_dir())
    }

    /// Watches `path` while it is available and stops while it is not.
    pub fn reconcile_path(
        &mut self,
        path: impl AsRef<Path>,
        is_available: bool,
    ) -> notify::Result<WatchRegistration> {
        let path = path.as_ref().to_path_buf();
        if !is_available {
            self.stop_watching(&path)?;
            return Ok(WatchRegistration::PathUnavailable);
        }
        if self.watched_paths.contains(&path) {
            return Ok(WatchRegistration::AlreadyWatched);
        }
        self.watcher.watch(&path, RecursiveMode::Recursive)?;
        self.watched_paths.insert(path);
        Ok(WatchRegistration::Registered)
    }

    pub fn unwatch_path(&mut self, path: &Path) -> notify::Result<()> {
        self.stop_watching(path)
    }

    /// Stops watching every folder. One that cannot be unwatched is given up.
    pub fn unwatch_all(&mut self) {
        for path in std::mem::take(&mut self.watched_paths) {
            let _ = self.watcher.unwatch(&path);
        }
    }

    fn stop_watching(&mut self, path: &Path) -> notify::Result<()> {
        if !self.watched_paths.contains(path) {
            return Ok(());
        }
        if let Err(error) = self.watcher.unwatch(path) {
            if !matches!(&error.kind, notify::ErrorKind::WatchNotFound) {
                return Err(error);
            }
        }
        self.watched_paths.remove(path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watcher::callback::{create_watcher, RescanSignal};
    use std::sync::Arc;
    use tokio::sync::mpsc;

    fn test_watcher() -> WatcherState {
        let (tx, _rx) = mpsc::channel(1);
        WatcherState::new(create_watcher(tx, Arc::new(RescanSignal::default())).unwrap())
    }

    #[test]
    fn registers_an_existing_folder_once_and_again_after_unwatching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let mut watcher = test_watcher();
        assert_eq!(
            watcher.watch_path(path).unwrap(),
            WatchRegistration::Registered
        );
        assert_eq!(
            watcher.watch_path(path).unwrap(),
            WatchRegistration::AlreadyWatched
        );
        watcher.unwatch_path(path).unwrap();
        assert_eq!(
            watcher.watch_path(path).unwrap(),
            WatchRegistration::Registered
        );
    }

    #[test]
    fn a_missing_folder_or_a_file_is_not_watched() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let file = dir.path().join("file.pdf");
        std::fs::write(&file, "x").unwrap();
        let mut watcher = test_watcher();
        for path in [missing, file] {
            assert_eq!(
                watcher.watch_path(&path).unwrap(),
                WatchRegistration::PathUnavailable
            );
            assert!(watcher.unwatch_path(&path).is_ok());
        }
    }

    #[test]
    fn an_unavailable_folder_is_watched_again_when_it_returns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drive");
        std::fs::create_dir(&path).unwrap();
        let mut watcher = test_watcher();
        assert_eq!(
            watcher.reconcile_path(&path, true).unwrap(),
            WatchRegistration::Registered
        );
        assert_eq!(
            watcher.reconcile_path(&path, false).unwrap(),
            WatchRegistration::PathUnavailable
        );
        assert_eq!(
            watcher.reconcile_path(&path, true).unwrap(),
            WatchRegistration::Registered
        );
    }
}
