//! Sent Files: files the user sends to one Account from the file manager, without a Watched Folder.
//!
//! - The entry in the file manager starts the app with [`SEND_ARGUMENT`] and the paths. A copy that is
//!   running already gets them from the second start. On macOS the Finder hands them to the running
//!   app instead (`finder_service.rs`). They wait in [`FilesToSend`] until the window
//!   takes them, because the user may have to choose the Account.
//! - [`send`] queues each file as a row of `local_files` without a Watched Folder. From there it goes
//!   through Queued Synchronization like every Local File: checksum lookup first, then the upload.
//!   Nothing watches it, so later changes on disk do nothing.
//! - A file that a Watched Folder of the Account synchronizes anyway is not queued a second time: its
//!   Local File is used. One that the folder leaves out by an Exclusion Pattern is a Sent File, since
//!   the user asked for it.
//! - What cannot be sent is named with the reason ([`RefusedFile`]).
//! - Files are only read here, as everywhere.

use crate::db::folders::WatchedFolder;
use crate::db::local_files::{self, LocalFileState};
use crate::db::settings::{self, SettingsError};
use crate::db::{folders, to_ms};
use crate::file_types::{self, FileTypes};
use crate::watched_folders::admission::Admission;
use crate::watched_folders::exclusions::ExclusionMatcher;
use crate::watched_folders::paths::FolderPath;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The argument before the paths. The entries of the file managers contain it: "Send to" on Windows
/// (`windows/installer-hooks.nsh`) and those of the `.deb` (`linux/`).
pub const SEND_ARGUMENT: &str = "--send";

/// The frontend event that tells the window to take the [`FilesToSend`].
pub const FILES_TO_SEND: &str = "files-to-send";

/// The paths after [`SEND_ARGUMENT`], absolute: a relative one starts at `directory`.
pub fn paths_to_send<S: AsRef<OsStr>>(args: &[S], directory: &Path) -> Vec<String> {
    args.iter()
        .map(AsRef::as_ref)
        .skip_while(|arg| *arg != SEND_ARGUMENT)
        .skip(1)
        .map(|path| directory.join(path).to_string_lossy().into_owned())
        .collect()
}

/// `settings` key of the app database: the paths after [`SEND_ARGUMENT`] of the copy that installs an
/// update.
const SENT_BEFORE_UPDATE_SETTING: &str = "update.sent_before_restart";

/// The paths after [`SEND_ARGUMENT`] as they were passed.
fn paths_as_passed<S: AsRef<OsStr>>(args: &[S]) -> Vec<String> {
    paths_to_send(args, Path::new(""))
}

/// Before an update installs: the updater restarts the app with the arguments of this copy, whose
/// files were taken long ago. Remembers them for [`paths_at_start`].
pub async fn remember_before_update<S: AsRef<OsStr>>(
    pool: &SqlitePool,
    args: &[S],
) -> Result<(), SettingsError> {
    match paths_as_passed(args) {
        paths if paths.is_empty() => forget_update(pool).await,
        paths => settings::set(pool, SENT_BEFORE_UPDATE_SETTING, &paths).await,
    }
}

/// The update did not install: the next start is one by the user.
pub async fn forget_update(pool: &SqlitePool) -> Result<(), SettingsError> {
    settings::delete(pool, SENT_BEFORE_UPDATE_SETTING).await?;
    Ok(())
}

/// The files the user sent by starting the app; none when an update restarted it with the arguments
/// of the copy before.
pub async fn paths_at_start<S: AsRef<OsStr>>(
    pool: &SqlitePool,
    args: &[S],
    directory: &Path,
) -> Vec<String> {
    let before = settings::get::<Vec<String>>(pool, SENT_BEFORE_UPDATE_SETTING)
        .await
        .unwrap_or_else(|error| {
            log::warn!("cannot read the files sent before the update: {error}");
            None
        });
    if let Some(before) = before {
        if let Err(error) = forget_update(pool).await {
            log::warn!("cannot forget the files sent before the update: {error}");
        }
        // The user can also have sent other files after an install that did not restart the app.
        if before == paths_as_passed(args) {
            log::info!("restarted by an update: its files were sent before");
            return Vec::new();
        }
    }
    paths_to_send(args, directory)
}

/// The paths the app was started with, until the window takes them. Tauri state.
#[derive(Debug, Default)]
pub struct FilesToSend(Mutex<Vec<String>>);

impl FilesToSend {
    pub fn add(&self, paths: Vec<String>) {
        self.lock().extend(paths);
    }

    /// Hands the paths over; they are not answered again.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Why a file was not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Refusal {
    NotFound,
    /// Only files are sent; a folder can become a Watched Folder.
    Folder,
    /// The Instance does not take this type of file.
    UnsupportedType,
    /// A hidden or temporary file ([`file_types::is_excluded_name`]).
    HiddenOrTemporary,
    Unreadable {
        message: String,
    },
}

/// A file that was not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefusedFile {
    pub path: String,
    pub reason: Refusal,
}

/// What became of the files the user sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendReport {
    /// Files waiting in the queue now.
    pub queued: usize,
    /// Files a Watched Folder of the Account synchronized before.
    pub already_synchronized: usize,
    pub refused: Vec<RefusedFile>,
}

/// A file that can be sent, as found on disk.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    directory: FolderPath,
    name: String,
    size: i64,
    mtime: i64,
}

/// Queues the files at `paths` for the Account with the database `pool`. The caller wakes the queue
/// runner.
pub async fn send(pool: &SqlitePool, paths: Vec<String>) -> Result<SendReport, sqlx::Error> {
    let types = file_types::current(pool).await;
    let folders = folders::get_folders(pool).await?;
    let mut report = SendReport::default();
    let mut seen = HashSet::new();
    for path in paths {
        if !seen.insert(path.clone()) {
            continue;
        }
        let watched = folders.clone();
        let asked = PathBuf::from(&path);
        // A network share can take a while to answer; do not block the runtime.
        let looked_at = tokio::task::spawn_blocking(move || {
            let found = look_at(&asked, types)?;
            let in_folder = local_file_of(&found, &watched, types);
            Ok((found, in_folder))
        })
        .await
        .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
        let (found, in_folder) = match looked_at {
            Ok(looked_at) => looked_at,
            Err(reason) => {
                log::info!("{path}: not sent: {reason:?}");
                report.refused.push(RefusedFile { path, reason });
                continue;
            }
        };
        let queued = match in_folder {
            Some((folder_id, relative)) => {
                queue_local_file(pool, folder_id, &relative, &found).await?
            }
            None => {
                let directory = found.directory.to_string();
                local_files::queue_sent(pool, &directory, &found.name, found.size, found.mtime)
                    .await?;
                true
            }
        };
        if queued {
            log::info!("{path}: sent by the user");
            report.queued += 1;
        } else {
            log::info!("{path}: sent by the user, but synchronized already");
            report.already_synchronized += 1;
        }
    }
    Ok(report)
}

/// The file at `path`, unless it cannot be sent (blocking).
fn look_at(path: &Path, types: FileTypes) -> Result<Found, Refusal> {
    let refused = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::NotFound => Refusal::NotFound,
        _ => Refusal::Unreadable {
            message: error.to_string(),
        },
    };
    let metadata = std::fs::metadata(path).map_err(refused)?;
    if metadata.is_dir() {
        return Err(Refusal::Folder);
    }
    // The user picked this very link, so the file behind it is meant. The queue itself never follows
    // a link.
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|entry| entry.is_symlink());
    let path = if is_link {
        std::fs::canonicalize(path).map_err(refused)?
    } else {
        path.to_owned()
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if file_types::is_excluded_name(&name) || file_types::has_hidden_attribute(&metadata) {
        return Err(Refusal::HiddenOrTemporary);
    }
    if !metadata.is_file() || !file_types::is_supported(&path, types) {
        return Err(Refusal::UnsupportedType);
    }
    let (directory, name) = path
        .to_str()
        .and_then(FolderPath::parse)
        .and_then(FolderPath::split_last)
        .ok_or(Refusal::NotFound)?;
    Ok(Found {
        directory,
        name,
        size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
        mtime: metadata.modified().map(to_ms).unwrap_or_default(),
    })
}

/// The Watched Folder that synchronizes the file, and its path in there (blocking).
fn local_file_of(
    found: &Found,
    folders: &[WatchedFolder],
    types: FileTypes,
) -> Option<(i64, String)> {
    folders.iter().find_map(|folder| {
        let root = folder.folder_path()?;
        let relative = match found.directory.relative_to(&root)? {
            below if below.is_empty() => found.name.clone(),
            below => format!("{below}/{}", found.name),
        };
        let matcher = ExclusionMatcher::new(&folder.exclusion_patterns);
        Admission::new(&root.to_path_buf(), &matcher, types)
            .is_local_file(&relative)
            .then_some((folder.id, relative))
    })
}

/// The file is a Local File of a Watched Folder: brings its row up to date, as the scan does, and
/// tries it at once. Answers `false` when it is synchronized already.
async fn queue_local_file(
    pool: &SqlitePool,
    folder_id: i64,
    relative: &str,
    found: &Found,
) -> Result<bool, sqlx::Error> {
    let row =
        local_files::upsert_discovered(pool, folder_id, relative, found.size, found.mtime).await?;
    match row.state {
        LocalFileState::Synchronized | LocalFileState::Duplicate => return Ok(false),
        LocalFileState::Failed => {
            local_files::retry_failed(pool, Some(&[row.id])).await?;
        }
        LocalFileState::Pending => local_files::make_due(pool, row.id).await?,
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::local_files::LocalFile;
    use crate::db::test_pool;
    use crate::failure::{FailureCode, FailureReason};
    use crate::watched_folders::admission::test_links::link_file;

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
    }

    impl Fixture {
        async fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                pool: test_pool().await,
            }
        }

        fn write(&self, relative: &str, content: &str) -> String {
            let path = self.path(relative);
            std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            path
        }

        fn path(&self, relative: &str) -> String {
            let mut path = self.dir.path().to_owned();
            path.extend(relative.split('/'));
            path.to_str().unwrap().to_owned()
        }

        async fn send(&self, paths: &[&String]) -> SendReport {
            send(
                &self.pool,
                paths.iter().map(|path| (*path).clone()).collect(),
            )
            .await
            .unwrap()
        }

        async fn watch(&self, relative: &str, patterns: &[&str]) -> i64 {
            let path = self.path(relative);
            std::fs::create_dir_all(&path).unwrap();
            let id = folders::add_folder(&self.pool, &path, None).await.unwrap();
            let patterns: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
            folders::update_exclusion_patterns(&self.pool, id, &patterns)
                .await
                .unwrap();
            id
        }

        /// Every pending row, in the order the queue takes them.
        async fn pending(&self) -> Vec<LocalFile> {
            local_files::list_due_pending(&self.pool, crate::db::now_ms(), 100)
                .await
                .unwrap()
        }
    }

    fn queued(count: usize) -> SendReport {
        SendReport {
            queued: count,
            ..SendReport::default()
        }
    }

    #[test]
    fn takes_only_the_paths_after_the_argument() {
        let directory = tempfile::tempdir().unwrap();
        let absolute = directory.path().join("a b.pdf");
        let absolute = absolute.to_str().unwrap();
        assert_eq!(
            paths_to_send(&["app", "--send", absolute, "c.pdf"], directory.path()),
            [
                absolute.to_owned(),
                directory.path().join("c.pdf").to_str().unwrap().to_owned()
            ]
        );
        for args in [
            &["app"][..],
            &["app", "--hidden"],
            &["app", "x.pdf"],
            &["app", "--send"],
        ] {
            assert!(paths_to_send(args, directory.path()).is_empty(), "{args:?}");
        }
    }

    #[tokio::test]
    async fn a_restart_by_an_update_does_not_send_the_files_again() {
        let pool = crate::db::test_app_pool().await;
        let directory = tempfile::tempdir().unwrap();
        let start = |args: &'static [&'static str]| paths_at_start(&pool, args, directory.path());
        let sent = &["app", "--send", "a.pdf"][..];

        assert_eq!(start(sent).await.len(), 1);
        remember_before_update(&pool, sent).await.unwrap();
        assert!(start(sent).await.is_empty());
        // Only once: the same file sent later is meant.
        assert_eq!(start(sent).await.len(), 1);

        // Another file, after an install that did not restart the app.
        remember_before_update(&pool, sent).await.unwrap();
        assert_eq!(start(&["app", "--send", "b.pdf"]).await.len(), 1);

        // The update did not install.
        remember_before_update(&pool, sent).await.unwrap();
        forget_update(&pool).await.unwrap();
        assert_eq!(start(sent).await.len(), 1);

        // Started without files.
        remember_before_update(&pool, &["app"]).await.unwrap();
        assert_eq!(start(sent).await.len(), 1);
    }

    #[test]
    fn files_wait_until_they_are_taken_once() {
        let files = FilesToSend::default();
        files.add(vec!["a".into()]);
        files.add(vec!["b".into()]);
        assert_eq!(files.take(), ["a", "b"]);
        assert!(files.take().is_empty());
    }

    #[tokio::test]
    async fn queues_each_file_once_and_before_the_watched_folders() {
        let fixture = Fixture::new().await;
        let folder = fixture.watch("watched", &[]).await;
        local_files::upsert_discovered(&fixture.pool, folder, "first.pdf", 1, 1)
            .await
            .unwrap();
        let a = fixture.write("Downloads/a.pdf", "a");
        let b = fixture.write("Downloads/b.PDF", "b");

        assert_eq!(fixture.send(&[&a, &b, &a]).await, queued(2));

        let rows = fixture.pending().await;
        let names: Vec<_> = rows.iter().map(|row| row.relative_path.as_str()).collect();
        assert_eq!(names, ["a.pdf", "b.PDF", "first.pdf"]);
        assert_eq!(rows[0].sent_from, Some(fixture.path("Downloads")));
        assert_eq!(rows[0].watched_folder_id, None);
        // The counts of the Watched Folders stay those of their Local Files.
        let counts = local_files::counts_by_folder(&fixture.pool).await.unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[&folder].pending, 1);
    }

    #[tokio::test]
    async fn names_every_file_it_refuses_and_sends_the_others() {
        let fixture = Fixture::new().await;
        let good = fixture.write("good.pdf", "good");
        let program = fixture.write("setup.exe", "MZ");
        let no_extension = fixture.write("README", "text");
        let office = fixture.write("letter.docx", "off by default");
        let lock = fixture.write("~$letter.pdf", "lock");
        let missing = fixture.path("missing.pdf");
        let folder = fixture.dir.path().to_str().unwrap().to_owned();

        let report = fixture
            .send(&[
                &program,
                &no_extension,
                &office,
                &lock,
                &missing,
                &folder,
                &good,
            ])
            .await;

        assert_eq!(report.queued, 1);
        let refused: Vec<_> = report
            .refused
            .into_iter()
            .map(|file| (file.path, file.reason))
            .collect();
        assert_eq!(
            refused,
            [
                (program, Refusal::UnsupportedType),
                (no_extension, Refusal::UnsupportedType),
                (office, Refusal::UnsupportedType),
                (lock, Refusal::HiddenOrTemporary),
                (missing, Refusal::NotFound),
                (folder, Refusal::Folder),
            ]
        );
        assert_eq!(fixture.pending().await.len(), 1);
    }

    #[tokio::test]
    async fn uses_the_local_file_of_a_watched_folder() {
        let fixture = Fixture::new().await;
        let folder = fixture.watch("watched", &["drafts/**"]).await;
        let path = fixture.write("watched/2026/scan.pdf", "scan");

        assert_eq!(fixture.send(&[&path]).await, queued(1));
        let rows = fixture.pending().await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].watched_folder_id, Some(folder));
        assert_eq!(rows[0].relative_path, "2026/scan.pdf");

        // Failed: tried again.
        let id = rows[0].id;
        let reason = FailureReason::code(FailureCode::Rejected);
        local_files::mark_failed(&fixture.pool, id, &reason)
            .await
            .unwrap();
        assert_eq!(fixture.send(&[&path]).await, queued(1));
        assert_eq!(fixture.pending().await.len(), 1);

        // Waiting for its next attempt: due now.
        local_files::defer(&fixture.pool, id, i64::MAX)
            .await
            .unwrap();
        assert!(fixture.pending().await.is_empty());
        assert_eq!(fixture.send(&[&path]).await, queued(1));
        assert_eq!(fixture.pending().await.len(), 1);

        // Synchronized: nothing to do.
        local_files::mark_synchronized(&fixture.pool, id, Some(7), "hash")
            .await
            .unwrap();
        let report = fixture.send(&[&path]).await;
        assert_eq!((report.queued, report.already_synchronized), (0, 1));
        assert!(fixture.pending().await.is_empty());

        // Left out by an Exclusion Pattern: the user wants it anyway.
        let draft = fixture.write("watched/drafts/new.pdf", "draft");
        assert_eq!(fixture.send(&[&draft]).await, queued(1));
        assert!(fixture.pending().await[0].is_sent());
    }

    #[tokio::test]
    async fn sending_a_file_again_starts_afresh() {
        let fixture = Fixture::new().await;
        let path = fixture.write("scan.pdf", "one");
        fixture.send(&[&path]).await;
        let id = fixture.pending().await[0].id;
        local_files::mark_synchronized(&fixture.pool, id, Some(7), "hash")
            .await
            .unwrap();
        assert!(fixture.pending().await.is_empty());

        assert_eq!(fixture.send(&[&path]).await, queued(1));

        let rows = fixture.pending().await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].linked_document_id, None);
        assert_eq!(rows[0].last_uploaded_sha256, None);
    }

    #[tokio::test]
    async fn a_file_that_waits_for_its_outcome_is_not_uploaded_twice() {
        let fixture = Fixture::new().await;
        let path = fixture.write("scan.pdf", "one");
        fixture.send(&[&path]).await;
        let row = fixture.pending().await.remove(0);
        local_files::set_sha256(&fixture.pool, row.id, "one")
            .await
            .unwrap();
        local_files::await_outcome(&fixture.pool, row.id, "task", "one", None, 1, 2)
            .await
            .unwrap();

        fixture.send(&[&path]).await;
        assert!(fixture.pending().await.is_empty());
        let awaited = local_files::list_due_outcomes(&fixture.pool, 2, 10)
            .await
            .unwrap();
        assert_eq!(awaited[0].folder_path, row.sent_from.unwrap());
        assert_eq!(awaited[0].sha256.as_deref(), Some("one"));

        // Changed since: the poller sees that its new content is still to be sent.
        fixture.write("scan.pdf", "something longer");
        fixture.send(&[&path]).await;
        let awaited = local_files::list_due_outcomes(&fixture.pool, 2, 10)
            .await
            .unwrap();
        assert_eq!(awaited[0].sha256, None);
    }

    #[tokio::test]
    async fn sends_the_file_behind_a_link() {
        let fixture = Fixture::new().await;
        let target = fixture.write("real/scan.pdf", "scan");
        let link = fixture.path("link.pdf");
        if !link_file(Path::new(&target), Path::new(&link)) {
            return;
        }
        assert_eq!(fixture.send(&[&link]).await, queued(1));
        let row = fixture.pending().await.remove(0);
        assert_eq!(row.relative_path, "scan.pdf");
        assert!(row.sent_from.unwrap().ends_with("real"));
    }
}
