//! Whether each Watched Folder can be reached right now.
//!
//! A Watched Folder whose path does not exist (unplugged drive, network share offline, folder
//! renamed away) is "Not available": it is not watched and not scanned, its Local Files keep their
//! state, and no Failed Synchronization is created for it. Every 30 seconds each folder is checked
//! again; one that comes back is watched and scanned again.

use crate::db::folders;
use crate::watched_folders::scan_requests::ScanRequests;
use crate::watcher::FolderWatch;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often every Watched Folder is checked again.
pub const RECHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Called when a Watched Folder changed in a way the main window shows (availability, path).
pub type ChangeListener = Arc<dyn Fn() + Send + Sync>;

/// The Watched Folders that are not available, shared as Tauri state. A folder counts as
/// available until a check finds it missing.
#[derive(Debug, Clone, Default)]
pub struct FolderAvailability {
    unavailable: Arc<Mutex<HashSet<i64>>>,
}

impl FolderAvailability {
    pub fn is_available(&self, folder_id: i64) -> bool {
        !self.lock().contains(&folder_id)
    }

    /// Records the folder's availability; returns whether it changed.
    pub fn mark(&self, folder_id: i64, available: bool) -> bool {
        let mut unavailable = self.lock();
        if available {
            unavailable.remove(&folder_id)
        } else {
            unavailable.insert(folder_id)
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<i64>> {
        self.unavailable
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Checks every Watched Folder and reconciles the watcher: a folder that went missing is no
/// longer watched, one that came back is watched and scanned. Returns whether any folder changed.
pub async fn check_all(
    pool: &SqlitePool,
    availability: &FolderAvailability,
    watcher: &dyn FolderWatch,
    scans: &ScanRequests,
) -> Result<bool, sqlx::Error> {
    let mut changed = false;
    for folder in folders::get_folders(pool).await? {
        let path = folder.path.clone();
        // A share that is offline can take a while to answer; do not block the runtime.
        let available = tokio::task::spawn_blocking(move || Path::new(&path).is_dir())
            .await
            .unwrap_or(false);
        if !availability.mark(folder.id, available) {
            continue;
        }
        changed = true;
        if available {
            scans.request(folder.id);
        }
        let Some(path) = folder.folder_path() else {
            continue;
        };
        if available {
            if let Err(error) = watcher.watch(&path) {
                log::warn!("cannot watch '{path}': {error}");
            }
        } else if let Err(error) = watcher.unwatch(&path) {
            log::warn!("cannot stop watching '{path}': {error}");
        }
    }
    Ok(changed)
}

/// Runs until its Account stops: checks at once, then every [`RECHECK_INTERVAL`].
pub async fn run(
    pool: SqlitePool,
    availability: FolderAvailability,
    watcher: Arc<dyn FolderWatch>,
    scans: ScanRequests,
    on_change: ChangeListener,
) {
    run_every(
        RECHECK_INTERVAL,
        pool,
        availability,
        watcher,
        scans,
        on_change,
    )
    .await;
}

async fn run_every(
    period: Duration,
    pool: SqlitePool,
    availability: FolderAvailability,
    watcher: Arc<dyn FolderWatch>,
    scans: ScanRequests,
    on_change: ChangeListener,
) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        match check_all(&pool, &availability, watcher.as_ref(), &scans).await {
            Ok(true) => on_change(),
            Ok(false) => {}
            Err(error) => log::warn!("cannot check the watched folders: {error}"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::test_pool;
    use crate::watched_folders::paths::FolderPath;

    /// Records watch and unwatch calls instead of watching.
    #[derive(Debug, Default, Clone)]
    pub(crate) struct RecordingWatch {
        pub watched: Arc<Mutex<Vec<String>>>,
        pub unwatched: Arc<Mutex<Vec<String>>>,
        pub unwatch_error: Arc<Mutex<Option<String>>>,
    }

    impl FolderWatch for RecordingWatch {
        fn watch(&self, path: &FolderPath) -> Result<(), String> {
            self.watched.lock().unwrap().push(path.to_string());
            Ok(())
        }

        fn unwatch(&self, path: &FolderPath) -> Result<(), String> {
            if let Some(error) = self.unwatch_error.lock().unwrap().clone() {
                return Err(error);
            }
            self.unwatched.lock().unwrap().push(path.to_string());
            Ok(())
        }
    }

    #[test]
    fn folders_are_available_until_marked_otherwise() {
        let availability = FolderAvailability::default();
        assert!(availability.is_available(1));
        assert!(availability.mark(1, false));
        assert!(!availability.mark(1, false));
        assert!(!availability.is_available(1));
        assert!(availability.is_available(2));
        assert!(availability.mark(1, true));
        assert!(availability.is_available(1));
    }

    #[tokio::test]
    async fn a_missing_folder_is_unwatched_and_a_returning_one_watched_and_scanned() {
        let dir = tempfile::tempdir().unwrap();
        let drive = dir.path().join("USB");
        std::fs::create_dir(&drive).unwrap();
        let drive_path = drive.display().to_string();
        let pool = test_pool().await;
        let id = folders::add_folder(&pool, &drive_path, None).await.unwrap();
        let availability = FolderAvailability::default();
        let watch = RecordingWatch::default();
        let scans = ScanRequests::default();

        // Present: nothing changes.
        assert!(!check_all(&pool, &availability, &watch, &scans)
            .await
            .unwrap());

        std::fs::remove_dir(&drive).unwrap();
        assert!(check_all(&pool, &availability, &watch, &scans)
            .await
            .unwrap());
        assert!(!availability.is_available(id));
        assert_eq!(*watch.unwatched.lock().unwrap(), vec![drive_path.clone()]);
        assert!(scans.take().is_empty());
        // Still missing on the next check: no further change.
        assert!(!check_all(&pool, &availability, &watch, &scans)
            .await
            .unwrap());

        std::fs::create_dir(&drive).unwrap();
        assert!(check_all(&pool, &availability, &watch, &scans)
            .await
            .unwrap());
        assert!(availability.is_available(id));
        assert_eq!(*watch.watched.lock().unwrap(), vec![drive_path]);
        assert_eq!(scans.take(), vec![id]);
    }

    #[test]
    fn the_recheck_interval_is_thirty_seconds() {
        assert_eq!(RECHECK_INTERVAL, Duration::from_secs(30));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn folders_are_checked_at_once_and_then_once_per_period() {
        let period = Duration::from_millis(600);
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing").display().to_string();
        let pool = test_pool().await;
        let id = folders::add_folder(&pool, &missing, None).await.unwrap();
        let availability = FolderAvailability::default();
        let changes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = changes.clone();
        let started = std::time::Instant::now();
        let task = tokio::spawn(run_every(
            period,
            pool,
            availability.clone(),
            Arc::new(RecordingWatch::default()),
            ScanRequests::default(),
            Arc::new(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
        ));

        // The first check runs at once. It marks the folder before it reports the change.
        let reported = || changes.load(std::sync::atomic::Ordering::SeqCst);
        wait_until(|| reported() == 1).await;
        assert!(started.elapsed() < period, "first check waited a period");
        assert!(!availability.is_available(id));

        std::fs::create_dir(dir.path().join("missing")).unwrap();
        let created = std::time::Instant::now();
        wait_until(|| reported() == 2).await;
        assert!(availability.is_available(id));
        // Found again by the next periodic check, not before it was due.
        assert!(
            started.elapsed() >= period,
            "checked before the period passed"
        );
        assert!(created.elapsed() <= period + Duration::from_millis(500));
        task.abort();
    }

    /// Polls `done` for up to 5 seconds.
    async fn wait_until(done: impl Fn() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not reached");
    }
}
