//! The file watcher: picks up new and changed Local Files while the app runs (ported from Lymic's
//! `src-tauri/src/watcher`, with document types instead of media filters).
//!
//! The pipeline has three stages:
//! 1. [`callback`]: one native `notify` watcher for all Watched Folders (recursive). Create and
//!    modify events go on; delete and rename-away events are ignored (FR-12).
//! 2. [`batch`]: events are collected until 2 seconds pass without a new one.
//! 3. [`stability`]: each admitted file waits until its size and mtime stayed the same for
//!    2 seconds (FR-13), then it is queued: its `local_files` row is recorded as `pending`.
//!
//! Ambiguous events ask the scanner to rescan the Watched Folder they name; an overflow (lost
//! events) rescans every Watched Folder. A folder that appears (created, moved in) is walked and
//! its files go through the stability check like any other.

pub mod batch;
pub mod callback;
pub mod stability;
pub mod state;

use crate::db::{self, folders, local_files};
use crate::file_types;
use crate::watched_folders::exclusions::ExclusionMatcher;
use crate::watched_folders::paths::FolderPath;
use crate::watched_folders::scan_requests::ScanRequests;
use batch::Batch;
use callback::{RescanSignal, WatcherInput};
use sqlx::SqlitePool;
use stability::{StabilityTracker, StableFile};
use state::{WatchRegistration, WatcherState};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use walkdir::WalkDir;

/// Quiet time that ends a batch of events.
pub const DEBOUNCE: Duration = Duration::from_secs(2);
/// How long size and mtime must hold still before a file is queued (FR-13).
pub const STABILITY_WINDOW: Duration = Duration::from_secs(2);
/// Native inputs buffered before the watcher falls back to a full rescan.
const CHANNEL_CAPACITY: usize = 4096;

/// A Local File that is ready to be queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedFile {
    pub watched_folder_id: i64,
    /// `/`-separated, as stored in `local_files`.
    pub relative_path: String,
    pub size: i64,
    /// Unix milliseconds.
    pub mtime: i64,
}

/// Starting and stopping to watch a Watched Folder: the seam the removable drive coordinator and
/// the availability check depend on, so they are tested without a native watcher.
pub trait FolderWatch: Send + Sync {
    fn watch(&self, path: &str) -> Result<(), String>;
    fn unwatch(&self, path: &str) -> Result<(), String>;
}

impl FolderWatch for FolderWatcher {
    fn watch(&self, path: &str) -> Result<(), String> {
        FolderWatcher::watch(self, path)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn unwatch(&self, path: &str) -> Result<(), String> {
        FolderWatcher::unwatch(self, path).map_err(|error| error.to_string())
    }
}

/// Starts and stops watching Watched Folders. Shared as Tauri state.
#[derive(Clone)]
pub struct FolderWatcher {
    state: Arc<Mutex<WatcherState>>,
}

impl FolderWatcher {
    /// Watches the Watched Folder at `path` (as stored) if it is available.
    pub fn watch(&self, path: &str) -> notify::Result<WatchRegistration> {
        self.lock().watch_path(path)
    }

    pub fn unwatch(&self, path: &str) -> notify::Result<()> {
        self.lock().unwatch_path(path)
    }

    /// Watches every Watched Folder; folders already watched stay as they are.
    pub async fn watch_all(&self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        for folder in folders::get_folders(pool).await? {
            if let Err(error) = self.watch(&folder.path) {
                log::warn!("cannot watch '{}': {error}", folder.path);
            }
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WatcherState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Creates the native watcher and the pipeline that records stable files in `local_files`.
/// Nothing is watched until [`FolderWatcher::watch`] is called. Spawn the returned future.
pub fn start(
    pool: SqlitePool,
    scans: ScanRequests,
) -> notify::Result<(FolderWatcher, impl Future<Output = ()> + Send + 'static)> {
    let (queued_tx, queued_rx) = mpsc::unbounded_channel();
    let (watcher, pipeline) = start_with_sink(pool.clone(), scans, queued_tx)?;
    let pipeline = async move {
        tokio::join!(pipeline, record(pool, queued_rx));
    };
    Ok((watcher, pipeline))
}

/// [`start`] without the last stage: stable files are sent to `sink` instead of the database.
pub fn start_with_sink(
    pool: SqlitePool,
    scans: ScanRequests,
    sink: mpsc::UnboundedSender<QueuedFile>,
) -> notify::Result<(FolderWatcher, impl Future<Output = ()> + Send + 'static)> {
    let (input_tx, input_rx) = mpsc::channel(CHANNEL_CAPACITY);
    let rescan = Arc::new(RescanSignal::default());
    let native = callback::create_watcher(input_tx, rescan.clone())?;
    let watcher = FolderWatcher {
        state: Arc::new(Mutex::new(WatcherState::new(native))),
    };
    let (batch_tx, batch_rx) = mpsc::channel(16);
    let pipeline = async move {
        tokio::join!(
            collect_batches(input_rx, rescan, batch_tx),
            settle(pool, scans, batch_rx, sink, STABILITY_WINDOW),
        );
    };
    Ok((watcher, pipeline))
}

async fn collect_batches(
    mut inputs: mpsc::Receiver<WatcherInput>,
    rescan: Arc<RescanSignal>,
    batches: mpsc::Sender<Batch>,
) {
    while let Some(batch) = batch::next_batch(&mut inputs, &rescan, DEBOUNCE).await {
        if batches.send(batch).await.is_err() {
            break;
        }
    }
}

/// Takes batches, waits for their files to become stable and sends them to `sink`.
async fn settle(
    pool: SqlitePool,
    scans: ScanRequests,
    mut batches: mpsc::Receiver<Batch>,
    sink: mpsc::UnboundedSender<QueuedFile>,
    window: Duration,
) {
    let mut tracker = StabilityTracker::new(window);
    loop {
        let due = tracker.next_due();
        tokio::select! {
            batch = batches.recv() => {
                let Some(batch) = batch else { break };
                match KnownFolders::load(&pool).await {
                    Ok(known) => known.apply(&batch, &scans, &mut tracker),
                    Err(error) => log::warn!("watcher cannot read the watched folders: {error}"),
                }
            }
            _ = sleep_until(due), if due.is_some() => {
                let stable = tracker.take_stable(tokio::time::Instant::now());
                if stable.is_empty() {
                    continue;
                }
                // Read again: the folder may have been removed or its patterns changed.
                let Ok(known) = KnownFolders::load(&pool).await else { continue };
                for file in stable {
                    if let Some(queued) = known.queue(&file) {
                        if sink.send(queued).is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

async fn sleep_until(due: Option<tokio::time::Instant>) {
    if let Some(due) = due {
        tokio::time::sleep_until(due).await;
    }
}

/// Records queued files as `pending` Local Files.
async fn record(pool: SqlitePool, mut queued: mpsc::UnboundedReceiver<QueuedFile>) {
    while let Some(file) = queued.recv().await {
        let recorded = local_files::upsert_discovered(
            &pool,
            file.watched_folder_id,
            &file.relative_path,
            file.size,
            file.mtime,
        )
        .await;
        match recorded {
            Ok(_) => log::debug!(
                "watcher: '{}' in Watched Folder {} is pending",
                file.relative_path,
                file.watched_folder_id
            ),
            // Fails only when the folder was removed meanwhile (foreign key) or the database is
            // gone.
            Err(error) => log::warn!("cannot record '{}': {error}", file.relative_path),
        }
    }
}

/// A Watched Folder as the watcher needs it.
struct KnownFolder {
    id: i64,
    root: FolderPath,
    path: PathBuf,
    matcher: ExclusionMatcher,
}

/// The Watched Folders and the Office setting, read once per batch.
struct KnownFolders {
    folders: Vec<KnownFolder>,
    office_enabled: bool,
}

impl KnownFolders {
    async fn load(pool: &SqlitePool) -> Result<Self, sqlx::Error> {
        let folders = folders::get_folders(pool)
            .await?
            .into_iter()
            .filter_map(|folder| {
                Some(KnownFolder {
                    id: folder.id,
                    root: FolderPath::parse(&folder.path)?,
                    path: PathBuf::from(&folder.path),
                    matcher: ExclusionMatcher::new(&folder.exclusion_patterns),
                })
            })
            .collect();
        Ok(KnownFolders {
            folders,
            office_enabled: file_types::office_enabled(pool).await,
        })
    }

    fn apply(&self, batch: &Batch, scans: &ScanRequests, tracker: &mut StabilityTracker) {
        let now = tokio::time::Instant::now();
        if batch.rescan_all {
            for folder in &self.folders {
                scans.request(folder.id);
            }
            return;
        }
        for path in &batch.rescan_paths {
            if let Some((folder, _)) = self.locate(path) {
                scans.request(folder.id);
            }
        }
        for path in &batch.created {
            if path.is_dir() {
                self.observe_folder(path, tracker, now);
            }
        }
        for path in batch.created.iter().chain(&batch.changed) {
            if let Some((folder, relative)) = self.locate(path) {
                if self.admits(folder, &relative, path) {
                    tracker.observe(path, now);
                }
            }
        }
    }

    /// A folder appeared: its admitted files wait for stability like single files.
    fn observe_folder(
        &self,
        dir: &Path,
        tracker: &mut StabilityTracker,
        now: tokio::time::Instant,
    ) {
        let Some((folder, relative)) = self.locate(dir) else {
            return;
        };
        if folder.matcher.is_excluded(&relative) || hidden_along(&folder.path, &relative) {
            return;
        }
        let entries = WalkDir::new(dir)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0
                    || (self
                        .locate(entry.path())
                        .is_some_and(|(_, relative)| !folder.matcher.is_excluded(&relative))
                        && !entry
                            .metadata()
                            .is_ok_and(|metadata| file_types::has_hidden_attribute(&metadata)))
            });
        for entry in entries.flatten() {
            if entry.file_type().is_file()
                && file_types::is_supported(entry.path(), self.office_enabled)
            {
                tracker.observe(entry.path(), now);
            }
        }
    }

    /// The stable file as a queue entry, if it still belongs to a Watched Folder and is admitted.
    fn queue(&self, file: &StableFile) -> Option<QueuedFile> {
        let (folder, relative) = self.locate(&file.path)?;
        self.admits(folder, &relative, &file.path)
            .then(|| QueuedFile {
                watched_folder_id: folder.id,
                relative_path: relative,
                size: i64::try_from(file.size).unwrap_or(i64::MAX),
                mtime: file.mtime.map(db::to_ms).unwrap_or_default(),
            })
    }

    /// The Watched Folder holding `path` and the path inside it (never the folder itself).
    fn locate(&self, path: &Path) -> Option<(&KnownFolder, String)> {
        let parsed = FolderPath::parse(path.to_str()?)?;
        self.folders.iter().find_map(|folder| {
            parsed
                .relative_to(&folder.root)
                .filter(|relative| !relative.is_empty())
                .map(|relative| (folder, relative))
        })
    }

    /// Whether the file at `path` is a Local File: supported type, not excluded, not hidden.
    fn admits(&self, folder: &KnownFolder, relative: &str, path: &Path) -> bool {
        file_types::is_supported(path, self.office_enabled)
            && !folder.matcher.is_excluded(relative)
            && !hidden_along(&folder.path, relative)
    }
}

/// Whether the entry at `relative` inside `root`, or a folder on the way to it, carries the
/// hidden attribute (Windows; names with a leading dot are covered by the matcher).
fn hidden_along(root: &Path, relative: &str) -> bool {
    let mut path = root.to_path_buf();
    relative.split('/').any(|part| {
        path.push(part);
        std::fs::metadata(&path).is_ok_and(|metadata| file_types::has_hidden_attribute(&metadata))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;
    use std::io::Write;
    use std::time::Instant;

    /// A Watched Folder on disk, in the database and watched.
    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        pool: SqlitePool,
        folder_id: i64,
        scans: ScanRequests,
        queued: mpsc::UnboundedReceiver<QueuedFile>,
        _watcher: FolderWatcher,
    }

    impl Fixture {
        async fn new(patterns: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            // Stored as add_watched_folder stores it: canonical, without `\\?\`.
            let canonical = std::fs::canonicalize(dir.path()).unwrap();
            let stored = FolderPath::parse(canonical.to_str().unwrap())
                .unwrap()
                .to_string();
            let pool = test_pool().await;
            let folder_id = folders::add_folder(&pool, &stored, None).await.unwrap();
            let patterns: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
            folders::update_exclusion_patterns(&pool, folder_id, &patterns)
                .await
                .unwrap();
            let scans = ScanRequests::default();
            let (sink, queued) = mpsc::unbounded_channel();
            let (watcher, pipeline) = start_with_sink(pool.clone(), scans.clone(), sink).unwrap();
            tokio::spawn(pipeline);
            assert_eq!(
                watcher.watch(&stored).unwrap(),
                WatchRegistration::Registered
            );
            Fixture {
                _dir: dir,
                root: PathBuf::from(stored),
                pool,
                folder_id,
                scans,
                queued,
                _watcher: watcher,
            }
        }

        /// Everything queued within `wait`.
        async fn queued_within(&mut self, wait: Duration) -> Vec<(QueuedFile, Instant)> {
            let deadline = tokio::time::Instant::now() + wait;
            let mut queued = Vec::new();
            while let Ok(Some(file)) = tokio::time::timeout_at(deadline, self.queued.recv()).await {
                queued.push((file, Instant::now()));
            }
            queued
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_written_in_chunks_over_three_seconds_is_queued_once_after_writing_ends() {
        let mut fixture = Fixture::new(&[]).await;
        let path = fixture.root.join("scan.pdf");
        let mut file = std::fs::File::create(&path).unwrap();
        for _ in 0..7 {
            file.write_all(&[b'x'; 1024]).unwrap();
            file.flush().unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        file.write_all(b"end").unwrap();
        drop(file);
        let written = Instant::now();

        let queued = fixture.queued_within(Duration::from_secs(10)).await;

        assert_eq!(queued.len(), 1, "queued {queued:?}");
        let (file, at) = &queued[0];
        assert!(*at >= written + STABILITY_WINDOW, "queued too early");
        assert_eq!(file.relative_path, "scan.pdf");
        assert_eq!(file.watched_folder_id, fixture.folder_id);
        assert_eq!(file.size, 7 * 1024 + 3);
        let on_disk = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(file.mtime, db::to_ms(on_disk));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unsupported_excluded_and_deleted_files_are_not_queued() {
        let mut fixture = Fixture::new(&["Private"]).await;
        std::fs::write(fixture.root.join("movie.mp4"), b"x").unwrap();
        std::fs::create_dir(fixture.root.join("Private")).unwrap();
        std::fs::write(fixture.root.join("Private").join("secret.pdf"), b"x").unwrap();
        std::fs::write(fixture.root.join("download.pdf.part"), b"x").unwrap();
        std::fs::write(fixture.root.join("short-lived.pdf"), b"x").unwrap();
        std::fs::remove_file(fixture.root.join("short-lived.pdf")).unwrap();
        std::fs::write(fixture.root.join("keep.txt"), b"x").unwrap();

        let queued = fixture.queued_within(Duration::from_secs(7)).await;

        let paths: Vec<&str> = queued
            .iter()
            .map(|(file, _)| file.relative_path.as_str())
            .collect();
        assert_eq!(paths, vec!["keep.txt"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn files_in_a_folder_that_appears_are_queued() {
        let mut fixture = Fixture::new(&[]).await;
        let outside = tempfile::tempdir().unwrap();
        let incoming = outside.path().join("2024");
        std::fs::create_dir_all(incoming.join("Tax")).unwrap();
        std::fs::write(incoming.join("Tax").join("receipt.pdf"), b"x").unwrap();
        std::fs::write(incoming.join("notes.md"), b"x").unwrap();
        // Moved in at once: the files inside cause no events of their own.
        std::fs::rename(&incoming, fixture.root.join("2024")).unwrap();

        let queued = fixture.queued_within(Duration::from_secs(7)).await;

        let mut paths: Vec<&str> = queued
            .iter()
            .map(|(file, _)| file.relative_path.as_str())
            .collect();
        paths.sort();
        assert_eq!(paths, vec!["2024/Tax/receipt.pdf", "2024/notes.md"]);
    }

    #[tokio::test]
    async fn ambiguous_events_and_overflows_ask_for_rescans() {
        let fixture = Fixture::new(&[]).await;
        let known = KnownFolders::load(&fixture.pool).await.unwrap();
        let mut tracker = StabilityTracker::new(STABILITY_WINDOW);

        let ambiguous = Batch {
            rescan_paths: [fixture.root.join("x"), PathBuf::from("/elsewhere/y")].into(),
            ..Batch::default()
        };
        known.apply(&ambiguous, &fixture.scans, &mut tracker);
        assert_eq!(fixture.scans.take(), vec![fixture.folder_id]);

        let overflow = Batch {
            rescan_all: true,
            ..Batch::default()
        };
        known.apply(&overflow, &fixture.scans, &mut tracker);
        assert_eq!(fixture.scans.take(), vec![fixture.folder_id]);
        assert!(tracker.is_empty());
    }

    #[tokio::test]
    async fn queued_files_are_recorded_as_pending() {
        let pool = test_pool().await;
        let folder_id = folders::add_folder(&pool, "/scans", None).await.unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(QueuedFile {
            watched_folder_id: folder_id,
            relative_path: "a.pdf".into(),
            size: 3,
            mtime: 1_000,
        })
        .unwrap();
        // Removed folder: the row cannot be recorded, and that is not an error for the others.
        tx.send(QueuedFile {
            watched_folder_id: folder_id + 1,
            relative_path: "b.pdf".into(),
            size: 3,
            mtime: 1_000,
        })
        .unwrap();
        drop(tx);

        record(pool.clone(), rx).await;

        let rows = local_files::list_for_folder(&pool, folder_id)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, local_files::LocalFileState::Pending);
        assert_eq!((rows[0].size, rows[0].mtime), (3, 1_000));
    }
}
