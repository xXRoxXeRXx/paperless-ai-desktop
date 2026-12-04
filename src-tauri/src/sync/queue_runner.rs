//! Queued Synchronization: works through the pending Local Files.
//!
//! Ported from Lymic's `sync/queue_runner.rs` and the parallel upload loop of its
//! `sync/processor.rs`, on a simpler queue: `local_files` itself is the durable queue. A row is
//! due while it is `pending` and its `next_attempt_at` is unset or past; it leaves the queue when
//! its outcome is written. Nothing is lost when the app stops in between: the row is still pending.
//!
//! - Rows are taken in blocks of [`BLOCK_SIZE`], oldest first.
//! - Per Local File: hash (reused while unchanged) -> [`decide`] -> [`process`].
//! - Up to `upload_parallelism` files (app setting, 1-8, default 3) are worked on at once; the
//!   setting is read again for each block. Hashing has its own limit (4, [`Hasher`]).
//! - The runner talks to the Instance only through [`InstanceClient`] (FR-30).

use super::progress::{ProgressSink, ProgressTracker};
use super::{decide, process, Processed};
use crate::db::{
    folders, local_files, local_files::LocalFile, now_ms, remote_checksums, settings, sync_state,
};
use crate::hashing::{HashError, Hasher};
use crate::instance::{ArchiveMode, InstanceClient, InstanceError};
use crate::instance_settings;
use crate::watched_folders::{availability::FolderAvailability, cancel::FolderCancellations};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// Rows taken from the queue at a time (Lymic: `SYNC_QUEUE_BLOCK_SIZE`).
pub const BLOCK_SIZE: i64 = 50;

/// The app setting with the number of parallel uploads.
pub const UPLOAD_PARALLELISM_SETTING: &str = "upload_parallelism";
pub const DEFAULT_UPLOAD_PARALLELISM: usize = 3;
const MIN_UPLOAD_PARALLELISM: usize = 1;
const MAX_UPLOAD_PARALLELISM: usize = 8;

/// A file that is still being written is looked at again after this.
const STILL_CHANGING_DELAY: Duration = Duration::from_secs(2);
/// A file that could not be read (locked by another program) is looked at again after this.
const UNREADABLE_DELAY: Duration = Duration::from_secs(30);
/// Rows of a Watched Folder that is not available are looked at again after this.
const UNAVAILABLE_DELAY: Duration = Duration::from_secs(60);

/// How often an idle runner looks for due work (new files, scheduled retries).
const IDLE_POLL: Duration = Duration::from_secs(5);
/// How long the runner waits after the Instance could not be reached (refined by US-034).
const INTERRUPTED_WAIT: Duration = Duration::from_secs(30);

/// The configured number of parallel uploads; out-of-range or missing values give the default
/// (Lymic: `get_upload_parallelism` / `validate_upload_parallelism`).
pub async fn upload_parallelism(pool: &SqlitePool) -> usize {
    settings::get::<i64>(pool, UPLOAD_PARALLELISM_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(validate_upload_parallelism)
        .unwrap_or(DEFAULT_UPLOAD_PARALLELISM)
}

pub fn validate_upload_parallelism(value: i64) -> Option<usize> {
    let value = usize::try_from(value).ok()?;
    (MIN_UPLOAD_PARALLELISM..=MAX_UPLOAD_PARALLELISM)
        .contains(&value)
        .then_some(value)
}

/// Everything a run needs. Cheap to clone; each worker holds a clone.
#[derive(Clone)]
pub struct QueueContext {
    pub pool: SqlitePool,
    pub client: Arc<dyn InstanceClient>,
    pub hasher: Hasher,
    pub cancellations: FolderCancellations,
    pub availability: FolderAvailability,
    pub progress: ProgressSink,
}

/// Counts of one run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunSummary {
    pub processed: usize,
    pub uploaded: usize,
    pub duplicates: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Why a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// Nothing is due any more.
    Idle(RunSummary),
    /// Synchronization is paused (checked at each block).
    Paused(RunSummary),
    /// A call did not get through (offline, 5xx, 429, 401); the rest stays pending.
    Interrupted(InstanceError, RunSummary),
    /// The archive mode is not known yet, so no decision can be made.
    ArchiveModeUnknown,
}

/// What became of one Local File.
#[derive(Debug)]
enum FileOutcome {
    Processed(Processed, u64),
    /// Put aside until later (still changing, unreadable, folder unavailable).
    Deferred,
    /// The file is gone; its row was forgotten locally.
    Forgotten,
    /// The Watched Folder was removed.
    Cancelled,
}

/// Works through the queue until nothing is due, Synchronization is paused, or the Instance
/// cannot be reached.
pub async fn run_until_idle(context: &QueueContext) -> Result<RunOutcome, sqlx::Error> {
    let pool = &context.pool;
    let Some(mode) = instance_settings::archive_mode(pool).await else {
        return Ok(RunOutcome::ArchiveModeUnknown);
    };
    let progress = ProgressTracker::new(context.progress.clone());
    let mut summary = RunSummary::default();
    loop {
        if sync_state::get(pool).await?.paused {
            progress.idle();
            return Ok(RunOutcome::Paused(summary));
        }
        let now = now_ms();
        let block = local_files::list_due_pending(pool, now, BLOCK_SIZE).await?;
        if block.is_empty() {
            progress.idle();
            return Ok(RunOutcome::Idle(summary));
        }
        let due = local_files::count_due_pending(pool, now).await?;
        progress.set_remaining(u64::try_from(due).unwrap_or_default());

        if let Some(error) = run_block(context, &progress, mode, block, &mut summary).await? {
            progress.idle();
            return Ok(RunOutcome::Interrupted(error, summary));
        }
    }
}

/// Runs one block with up to `upload_parallelism` files at once (Lymic's `upload_missing_units`:
/// start until the limit, then start the next whenever one finishes). After an interruption no
/// further file starts; the ones running finish.
async fn run_block(
    context: &QueueContext,
    progress: &ProgressTracker,
    mode: ArchiveMode,
    block: Vec<LocalFile>,
    summary: &mut RunSummary,
) -> Result<Option<InstanceError>, sqlx::Error> {
    let parallelism = upload_parallelism(&context.pool).await;
    let folders: HashMap<i64, String> = folders::get_folders(&context.pool)
        .await?
        .into_iter()
        .map(|folder| (folder.id, folder.path))
        .collect();
    let mut pending = block.into_iter();
    let mut running = tokio::task::JoinSet::new();
    let mut interruption = None;
    let mut database_error = None;
    loop {
        while interruption.is_none() && database_error.is_none() && running.len() < parallelism {
            let Some(file) = pending.next() else { break };
            let Some(folder_path) = folders.get(&file.watched_folder_id).cloned() else {
                // The folder was removed after the block was read; its rows are gone.
                continue;
            };
            let context = context.clone();
            let progress = progress.clone();
            running.spawn(async move {
                progress.started(&file.relative_path);
                let outcome = process_file(&context, mode, &folder_path, &file).await;
                let uploaded = match &outcome {
                    Ok(FileOutcome::Processed(Processed::Synchronized { .. }, bytes)) => *bytes,
                    _ => 0,
                };
                progress.finished(&file.relative_path, uploaded);
                outcome
            });
        }
        let Some(joined) = running.join_next().await else {
            break;
        };
        let outcome = joined.unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
        match outcome {
            Ok(FileOutcome::Processed(processed, _)) => {
                summary.processed += 1;
                match processed {
                    Processed::Synchronized { .. } => summary.uploaded += 1,
                    Processed::Duplicate { .. } => summary.duplicates += 1,
                    Processed::Skipped => summary.skipped += 1,
                    Processed::Failed { .. } => summary.failed += 1,
                    Processed::Interrupted(error) => {
                        summary.processed -= 1;
                        interruption.get_or_insert(error);
                    }
                    Processed::FileChanged | Processed::Cancelled => summary.processed -= 1,
                }
            }
            Ok(FileOutcome::Deferred | FileOutcome::Forgotten | FileOutcome::Cancelled) => {}
            Err(error) => {
                database_error.get_or_insert(error);
            }
        }
    }
    match database_error {
        Some(error) => Err(error),
        None => Ok(interruption),
    }
}

/// Hash -> decide -> process for one Local File.
async fn process_file(
    context: &QueueContext,
    mode: ArchiveMode,
    folder_path: &str,
    file: &LocalFile,
) -> Result<FileOutcome, sqlx::Error> {
    let pool = &context.pool;
    if !context.availability.is_available(file.watched_folder_id) {
        local_files::defer(pool, file.id, later(UNAVAILABLE_DELAY)).await?;
        return Ok(FileOutcome::Deferred);
    }
    let cancel = context.cancellations.token(file.watched_folder_id);
    let hash = match context
        .hasher
        .sha256_of(pool, folder_path, file, &cancel)
        .await
    {
        Ok(hash) => hash,
        Err(HashError::Missing) => {
            // Gone from disk: forgotten locally only, nothing changes on the Instance.
            local_files::delete(pool, file.id).await?;
            return Ok(FileOutcome::Forgotten);
        }
        Err(HashError::Changing) => {
            local_files::defer(pool, file.id, later(STILL_CHANGING_DELAY)).await?;
            return Ok(FileOutcome::Deferred);
        }
        Err(HashError::Cancelled) => return Ok(FileOutcome::Cancelled),
        Err(HashError::Io(error)) => {
            local_files::schedule_retry(
                pool,
                file.id,
                later(UNREADABLE_DELAY),
                &format!("The file could not be read: {error}"),
            )
            .await?;
            return Ok(FileOutcome::Deferred);
        }
        Err(HashError::Database(error)) => return Err(error),
    };
    // The row as hashing left it (hash stored, maybe reset to pending with new size and mtime).
    let Some(row) = local_files::get(pool, file.id).await? else {
        return Ok(FileOutcome::Cancelled);
    };
    let found = match mode {
        ArchiveMode::Builtin => {
            remote_checksums::find_document_by_sha256(pool, &hash.sha256).await?
        }
        ArchiveMode::Paperless => None,
    };
    let action = decide(Some(&row), &hash.sha256, mode, |_| found);
    let processed = process(
        pool,
        context.client.as_ref(),
        folder_path,
        &row,
        &hash,
        action,
        &cancel,
    )
    .await?;
    if processed == Processed::FileChanged {
        local_files::defer(pool, file.id, later(STILL_CHANGING_DELAY)).await?;
    }
    Ok(FileOutcome::Processed(
        processed,
        u64::try_from(hash.size).unwrap_or_default(),
    ))
}

fn later(delay: Duration) -> i64 {
    now_ms() + i64::try_from(delay.as_millis()).unwrap_or(i64::MAX / 2)
}

/// Runs for the life of the app: whenever `client_for` gives a client (signed in with the bound
/// Account), works through the queue; then looks again every few seconds.
pub async fn run_service<F, Fut>(
    pool: SqlitePool,
    hasher: Hasher,
    cancellations: FolderCancellations,
    availability: FolderAvailability,
    progress: ProgressSink,
    client_for: F,
) where
    F: Fn() -> Fut,
    Fut: Future<Output = Option<Arc<dyn InstanceClient>>>,
{
    loop {
        let mut wait = IDLE_POLL;
        if let Some(client) = client_for().await {
            let context = QueueContext {
                pool: pool.clone(),
                client,
                hasher: hasher.clone(),
                cancellations: cancellations.clone(),
                availability: availability.clone(),
                progress: progress.clone(),
            };
            match run_until_idle(&context).await {
                Ok(RunOutcome::Interrupted(error, _)) => {
                    eprintln!("synchronization interrupted: {error}");
                    wait = INTERRUPTED_WAIT;
                }
                Ok(_) => {}
                Err(error) => eprintln!("synchronization failed: {error}"),
            }
        }
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{local_files::LocalFileState, test_pool, to_ms};
    use crate::instance::fake::{CallKind, FakeInstance};
    use crate::sync::progress::SyncProgress;
    use std::fs;
    use std::sync::Mutex;

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        folder_id: i64,
        fake: Arc<FakeInstance>,
        events: Arc<Mutex<Vec<SyncProgress>>>,
        availability: FolderAvailability,
        cancellations: FolderCancellations,
    }

    impl Fixture {
        async fn new(fake: FakeInstance) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let pool = test_pool().await;
            let folder_id = folders::add_folder(&pool, &dir.path().display().to_string(), None)
                .await
                .unwrap();
            let mode = fake.get_session().await.unwrap().archive.unwrap().mode;
            settings::set(&pool, instance_settings::ARCHIVE_MODE_SETTING, &Some(mode))
                .await
                .unwrap();
            Self {
                dir,
                pool,
                folder_id,
                fake: Arc::new(fake),
                events: Arc::new(Mutex::new(Vec::new())),
                availability: FolderAvailability::default(),
                cancellations: FolderCancellations::default(),
            }
        }

        fn context(&self) -> QueueContext {
            let events = self.events.clone();
            QueueContext {
                pool: self.pool.clone(),
                client: self.fake.clone(),
                hasher: Hasher::default(),
                cancellations: self.cancellations.clone(),
                availability: self.availability.clone(),
                progress: Arc::new(move |event| events.lock().unwrap().push(event)),
            }
        }

        /// Writes a Local File and records it as the scanner does.
        async fn add(&self, relative: &str, content: &[u8]) -> i64 {
            let path = self.dir.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            let metadata = fs::metadata(&path).unwrap();
            local_files::upsert_discovered(
                &self.pool,
                self.folder_id,
                relative,
                metadata.len() as i64,
                to_ms(metadata.modified().unwrap()),
            )
            .await
            .unwrap()
            .id
        }

        async fn add_many(&self, count: usize) {
            for index in 0..count {
                self.add(
                    &format!("batch/{index:03}.pdf"),
                    format!("document number {index}").as_bytes(),
                )
                .await;
            }
        }

        async fn rows(&self) -> Vec<LocalFile> {
            local_files::list_for_folder(&self.pool, self.folder_id)
                .await
                .unwrap()
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_hundred_files_become_two_hundred_documents_with_three_uploads_at_once() {
        let fixture =
            Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(15)))
                .await;
        fixture.add_many(200).await;
        assert_eq!(upload_parallelism(&fixture.pool).await, 3);

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(
            outcome,
            RunOutcome::Idle(RunSummary {
                processed: 200,
                uploaded: 200,
                ..RunSummary::default()
            })
        );
        assert_eq!(fixture.fake.documents().len(), 200);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 200);
        assert_eq!(fixture.fake.most_uploads_in_flight(), 3);
        let rows = fixture.rows().await;
        assert!(rows
            .iter()
            .all(|row| row.state == LocalFileState::Synchronized
                && row.linked_document_id.is_some()
                && row.last_uploaded_sha256 == row.sha256));

        // Progress: per-file events, ending with 200 of 200 and no current file.
        let events = fixture.events.lock().unwrap().clone();
        assert!(events.iter().any(|event| event.current_file.is_some()));
        assert!(events.iter().any(|event| event.bytes_per_second > 0.0));
        let last = events.last().unwrap();
        assert_eq!(
            (last.done, last.total, last.current_file.clone()),
            (200, 200, None)
        );

        // A second run finds nothing to do.
        assert_eq!(
            run_until_idle(&fixture.context()).await.unwrap(),
            RunOutcome::Idle(RunSummary::default())
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 200);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_parallelism_setting_limits_concurrent_uploads() {
        for (setting, expected) in [(1, 1), (8, 8)] {
            let fixture =
                Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(20)))
                    .await;
            settings::set(&fixture.pool, UPLOAD_PARALLELISM_SETTING, &setting)
                .await
                .unwrap();
            fixture.add_many(24).await;

            run_until_idle(&fixture.context()).await.unwrap();

            assert_eq!(fixture.fake.most_uploads_in_flight(), expected);
            assert_eq!(fixture.fake.documents().len(), 24);
        }
    }

    #[tokio::test]
    async fn the_setting_falls_back_to_three_outside_one_to_eight() {
        let pool = test_pool().await;
        for (stored, expected) in [(0_i64, 3), (9, 3), (-1, 3), (1, 1), (8, 8), (5, 5)] {
            settings::set(&pool, UPLOAD_PARALLELISM_SETTING, &stored)
                .await
                .unwrap();
            assert_eq!(upload_parallelism(&pool).await, expected, "{stored}");
        }
        settings::set(&pool, UPLOAD_PARALLELISM_SETTING, "many")
            .await
            .unwrap();
        assert_eq!(upload_parallelism(&pool).await, 3);
    }

    #[tokio::test]
    async fn companion_mode_forwards_every_file() {
        let fixture = Fixture::new(FakeInstance::companion()).await;
        fixture.add_many(20).await;

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(matches!(
            outcome,
            RunOutcome::Idle(RunSummary { uploaded: 20, .. })
        ));
        assert_eq!(fixture.fake.documents().len(), 20);
        assert!(fixture
            .rows()
            .await
            .iter()
            .all(|row| row.state == LocalFileState::Synchronized && row.task_id.is_some()));
    }

    #[tokio::test]
    async fn the_pipeline_marks_index_duplicates_and_skips_nothing_twice() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("known.pdf", b"already archived").await;
        fixture.add("new.pdf", b"fresh").await;
        let known = format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(b"already archived")
        );
        let existing = fixture.fake.add_document(&known);
        crate::remote_index::refresh(&fixture.pool, fixture.fake.as_ref())
            .await
            .unwrap();

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(
            outcome,
            RunOutcome::Idle(RunSummary {
                processed: 2,
                uploaded: 1,
                duplicates: 1,
                ..RunSummary::default()
            })
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        let rows = fixture.rows().await;
        let known_row = rows
            .iter()
            .find(|row| row.relative_path == "known.pdf")
            .unwrap();
        assert_eq!(known_row.state, LocalFileState::Duplicate);
        assert_eq!(known_row.linked_document_id, Some(existing));
    }

    #[tokio::test]
    async fn an_interruption_stops_the_run_and_leaves_the_rest_pending() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(10).await;
        settings::set(&fixture.pool, UPLOAD_PARALLELISM_SETTING, &1)
            .await
            .unwrap();
        fixture
            .fake
            .fail_next(CallKind::Upload, InstanceError::Network("offline".into()));

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(
            outcome,
            RunOutcome::Interrupted(
                InstanceError::Network("offline".into()),
                RunSummary::default()
            )
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        assert!(fixture
            .rows()
            .await
            .iter()
            .all(|row| row.state == LocalFileState::Pending));

        // Back online: everything goes through.
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.documents().len(), 10);
    }

    #[tokio::test]
    async fn failed_files_leave_the_queue() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("letter.docx", b"office is off").await;
        fixture.add("scan.pdf", b"fine").await;

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(matches!(
            outcome,
            RunOutcome::Idle(RunSummary {
                uploaded: 1,
                failed: 1,
                ..
            })
        ));
        let due = local_files::count_due_pending(&fixture.pool, i64::MAX)
            .await
            .unwrap();
        assert_eq!(due, 0);
    }

    #[tokio::test]
    async fn a_vanished_file_is_forgotten_without_an_upload() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("gone.pdf", b"x").await;
        fs::remove_file(fixture.dir.path().join("gone.pdf")).unwrap();

        run_until_idle(&fixture.context()).await.unwrap();

        assert!(fixture.rows().await.is_empty());
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
    }

    #[tokio::test]
    async fn files_of_an_unavailable_folder_wait() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("scan.pdf", b"x").await;
        fixture.availability.mark(fixture.folder_id, false);

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(outcome, RunOutcome::Idle(RunSummary::default()));
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        let row = &fixture.rows().await[0];
        assert_eq!(row.state, LocalFileState::Pending);
        assert!(row.next_attempt_at.is_some_and(|at| at > now_ms()));
        assert_eq!(row.attempts, 0);
    }

    #[tokio::test]
    async fn a_paused_or_unconfigured_sync_uploads_nothing() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("scan.pdf", b"x").await;

        sync_state::set_paused(&fixture.pool, true).await.unwrap();
        assert_eq!(
            run_until_idle(&fixture.context()).await.unwrap(),
            RunOutcome::Paused(RunSummary::default())
        );
        sync_state::set_paused(&fixture.pool, false).await.unwrap();

        settings::set(
            &fixture.pool,
            instance_settings::ARCHIVE_MODE_SETTING,
            &None::<ArchiveMode>,
        )
        .await
        .unwrap();
        assert_eq!(
            run_until_idle(&fixture.context()).await.unwrap(),
            RunOutcome::ArchiveModeUnknown
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
    }

    #[tokio::test]
    async fn a_removed_folder_sends_nothing() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("scan.pdf", b"x").await;
        // As watched_folders::remove does: cancel the folder's work, then delete its row.
        fixture.cancellations.cancel(fixture.folder_id);
        folders::remove_folder(&fixture.pool, fixture.folder_id)
            .await
            .unwrap();

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(outcome, RunOutcome::Idle(RunSummary::default()));
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
    }

    #[tokio::test]
    async fn the_local_files_stay_byte_for_byte_untouched() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(5).await;
        let snapshot = |dir: &std::path::Path| {
            let mut files: Vec<_> = walkdir::WalkDir::new(dir)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
                .map(|entry| {
                    let metadata = entry.metadata().unwrap();
                    (
                        entry.path().to_owned(),
                        fs::read(entry.path()).unwrap(),
                        metadata.modified().unwrap(),
                    )
                })
                .collect();
            files.sort();
            files
        };
        let before = snapshot(fixture.dir.path());

        run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(snapshot(fixture.dir.path()), before);
    }
}
