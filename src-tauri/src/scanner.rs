//! The scan of a Watched Folder: finds every Local File on disk and brings `local_files` up to
//! date with it.
//!
//! - A new file gets a `pending` row; a file whose size or mtime changed goes back to `pending`
//!   with its hash cleared ([`local_files::upsert_discovered_on`]).
//! - A row whose file is gone (deleted, now excluded, or no longer a supported type) is forgotten
//!   locally. Its Document on the Instance stays (FR-12).
//! - Nothing on disk is ever written: the scan only reads directory listings and metadata.
//!
//! A folder that cannot be read at all (unplugged drive, network share offline) is left alone:
//! its rows stay, so nothing is forgotten because a drive is missing. A sub-folder that cannot be
//! read keeps the rows below it for the same reason.
//!
//! Scans run at start (when signed in) and whenever [`ScanRequests`] names a folder: after it was
//! added and after its Exclusion Patterns changed.

use crate::db::folders::{self, WatchedFolder};
use crate::db::local_files;
use crate::file_types::{self, FileTypes};
use crate::watched_folders::admission::{relative_path, Admission};
use crate::watched_folders::availability::ChangeListener;
use crate::watched_folders::cancel::{CancelToken, FolderCancellations};
use crate::watched_folders::exclusions::ExclusionMatcher;
use crate::watched_folders::scan_requests::ScanRequests;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Files recorded per transaction.
const BATCH: usize = 500;

/// What one scan changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Local Files found on disk.
    pub found: usize,
    /// Local Files that are new or changed since the last scan.
    pub changed: usize,
    /// Rows forgotten because their file is no longer a Local File on disk.
    pub forgotten: u64,
    /// Sub-folders (relative, `/`-separated) that could not be read; their rows were kept.
    pub unreadable: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The Watched Folder itself cannot be read. Its rows are left as they are.
    #[error("watched folder '{path}' cannot be read: {message}")]
    FolderUnavailable { path: String, message: String },
    /// The Watched Folder was removed while it was scanned.
    #[error("the scan was cancelled")]
    Cancelled,
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

/// A Local File as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FoundFile {
    relative_path: String,
    size: i64,
    mtime: i64,
}

#[derive(Debug, Default)]
struct Walk {
    files: Vec<FoundFile>,
    unreadable: Vec<String>,
}

/// Scans one Watched Folder and updates its `local_files` rows.
pub async fn scan_folder(
    pool: &SqlitePool,
    folder: &WatchedFolder,
    types: FileTypes,
    cancel: &CancelToken,
) -> Result<ScanReport, ScanError> {
    let root = PathBuf::from(&folder.path);
    let matcher = ExclusionMatcher::new(&folder.exclusion_patterns);
    let walk_cancel = cancel.clone();
    let walk =
        tokio::task::spawn_blocking(move || walk_folder(&root, &matcher, types, &walk_cancel))
            .await
            .map_err(|error| ScanError::FolderUnavailable {
                path: folder.path.clone(),
                message: error.to_string(),
            })??;

    let started = crate::db::now_ms();
    let mut changed = 0;
    for batch in walk.files.chunks(BATCH) {
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let mut tx = pool.begin().await?;
        for file in batch {
            let recorded = local_files::upsert_discovered_on(
                &mut tx,
                folder.id,
                &file.relative_path,
                file.size,
                file.mtime,
            )
            .await;
            match recorded {
                // A known, unchanged file keeps its row as it was.
                Ok(row) => changed += usize::from(row.updated_at >= started),
                // The folder row went away (foreign key) because the folder was removed.
                Err(_) if cancel.is_cancelled() => return Err(ScanError::Cancelled),
                Err(error) => return Err(error.into()),
            }
        }
        tx.commit().await?;
    }

    if cancel.is_cancelled() {
        return Err(ScanError::Cancelled);
    }
    let found: HashSet<&str> = walk
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    let gone: Vec<i64> = local_files::list_for_folder(pool, folder.id)
        .await?
        .into_iter()
        .filter(|row| {
            !found.contains(row.relative_path.as_str())
                && !below_any(&row.relative_path, &walk.unreadable)
        })
        .map(|row| row.id)
        .collect();
    let forgotten = local_files::delete_many(pool, &gone).await?;
    log::info!(
        "scan of '{}': {} Local Files found, {forgotten} forgotten, {} unreadable",
        folder.path,
        walk.files.len(),
        walk.unreadable.len()
    );
    for unreadable in &walk.unreadable {
        log::warn!("scan of '{}': cannot read '{unreadable}'", folder.path);
    }

    Ok(ScanReport {
        found: walk.files.len(),
        changed,
        forgotten,
        unreadable: walk.unreadable,
    })
}

/// Scans the Watched Folder with `folder_id`, if it still exists. Returns `None` for a folder
/// that is gone.
pub async fn scan_folder_by_id(
    pool: &SqlitePool,
    cancellations: &FolderCancellations,
    folder_id: i64,
) -> Result<Option<ScanReport>, ScanError> {
    // Take the token first: a removal after this point cancels the scan.
    let cancel = cancellations.token(folder_id);
    let Some(folder) = folders::get_folder(pool, folder_id).await? else {
        return Ok(None);
    };
    let types = file_types::current(pool).await;
    scan_folder(pool, &folder, types, &cancel).await.map(Some)
}

/// Asks for a scan of every Watched Folder (at start, when signed in).
pub async fn request_all(pool: &SqlitePool, scans: &ScanRequests) -> Result<(), sqlx::Error> {
    for folder in folders::get_folders(pool).await? {
        scans.request(folder.id);
    }
    Ok(())
}

/// Runs until its Account stops: scans each folder [`ScanRequests`] names, one at a time.
/// Requests that arrive during a scan are merged and served afterwards. `on_change` is called after a
/// scan that forgot Local Files or found changed ones: Failed Synchronizations may be among them, and
/// no run of the queue has to follow that would tell.
pub async fn run(
    pool: SqlitePool,
    scans: ScanRequests,
    cancellations: FolderCancellations,
    on_change: ChangeListener,
) {
    loop {
        scans.wait().await;
        for folder_id in scans.take() {
            match scan_folder_by_id(&pool, &cancellations, folder_id).await {
                Ok(Some(report)) if report.forgotten > 0 || report.changed > 0 => on_change(),
                Ok(_) | Err(ScanError::Cancelled) => {}
                Err(error) => log::warn!("scan of watched folder {folder_id} failed: {error}"),
            }
        }
    }
}

/// Whether `relative_path` is one of `folders` or lies below one of them.
fn below_any(relative_path: &str, folders: &[String]) -> bool {
    folders.iter().any(|folder| {
        folder.is_empty()
            || relative_path == folder
            || relative_path
                .strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Walks `root` recursively and collects the Local Files the [`Admission`] rule admits. Excluded
/// and hidden folders are not entered. Symbolic links are not followed.
fn walk_folder(
    root: &Path,
    matcher: &ExclusionMatcher,
    types: FileTypes,
    cancel: &CancelToken,
) -> Result<Walk, ScanError> {
    let unavailable = |message: String| ScanError::FolderUnavailable {
        path: root.display().to_string(),
        message,
    };
    match std::fs::metadata(root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(unavailable("not a folder".to_owned())),
        Err(error) => return Err(unavailable(error.to_string())),
    }

    let mut walk = Walk::default();
    let admission = Admission::new(root, matcher, types);
    let entries = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(admission.walk_filter(root, ""));
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                if error.depth() == 0 {
                    return Err(unavailable(error.to_string()));
                }
                if let Some(relative) = error.path().and_then(|path| relative_path(root, path)) {
                    walk.unreadable.push(relative);
                }
                continue;
            }
        };
        if !admission.is_walked_local_file(&entry) {
            continue;
        }
        let Some(relative) = relative_path(root, entry.path()) else {
            continue;
        };
        match entry.metadata() {
            Ok(metadata) => walk.files.push(FoundFile {
                relative_path: relative,
                size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
                mtime: metadata
                    .modified()
                    .map(crate::db::to_ms)
                    .unwrap_or_default(),
            }),
            // Gone or locked between listing and reading: keep the row, look again next time.
            Err(_) => walk.unreadable.push(relative),
        }
    }
    Ok(walk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::local_files::{LocalFile, LocalFileState};
    use crate::db::test_pool;
    use std::fs;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    const OFF: FileTypes = FileTypes::PaperlessAi { office: false };

    /// A Watched Folder on disk with its row in a fresh database.
    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        folder: WatchedFolder,
    }

    impl Fixture {
        async fn new() -> Self {
            Self::with_patterns(&[]).await
        }

        async fn with_patterns(patterns: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let pool = test_pool().await;
            let path = dir.path().display().to_string();
            let id = folders::add_folder(&pool, &path, None).await.unwrap();
            let patterns: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
            folders::update_exclusion_patterns(&pool, id, &patterns)
                .await
                .unwrap();
            let folder = folders::get_folder(&pool, id).await.unwrap().unwrap();
            Fixture { dir, pool, folder }
        }

        fn write(&self, relative: &str, content: &[u8]) {
            let path = self.dir.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        async fn scan(&self) -> ScanReport {
            self.scan_with_office(false).await
        }

        async fn scan_with_office(&self, office: bool) -> ScanReport {
            self.scan_with(FileTypes::PaperlessAi { office }).await
        }

        async fn scan_with(&self, types: FileTypes) -> ScanReport {
            scan_folder(&self.pool, &self.folder, types, &CancelToken::default())
                .await
                .unwrap()
        }

        async fn rows(&self) -> Vec<LocalFile> {
            local_files::list_for_folder(&self.pool, self.folder.id)
                .await
                .unwrap()
        }

        async fn paths(&self) -> Vec<String> {
            self.rows()
                .await
                .into_iter()
                .map(|row| row.relative_path)
                .collect()
        }

        async fn row(&self, relative: &str) -> LocalFile {
            local_files::get_by_path(&self.pool, self.folder.id, relative)
                .await
                .unwrap()
                .unwrap()
        }
    }

    /// Every entry under `dir` with its bytes and mtime, to show the scan changed nothing.
    /// Folders are compared by name only: NTFS updates their mtime lazily after a write.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
        let mut files: Vec<_> = WalkDir::new(dir)
            .into_iter()
            .map(Result::unwrap)
            .map(|entry| {
                let path = entry.path().to_owned();
                let metadata = entry.metadata().unwrap();
                if metadata.is_file() {
                    (
                        path,
                        fs::read(entry.path()).unwrap(),
                        metadata.modified().unwrap(),
                    )
                } else {
                    (path, Vec::new(), SystemTime::UNIX_EPOCH)
                }
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    }

    #[tokio::test]
    async fn finds_supported_files_recursively_as_pending() {
        let fixture = Fixture::new().await;
        fixture.write("invoice.pdf", b"one");
        fixture.write("2024/Tax/receipt.JPG", b"two");
        fixture.write("2024/notes.md", b"three");
        fixture.write("2024/movie.mp4", b"not a document");
        fixture.write("letter.docx", b"office");
        fixture.write("README", b"no extension");

        let report = fixture.scan().await;

        assert_eq!(report.found, 3);
        assert_eq!(
            fixture.paths().await,
            vec!["2024/Tax/receipt.JPG", "2024/notes.md", "invoice.pdf"]
        );
        let invoice = fixture.row("invoice.pdf").await;
        assert_eq!(invoice.state, LocalFileState::Pending);
        assert_eq!(invoice.size, 3);
        assert_eq!(invoice.sha256, None);
        let on_disk = fs::metadata(fixture.dir.path().join("invoice.pdf"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(invoice.mtime, crate::db::to_ms(on_disk));
    }

    #[tokio::test]
    async fn office_files_count_only_when_the_instance_accepts_them() {
        let fixture = Fixture::new().await;
        fixture.write("letter.docx", b"office");
        fixture.write("scan.pdf", b"pdf");

        fixture.scan_with_office(true).await;
        assert_eq!(fixture.paths().await, vec!["letter.docx", "scan.pdf"]);

        fixture.scan_with_office(false).await;
        assert_eq!(fixture.paths().await, vec!["scan.pdf"]);
    }

    #[tokio::test]
    async fn paperless_ngx_takes_office_files_and_mails_only_with_tika() {
        let fixture = Fixture::new().await;
        fixture.write("letter.docx", b"office");
        fixture.write("mail.eml", b"mail");
        fixture.write("page.html", b"html");
        fixture.write("photo.heic", b"heic");
        fixture.write("scan.pdf", b"pdf");

        fixture
            .scan_with(FileTypes::PaperlessNgx { tika: true })
            .await;
        assert_eq!(
            fixture.paths().await,
            vec!["letter.docx", "mail.eml", "photo.heic", "scan.pdf"]
        );

        // Switched off: the rescan forgets them locally (nothing changes on the Instance).
        fixture
            .scan_with(FileTypes::PaperlessNgx { tika: false })
            .await;
        assert_eq!(fixture.paths().await, vec!["photo.heic", "scan.pdf"]);
    }

    #[tokio::test]
    async fn exclusion_patterns_and_built_in_names_are_skipped() {
        let fixture = Fixture::with_patterns(&["**/tmp/**", "*.draft.pdf", "Private"]).await;
        fixture.write("keep.pdf", b"x");
        fixture.write("a/tmp/skip.pdf", b"x");
        fixture.write("offer.draft.pdf", b"x");
        fixture.write("Private/secret.pdf", b"x");
        fixture.write("a/Private/deep.pdf", b"x");
        fixture.write(".hidden/inside.pdf", b"x");
        fixture.write(".dotfile.pdf", b"x");
        fixture.write("~$lock.pdf", b"x");
        fixture.write("download.pdf.part", b"x");
        fixture.write("a/kept.png", b"x");

        fixture.scan().await;

        assert_eq!(fixture.paths().await, vec!["a/kept.png", "keep.pdf"]);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn folders_and_files_with_the_hidden_attribute_are_skipped() {
        let fixture = Fixture::new().await;
        fixture.write("visible.pdf", b"x");
        fixture.write("secret.pdf", b"x");
        fixture.write("Hidden/inside.pdf", b"x");
        for name in ["secret.pdf", "Hidden"] {
            let status = std::process::Command::new("attrib")
                .arg("+h")
                .arg(fixture.dir.path().join(name))
                .status()
                .unwrap();
            assert!(status.success());
        }

        fixture.scan().await;

        assert_eq!(fixture.paths().await, vec!["visible.pdf"]);
    }

    #[tokio::test]
    async fn a_second_scan_keeps_unchanged_files_and_resets_changed_ones() {
        let fixture = Fixture::new().await;
        fixture.write("same.pdf", b"same");
        fixture.write("grows.pdf", b"short");
        fixture.write("touched.pdf", b"touch");
        fixture.scan().await;
        for name in ["same.pdf", "grows.pdf", "touched.pdf"] {
            let row = fixture.row(name).await;
            local_files::set_sha256(&fixture.pool, row.id, "hash")
                .await
                .unwrap();
            local_files::mark_synchronized(&fixture.pool, row.id, Some(row.id), "hash")
                .await
                .unwrap();
        }

        fixture.write("grows.pdf", b"much longer now");
        let touched = fs::File::options()
            .write(true)
            .open(fixture.dir.path().join("touched.pdf"))
            .unwrap();
        touched
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        drop(touched);
        fixture.scan().await;

        let same = fixture.row("same.pdf").await;
        assert_eq!(same.state, LocalFileState::Synchronized);
        assert_eq!(same.sha256.as_deref(), Some("hash"));
        for name in ["grows.pdf", "touched.pdf"] {
            let changed = fixture.row(name).await;
            assert_eq!(changed.state, LocalFileState::Pending, "{name}");
            assert_eq!(changed.sha256, None, "{name}");
            // The link stays, so the change can become a Document Version.
            assert_eq!(changed.linked_document_id, Some(changed.id), "{name}");
        }
        assert_eq!(fixture.row("grows.pdf").await.size, 15);
    }

    #[tokio::test]
    async fn rows_of_deleted_files_are_forgotten_locally() {
        let fixture = Fixture::new().await;
        fixture.write("keep.pdf", b"x");
        fixture.write("old/gone.pdf", b"x");
        fixture.scan().await;

        fs::remove_dir_all(fixture.dir.path().join("old")).unwrap();
        let report = fixture.scan().await;

        assert_eq!(report.forgotten, 1);
        assert_eq!(fixture.paths().await, vec!["keep.pdf"]);
    }

    #[tokio::test]
    async fn an_unavailable_folder_keeps_its_rows() {
        let fixture = Fixture::new().await;
        fixture.write("a.pdf", b"x");
        fixture.scan().await;
        let mut missing = fixture.folder.clone();
        missing.path = fixture.dir.path().join("unplugged").display().to_string();
        local_files::upsert_discovered(&fixture.pool, missing.id, "b.pdf", 1, 1)
            .await
            .unwrap();

        let result = scan_folder(&fixture.pool, &missing, OFF, &CancelToken::default()).await;

        assert!(matches!(result, Err(ScanError::FolderUnavailable { .. })));
        assert_eq!(fixture.paths().await, vec!["a.pdf", "b.pdf"]);
    }

    #[tokio::test]
    async fn the_scan_never_changes_the_files_on_disk() {
        let fixture = Fixture::with_patterns(&["skip"]).await;
        fixture.write("a.pdf", b"pdf");
        fixture.write("skip/b.pdf", b"pdf");
        fixture.write("c/d.txt", b"txt");
        fixture.write("e.mp4", b"video");
        let before = snapshot(fixture.dir.path());

        fixture.scan().await;
        fs::remove_file(fixture.dir.path().join("a.pdf")).unwrap();
        fixture.scan().await;

        let mut expected = before;
        expected.retain(|(path, _, _)| !path.ends_with("a.pdf"));
        let after = snapshot(fixture.dir.path());
        assert_eq!(after, expected);
    }

    #[tokio::test]
    async fn a_cancelled_scan_records_nothing() {
        let fixture = Fixture::new().await;
        fixture.write("a.pdf", b"x");
        let cancellations = FolderCancellations::default();
        let token = cancellations.token(fixture.folder.id);
        cancellations.cancel(fixture.folder.id);

        let result = scan_folder(&fixture.pool, &fixture.folder, OFF, &token).await;

        assert!(matches!(result, Err(ScanError::Cancelled)));
        assert!(fixture.rows().await.is_empty());
    }

    #[tokio::test]
    async fn the_runner_scans_requested_folders() {
        let fixture = Fixture::new().await;
        fixture.write("a.pdf", b"x");
        let scans = ScanRequests::default();
        let (changes, mut changed) = tokio::sync::mpsc::unbounded_channel();
        let runner = tokio::spawn(run(
            fixture.pool.clone(),
            scans.clone(),
            FolderCancellations::default(),
            Arc::new(move || changes.send(()).unwrap()),
        ));

        request_all(&fixture.pool, &scans).await.unwrap();
        let next_change = Duration::from_secs(5);
        tokio::time::timeout(next_change, changed.recv())
            .await
            .expect("a new file is reported");
        assert_eq!(fixture.paths().await, vec!["a.pdf"]);

        // Later than the row's `updated_at`, so the next scan sees it as unchanged.
        tokio::time::sleep(Duration::from_millis(20)).await;
        request_all(&fixture.pool, &scans).await.unwrap();
        let unchanged = tokio::time::timeout(Duration::from_millis(500), changed.recv()).await;
        assert!(unchanged.is_err(), "nothing changed");

        fs::remove_file(fixture.dir.path().join("a.pdf")).unwrap();
        request_all(&fixture.pool, &scans).await.unwrap();
        tokio::time::timeout(next_change, changed.recv())
            .await
            .expect("a forgotten file is reported");
        assert!(fixture.rows().await.is_empty());
        runner.abort();
    }

    #[tokio::test]
    async fn a_removed_folder_is_not_scanned() {
        let fixture = Fixture::new().await;
        fixture.write("a.pdf", b"x");
        folders::remove_folder(&fixture.pool, fixture.folder.id)
            .await
            .unwrap();

        let report = scan_folder_by_id(
            &fixture.pool,
            &FolderCancellations::default(),
            fixture.folder.id,
        )
        .await
        .unwrap();

        assert_eq!(report, None);
    }

    #[test]
    fn below_any_matches_folders_and_their_contents_only() {
        let unreadable = vec!["Locked".to_owned()];
        assert!(below_any("Locked", &unreadable));
        assert!(below_any("Locked/a.pdf", &unreadable));
        assert!(!below_any("LockedOut/a.pdf", &unreadable));
        assert!(!below_any("a.pdf", &unreadable));
    }
}
