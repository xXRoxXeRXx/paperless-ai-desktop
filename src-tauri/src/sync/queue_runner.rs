//! Queued Synchronization: works through the pending Local Files.
//!
//! Ported from Lymic's `sync/queue_runner.rs` and the parallel upload loop of its
//! `sync/processor.rs`, on a simpler queue: `local_files` itself is the durable queue. A row is
//! due while it is `pending` and its `next_attempt_at` is unset or past; it leaves the queue when
//! its outcome is written. Nothing is lost when the app stops in between: the row is still pending.
//!
//! - Rows are taken in blocks of [`BLOCK_SIZE`], oldest first.
//! - Sent Files go first. They are never a Document Version: each is sent as a Document of its own.
//! - Per Local File: hash (reused while unchanged) -> `decide` -> `process`.
//! - A run that finds due work asks the Instance again what it offers
//!   ([`InstanceClient::refresh_capabilities`]) before the first file, so a Paperless-ngx upgraded
//!   while the app runs is synchronized with the checksum kind and Document Versions of its new
//!   version. The first run waits for the start refresh ([`StartRefresh`]).
//! - Before each block, the outcomes of uploads Paperless-ngx is still working on are asked for
//!   when due (`outcomes::poll_due`); a paused run asks for none.
//! - Up to `upload_parallelism` files (app setting, 1-8, default 3) are worked on at once; the
//!   setting is read again for each block. Hashing has its own limit (4, [`Hasher`]).
//! - The runner talks to the Instance only through [`InstanceClient`] (FR-30).
//! - A call that does not get through stops the run (see `super::retry`): network errors and
//!   5xx back the file off and make the state Offline, 429 waits `Retry-After`, 401 waits for a
//!   new sign-in, a refused `http://` address waits until it is local again. None of them is a Failed Synchronization.
//! - A sign-out stops the run: no file and no call to the Instance starts after it began
//!   ([`SyncControl::begin_sign_out`]; the run's client refuses with
//!   [`InstanceError::SignedOut`]). The rows stay as they are.

use super::control::{StartRefresh, SyncControl};
use super::process::record_activity;
use super::progress::{Finished, ProgressSink, ProgressTracker};
use super::retry::{backoff, Interruption, HTTP_REFUSED_DELAY, PROXY_REFUSED_DELAY};
use super::status::{SyncStatus, SyncStatusBoard};
use super::{decide, outcomes, process, Checksums, Processed};
use crate::db::{folders, local_files, local_files::LocalFile, now_ms, settings, sync_state};
use crate::failure::{FailureCode, FailureReason};
use crate::hashing::{absolute_path, HashError, Hasher};
use crate::instance::{
    report_sent_bytes, ArchiveMode, Capabilities, InstanceClient, InstanceError, InstanceKind,
    UploadFile, UploadResult, UploadTasks,
};
use crate::instance_settings;
use crate::logging;
use crate::watched_folders::paths::FolderPath;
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

/// How often a Paperless-AI Instance that answers, but names no archive mode, is asked again.
const ARCHIVE_MODE_POLL: Duration = Duration::from_secs(60);

/// How long the first run waits for the start refresh. An Instance that does not answer by then
/// leaves the values the last run stored.
pub const START_REFRESH_TIMEOUT: Duration = Duration::from_secs(30);

/// The configured number of parallel uploads; out-of-range or missing values give the default
/// (Lymic: `get_upload_parallelism` / `validate_upload_parallelism`).
pub async fn upload_parallelism(app_pool: &SqlitePool) -> usize {
    settings::get::<i64>(app_pool, UPLOAD_PARALLELISM_SETTING)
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
    /// The Account's database.
    pub pool: SqlitePool,
    /// The app database, only for the upload parallelism.
    pub app_pool: SqlitePool,
    pub client: Arc<dyn InstanceClient>,
    pub hasher: Hasher,
    pub cancellations: FolderCancellations,
    pub availability: FolderAvailability,
    pub progress: ProgressSink,
    pub control: SyncControl,
    /// [`SyncControl::sign_outs`] when the run took its client; a later sign-out stops it.
    pub sign_outs: u64,
}

impl QueueContext {
    /// Whether a sign-out began since the run took its client.
    fn signed_out(&self) -> bool {
        self.control.signed_out_since(self.sign_outs)
    }
}

/// The client of one run: refuses every call with [`InstanceError::SignedOut`] once a sign-out
/// began, so nothing is sent with the old credentials from a run that was still working.
struct StopsAtSignOut {
    client: Arc<dyn InstanceClient>,
    control: SyncControl,
    sign_outs: u64,
}

impl StopsAtSignOut {
    fn check(&self) -> Result<(), InstanceError> {
        if self.control.signed_out_since(self.sign_outs) {
            Err(InstanceError::SignedOut)
        } else {
            Ok(())
        }
    }
}

#[async_trait::async_trait]
impl InstanceClient for StopsAtSignOut {
    fn capabilities(&self) -> Capabilities {
        self.client.capabilities()
    }

    async fn refresh_capabilities(&self) -> Result<Capabilities, InstanceError> {
        self.check()?;
        self.client.refresh_capabilities().await
    }

    async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError> {
        self.check()?;
        self.client.upload(file).await
    }

    async fn upload_version(
        &self,
        document_id: i64,
        path: &std::path::Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.check()?;
        self.client
            .upload_version(document_id, path, filename, comment)
            .await
    }

    fn upload_tasks(&self) -> Option<&dyn UploadTasks> {
        self.client.upload_tasks().map(|_| self as &dyn UploadTasks)
    }

    async fn find_document_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<i64>, InstanceError> {
        self.check()?;
        self.client.find_document_by_checksum(checksum).await
    }
}

#[async_trait::async_trait]
impl UploadTasks for StopsAtSignOut {
    async fn upload_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError> {
        self.check()?;
        match self.client.upload_tasks() {
            Some(tasks) => tasks.upload_outcome(task_id).await,
            None => Err(InstanceError::NotSupported(
                "this Instance answers every upload at once".to_owned(),
            )),
        }
    }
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

impl std::fmt::Display for RunSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} processed ({} uploaded, {}, {} skipped, {} failed)",
            counted(self.processed, "Local File", "Local Files"),
            self.uploaded,
            counted(self.duplicates, "Duplicate", "Duplicates"),
            self.skipped,
            self.failed
        )
    }
}

impl RunSummary {
    /// Counts the final outcomes the poller recorded (the upload itself was counted already).
    fn count_outcomes(&mut self, outcomes: &[Processed]) {
        for outcome in outcomes {
            self.processed += 1;
            match outcome {
                Processed::Duplicate { .. } => self.duplicates += 1,
                Processed::Failed { .. } => self.failed += 1,
                _ => {}
            }
        }
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Why a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// Nothing is due any more.
    Idle(RunSummary),
    /// Synchronization is paused (no new file starts once it is; running ones finish).
    Paused(RunSummary),
    /// A call did not get through (offline, 5xx, 429, 401); the rest stays pending.
    Interrupted(InstanceError, RunSummary),
    /// The archive mode is not known yet, so no decision can be made.
    ArchiveModeUnknown,
    /// The Paperless-AI Instance now reports Companion Mode (checked at start): nothing is
    /// uploaded to it; the user signs in to its Paperless-ngx instead.
    CompanionMode,
}

/// What became of one Local File.
#[derive(Debug)]
enum FileOutcome {
    Processed(Processed),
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
    if let Err(outcome) = check_archive_mode(pool).await {
        return Ok(outcome);
    }
    let mut capabilities = context.client.capabilities();
    let progress = ProgressTracker::new(context.progress.clone());
    let mut summary = RunSummary::default();
    // A run that finds nothing due (every few seconds while idle) logs nothing.
    let mut started = false;
    loop {
        if context.signed_out() {
            progress.stopped();
            log::info!("Synchronization stopped by the sign-out: {summary}");
            return Ok(RunOutcome::Interrupted(InstanceError::SignedOut, summary));
        }
        if context.control.is_paused() || sync_state::get(pool).await?.paused {
            progress.stopped();
            if started {
                log::info!("Synchronization paused: {summary}");
            }
            return Ok(RunOutcome::Paused(summary));
        }
        let now = now_ms();
        let polled = outcomes::poll_due(pool, context.client.as_ref(), now).await?;
        summary.count_outcomes(&polled.outcomes);
        if let Some(error) = polled.interruption {
            show_remaining(pool, &progress, now).await?;
            progress.stopped();
            log::warn!(
                "Synchronization interrupted while asking for outcomes ({error}): {summary}"
            );
            return Ok(RunOutcome::Interrupted(error, summary));
        }
        let block = local_files::list_due_pending(pool, now, BLOCK_SIZE).await?;
        if block.is_empty() {
            progress.idle();
            if started {
                log::info!("Synchronization finished: {summary}");
            }
            return Ok(RunOutcome::Idle(summary));
        }
        let due = show_remaining(pool, &progress, now).await?;
        if !started {
            started = true;
            capabilities = match context.client.refresh_capabilities().await {
                Ok(capabilities) => capabilities,
                Err(error) if Interruption::of(&error).is_some() => {
                    progress.stopped();
                    log::warn!("Synchronization interrupted while asking the Instance what it offers ({error})");
                    return Ok(RunOutcome::Interrupted(error, summary));
                }
                Err(error) => {
                    log::warn!(
                        "cannot ask the Instance what it offers, keeping {capabilities:?}: {error}"
                    );
                    capabilities
                }
            };
            let due = usize::try_from(due).unwrap_or_default();
            log::info!(
                "Synchronization started: {} due ({capabilities:?})",
                counted(due, "Local File", "Local Files")
            );
        }

        if let Some(error) =
            run_block(context, &progress, capabilities, block, &mut summary).await?
        {
            progress.stopped();
            log::warn!("Synchronization interrupted ({error}): {summary}");
            return Ok(RunOutcome::Interrupted(error, summary));
        }
    }
}

/// Whether the stored settings let this run synchronize. Else the outcome that ends the run at
/// once: the archive mode of a Paperless-AI Instance is not known yet, or it reported Companion
/// Mode at start (the stored mode is refreshed from `/api/session` at every start, before the
/// first run).
async fn check_archive_mode(pool: &SqlitePool) -> Result<(), RunOutcome> {
    match instance_settings::archive_mode(pool).await {
        Some(ArchiveMode::Builtin) => Ok(()),
        Some(ArchiveMode::Paperless) => Err(RunOutcome::CompanionMode),
        None if instance_settings::kind(pool).await == Some(InstanceKind::PaperlessNgx) => Ok(()),
        None => Err(RunOutcome::ArchiveModeUnknown),
    }
}

/// While the archive mode of a Paperless-AI Instance is not known (the request after the sign-in
/// did not get through), asks for it before the run. Answers whether the Instance was asked and
/// answered; the error when the call did not get through.
async fn ask_unknown_archive_mode(context: &QueueContext) -> Result<bool, InstanceError> {
    if !instance_settings::archive_mode_unknown(&context.pool).await {
        return Ok(false);
    }
    match context.client.refresh_capabilities().await {
        Ok(_) => Ok(true),
        Err(error) if Interruption::of(&error).is_some() => {
            log::warn!("cannot ask the Instance for its archive mode: {error}");
            Err(error)
        }
        Err(error) => {
            log::warn!("the Instance does not tell its archive mode: {error}");
            Ok(false)
        }
    }
}

/// Runs one block with up to `upload_parallelism` files at once (Lymic's `upload_missing_units`:
/// start until the limit, then start the next whenever one finishes). After an interruption no
/// further file starts; the ones running finish.
async fn run_block(
    context: &QueueContext,
    progress: &ProgressTracker,
    capabilities: Capabilities,
    block: Vec<LocalFile>,
    summary: &mut RunSummary,
) -> Result<Option<InstanceError>, sqlx::Error> {
    let parallelism = upload_parallelism(&context.app_pool).await;
    let folders: HashMap<i64, FolderPath> = folders::get_folders(&context.pool)
        .await?
        .into_iter()
        .filter_map(|folder| Some((folder.id, folder.folder_path()?)))
        .collect();
    let mut pending = block.into_iter();
    let mut running = tokio::task::JoinSet::new();
    let mut interruption = None;
    let mut database_error = None;
    loop {
        while interruption.is_none()
            && database_error.is_none()
            && !context.control.is_paused()
            && !context.signed_out()
            && running.len() < parallelism
        {
            let Some(file) = pending.next() else { break };
            let Some(folder_path) = file.root(&folders) else {
                // The folder was removed after the block was read; its rows are gone.
                continue;
            };
            let context = context.clone();
            let progress = progress.clone();
            let tracked = context.control.track_file();
            running.spawn(logging::in_same_account(async move {
                let _tracked = tracked;
                let size = u64::try_from(file.size).unwrap_or_default();
                progress.started(file.id, &file.relative_path, size);
                let outcome = report_sent_bytes(
                    progress.sent_bytes(file.id),
                    process_file(&context, capabilities, &folder_path, &file),
                )
                .await;
                log_outcome(&folder_path, &file, &outcome);
                progress.finished(file.id, finished(&outcome));
                outcome
            }));
        }
        let Some(joined) = running.join_next().await else {
            break;
        };
        let outcome = joined.unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
        match outcome {
            Ok(FileOutcome::Processed(processed)) => {
                summary.processed += 1;
                match processed {
                    Processed::Synchronized { .. } => summary.uploaded += 1,
                    // Counted once now; the outcome is counted when the poller learns it.
                    Processed::AwaitingOutcome { .. } => {
                        summary.uploaded += 1;
                        summary.processed -= 1;
                    }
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
    capabilities: Capabilities,
    folder_path: &FolderPath,
    file: &LocalFile,
) -> Result<FileOutcome, sqlx::Error> {
    let pool = &context.pool;
    let cancel = match file.watched_folder_id {
        Some(folder_id) => {
            if !context.availability.is_available(folder_id) {
                local_files::defer(pool, file.id, later(UNAVAILABLE_DELAY)).await?;
                return Ok(FileOutcome::Deferred);
            }
            context.cancellations.token(folder_id)
        }
        None => context.cancellations.sent_files_token(),
    };
    let capabilities = Capabilities {
        // Two files sent from the same place, such as "scan.pdf", need not have anything in common.
        document_versions: capabilities.document_versions && !file.is_sent(),
        ..capabilities
    };
    let checksum = capabilities.checksum;
    let hash = match context
        .hasher
        .hash_of(pool, folder_path, file, checksum, &cancel)
        .await
    {
        Ok(hash) => hash,
        Err(HashError::Missing) if file.is_sent() => {
            // The user asked for this very file, so it does not just disappear from the queue.
            let reason = FailureReason::code(FailureCode::Missing);
            local_files::mark_failed(pool, file.id, &reason).await?;
            let processed = Processed::Failed { reason };
            record_activity(
                pool,
                &folder_path.to_string(),
                &file.relative_path,
                &processed,
                None,
            )
            .await?;
            return Ok(FileOutcome::Processed(processed));
        }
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
            log::warn!(
                "{}: cannot be read, retry in {} s: {error}",
                absolute_path(folder_path, &file.relative_path).display(),
                UNREADABLE_DELAY.as_secs()
            );
            local_files::schedule_retry(
                pool,
                file.id,
                later(UNREADABLE_DELAY),
                &FailureReason::with_detail(FailureCode::Unreadable, error.to_string()),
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
    let checksums = Checksums {
        sha256: &hash.sha256,
        md5: hash.md5.as_deref(),
    };
    let client = context.client.clone();
    let decided = decide(Some(&row), checksums, capabilities, |checksum| async move {
        client.find_document_by_checksum(&checksum).await
    })
    .await;
    let action = match decided {
        Ok(action) => action,
        // The lookup did not answer: never upload without it. Offline, 429 and 401 stop the run
        // like a failed upload; anything else puts the file aside with the back-off.
        Err(error) if Interruption::of(&error).is_some() => {
            return lookup_interrupted(pool, folder_path, &row, error).await;
        }
        Err(error) => {
            let reason = FailureReason::with_detail(FailureCode::LookupFailed, error.to_string());
            schedule_backoff(
                pool,
                folder_path,
                &row,
                &reason,
                log::Level::Warn,
                "checksum lookup failed",
            )
            .await?;
            return Ok(FileOutcome::Deferred);
        }
    };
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
    match &processed {
        Processed::FileChanged => {
            local_files::defer(pool, file.id, later(STILL_CHANGING_DELAY)).await?;
        }
        Processed::Interrupted(error) if Interruption::of(error) == Some(Interruption::Offline) => {
            // Network error or 5xx: due again after the back-off, never failed (FR-26).
            let reason = FailureReason::of_error(error);
            schedule_backoff(
                pool,
                folder_path,
                &row,
                &reason,
                log::Level::Info,
                "upload offline",
            )
            .await?;
        }
        _ => {}
    }
    Ok(FileOutcome::Processed(processed))
}

/// A checksum lookup that did not get through (offline, 429, 401): handled like an upload that
/// did not, so the file is due again after the back-off and the run stops.
async fn lookup_interrupted(
    pool: &SqlitePool,
    folder_path: &FolderPath,
    row: &LocalFile,
    error: InstanceError,
) -> Result<FileOutcome, sqlx::Error> {
    if Interruption::of(&error) == Some(Interruption::Offline) {
        let reason = FailureReason::of_error(&error);
        schedule_backoff(
            pool,
            folder_path,
            row,
            &reason,
            log::Level::Info,
            "checksum lookup offline",
        )
        .await?;
    }
    Ok(FileOutcome::Processed(Processed::Interrupted(error)))
}

/// Puts `row` aside until the back-off for its next attempt has passed, with `reason`, and logs
/// `what` happened at `level`. Returns the wait.
async fn schedule_backoff(
    pool: &SqlitePool,
    folder_path: &FolderPath,
    row: &LocalFile,
    reason: &FailureReason,
    level: log::Level,
    what: &str,
) -> Result<Duration, sqlx::Error> {
    let failures = u32::try_from(row.attempts.saturating_add(1)).unwrap_or(u32::MAX);
    let wait = backoff(failures);
    log::log!(
        level,
        "{}: {what}, retry {failures} in {} s: {reason}",
        absolute_path(folder_path, &row.relative_path).display(),
        wait.as_secs()
    );
    local_files::schedule_retry(pool, row.id, later(wait), reason).await?;
    Ok(wait)
}

/// Shows how much is due at `now`, and returns the number of Local Files.
async fn show_remaining(
    pool: &SqlitePool,
    progress: &ProgressTracker,
    now: i64,
) -> Result<i64, sqlx::Error> {
    let (due, bytes) = local_files::sum_due_pending(pool, now).await?;
    progress.set_remaining(
        u64::try_from(due).unwrap_or_default(),
        u64::try_from(bytes).unwrap_or_default(),
    );
    Ok(due)
}

/// What `outcome` means for the progress of the run.
fn finished(outcome: &Result<FileOutcome, sqlx::Error>) -> Finished {
    match outcome {
        Ok(FileOutcome::Processed(processed)) => match processed {
            Processed::Synchronized { .. }
            | Processed::AwaitingOutcome { .. }
            | Processed::Duplicate { .. }
            | Processed::Skipped
            | Processed::Failed { .. } => Finished::Done,
            Processed::FileChanged | Processed::Cancelled => Finished::Dropped,
            Processed::Interrupted(_) => Finished::StillDue,
        },
        Ok(FileOutcome::Deferred | FileOutcome::Forgotten | FileOutcome::Cancelled) => {
            Finished::Dropped
        }
        Err(_) => Finished::StillDue,
    }
}

/// One line per Local File in the log: path, what happened, Document id.
fn log_outcome(
    folder_path: &FolderPath,
    file: &LocalFile,
    outcome: &Result<FileOutcome, sqlx::Error>,
) {
    let path = absolute_path(folder_path, &file.relative_path);
    let path = path.display();
    match outcome {
        Ok(FileOutcome::Processed(processed)) => match processed {
            Processed::Synchronized {
                document_id: Some(id),
            } => log::info!("{path}: uploaded as Document {id}"),
            Processed::Synchronized { document_id: None } => {
                log::info!("{path}: uploaded, the Instance named no Document")
            }
            Processed::Duplicate {
                document_id,
                uploaded,
                ..
            } => {
                let source = if *uploaded {
                    "the Instance"
                } else {
                    "its checksum"
                };
                log::info!("{path}: Duplicate of Document {document_id} (by {source})");
            }
            Processed::AwaitingOutcome { task_id } => {
                log::info!("{path}: uploaded, waiting for the outcome of task {task_id}")
            }
            Processed::Skipped => log::debug!("{path}: unchanged since its last upload"),
            Processed::Failed { reason } => log::warn!("{path}: failed: {reason}"),
            Processed::Interrupted(error) => log::warn!("{path}: not sent: {error}"),
            Processed::FileChanged => log::debug!("{path}: changed since it was hashed, later"),
            Processed::Cancelled => log::debug!("{path}: its Watched Folder was removed"),
        },
        Ok(FileOutcome::Deferred) => log::debug!("{path}: put aside until later"),
        Ok(FileOutcome::Forgotten) => {
            log::info!("{path}: gone from disk or now a link, forgotten locally")
        }
        Ok(FileOutcome::Cancelled) => log::debug!("{path}: its Watched Folder was removed"),
        Err(error) => log::error!("{path}: database error: {error}"),
    }
}

fn later(delay: Duration) -> i64 {
    now_ms() + i64::try_from(delay.as_millis()).unwrap_or(i64::MAX / 2)
}

/// What the long-running service needs besides a client. Cheap to clone.
#[derive(Clone)]
pub struct ServiceContext {
    /// The Account's database.
    pub pool: SqlitePool,
    /// The app database, only for the upload parallelism.
    pub app_pool: SqlitePool,
    pub hasher: Hasher,
    pub cancellations: FolderCancellations,
    pub availability: FolderAvailability,
    pub progress: ProgressSink,
    pub control: SyncControl,
    pub status: SyncStatusBoard,
    /// The first run waits for it, at most [`START_REFRESH_TIMEOUT`].
    pub start_refresh: StartRefresh,
}

impl ServiceContext {
    /// The context of one run; `sign_outs` is [`SyncControl::sign_outs`] from before `client` was
    /// taken.
    fn with_client(&self, client: Arc<dyn InstanceClient>, sign_outs: u64) -> QueueContext {
        QueueContext {
            pool: self.pool.clone(),
            app_pool: self.app_pool.clone(),
            client: Arc::new(StopsAtSignOut {
                client,
                control: self.control.clone(),
                sign_outs,
            }),
            sign_outs,
            hasher: self.hasher.clone(),
            cancellations: self.cancellations.clone(),
            availability: self.availability.clone(),
            progress: self.progress.clone(),
            control: self.control.clone(),
        }
    }
}

/// The state after a run and how long to wait before the next one. `offline_runs` counts the
/// runs in a row that found the Instance unreachable; it sets the back-off.
fn after_run(outcome: &RunOutcome, offline_runs: &mut u32) -> (SyncStatus, Duration) {
    match outcome {
        RunOutcome::Idle(summary) if *offline_runs > 0 && summary.processed == 0 => {
            // Only backed-off files are left: still Offline until one of them gets through.
            (SyncStatus::Offline, IDLE_POLL)
        }
        RunOutcome::Idle(_) => {
            *offline_runs = 0;
            (SyncStatus::Synchronized, IDLE_POLL)
        }
        RunOutcome::ArchiveModeUnknown => {
            *offline_runs = 0;
            (SyncStatus::Synchronized, ARCHIVE_MODE_POLL)
        }
        RunOutcome::Paused(_) => (SyncStatus::Paused, IDLE_POLL),
        RunOutcome::CompanionMode => (SyncStatus::CompanionMode, IDLE_POLL),
        RunOutcome::Interrupted(error, _) => match Interruption::of(error) {
            Some(Interruption::Offline) => {
                *offline_runs = offline_runs.saturating_add(1);
                (SyncStatus::Offline, backoff(*offline_runs))
            }
            Some(Interruption::RateLimited(wait)) => {
                *offline_runs = 0;
                (SyncStatus::Synchronizing, wait)
            }
            Some(Interruption::HttpRefused) => (SyncStatus::HttpRefused, HTTP_REFUSED_DELAY),
            Some(Interruption::ProxyRefused) => (SyncStatus::ProxyRefused, PROXY_REFUSED_DELAY),
            Some(Interruption::ClientCertificate(problem)) => (problem.into(), PROXY_REFUSED_DELAY),
            Some(Interruption::SignInRequired) => (SyncStatus::SignInRequired, IDLE_POLL),
            // The sign-out sets the state shown; the next run finds no client.
            Some(Interruption::SignedOut) => {
                *offline_runs = 0;
                (SyncStatus::Synchronized, IDLE_POLL)
            }
            // Not an error that stops a run; nothing to wait for.
            None => (SyncStatus::Synchronized, IDLE_POLL),
        },
    }
}

/// Runs until its Account stops: first waits for the start refresh (at most
/// [`START_REFRESH_TIMEOUT`]); then, whenever `client_for` gives a client (the Account is signed
/// in), works through the queue; then waits (`after_run`) or until
/// `SyncControl::wake` is called (resume, sign-in). After a 401 nothing runs until
/// `SyncStatusBoard::clear_after_sign_in`.
pub async fn run_service<F, Fut>(service: ServiceContext, client_for: F)
where
    F: Fn() -> Fut,
    Fut: Future<Output = Option<Arc<dyn InstanceClient>>>,
{
    if !service.start_refresh.wait(START_REFRESH_TIMEOUT).await {
        log::warn!(
            "the Instance settings were not refreshed within {} s; Synchronization starts with the stored ones",
            START_REFRESH_TIMEOUT.as_secs()
        );
    }
    let mut offline_runs = 0;
    loop {
        let wait = run_once(&service, &client_for, &mut offline_runs).await;
        service.control.wait(wait).await;
    }
}

async fn run_once<F, Fut>(
    service: &ServiceContext,
    client_for: &F,
    offline_runs: &mut u32,
) -> Duration
where
    F: Fn() -> Fut,
    Fut: Future<Output = Option<Arc<dyn InstanceClient>>>,
{
    let status = &service.status;
    if status.get() == SyncStatus::SignInRequired || service.control.is_signing_out() {
        return IDLE_POLL;
    }
    // Taken before the client, so a sign-out that begins in between stops this run.
    let sign_outs = service.control.sign_outs();
    if service.control.is_paused() {
        // Companion Mode shows while paused too: resuming would not synchronize anything.
        let companion_mode = client_for().await.is_some()
            && check_archive_mode(&service.pool).await == Err(RunOutcome::CompanionMode);
        status.set(if companion_mode {
            SyncStatus::CompanionMode
        } else {
            SyncStatus::Paused
        });
        return IDLE_POLL;
    }
    let Some(client) = client_for().await else {
        return IDLE_POLL;
    };
    let due = local_files::count_due_pending(&service.pool, now_ms())
        .await
        .unwrap_or_default();
    // Held until this run has set the state it ends with.
    let _active =
        (due > 0 && !service.control.signed_out_since(sign_outs)).then(|| status.begin_run());
    let context = service.with_client(client, sign_outs);
    let run = match ask_unknown_archive_mode(&context).await {
        Ok(answered) => {
            if answered {
                *offline_runs = 0;
            }
            run_until_idle(&context).await
        }
        Err(error) => Ok(RunOutcome::Interrupted(error, RunSummary::default())),
    };
    match run {
        // Whatever ended the run, such as a 401 for a revoked API Key, says nothing about the
        // credentials stored now. `SyncEngine::change_credentials` sets the state shown.
        Ok(_) if service.control.signed_out_since(sign_outs) => {
            *offline_runs = 0;
            IDLE_POLL
        }
        Ok(outcome) => {
            let (mut next, wait) = after_run(&outcome, offline_runs);
            // A file counts as synchronized only once Paperless-ngx has stored it.
            if next == SyncStatus::Synchronized
                && local_files::count_awaiting_outcome(&service.pool)
                    .await
                    .unwrap_or_default()
                    > 0
            {
                next = SyncStatus::Synchronizing;
            }
            if matches!(outcome, RunOutcome::Interrupted(..)) {
                log::info!("next attempt in {} s", wait.as_secs());
            }
            status.set(next);
            wait
        }
        Err(error) => {
            log::error!("Synchronization failed: {error}");
            IDLE_POLL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{
        activity::ActivityKind, local_files::LocalFileState, test_app_pool, test_pool, to_ms,
    };
    use crate::instance::fake::{Call, CallKind, FakeInstance};
    use crate::instance::PaperlessAiClient;
    use crate::instance::{CertificateProblem, ChecksumKind};
    use crate::sync::progress::SyncProgress;
    use std::fs;
    use std::sync::Mutex;

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        app_pool: SqlitePool,
        folder_id: i64,
        fake: Arc<FakeInstance>,
        events: Arc<Mutex<Vec<SyncProgress>>>,
        availability: FolderAvailability,
        cancellations: FolderCancellations,
        control: SyncControl,
    }

    impl Fixture {
        async fn new(fake: FakeInstance) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let pool = test_pool().await;
            let folder_id = folders::add_folder(&pool, &dir.path().display().to_string(), None)
                .await
                .unwrap();
            match fake.get_session().await {
                Ok(session) => {
                    let mode = session.archive.unwrap().mode;
                    settings::set(&pool, instance_settings::ARCHIVE_MODE_SETTING, &Some(mode))
                        .await
                        .unwrap();
                }
                // A Paperless-ngx Instance has no session; the sign-in stored its kind.
                Err(_) => {
                    instance_settings::store_kind(&pool, InstanceKind::PaperlessNgx, None).await
                }
            }
            Self {
                dir,
                pool,
                app_pool: test_app_pool().await,
                folder_id,
                fake: Arc::new(fake),
                events: Arc::new(Mutex::new(Vec::new())),
                availability: FolderAvailability::default(),
                cancellations: FolderCancellations::default(),
                control: SyncControl::default(),
            }
        }

        fn context(&self) -> QueueContext {
            let events = self.events.clone();
            QueueContext {
                pool: self.pool.clone(),
                app_pool: self.app_pool.clone(),
                client: self.fake.clone(),
                hasher: Hasher::default(),
                cancellations: self.cancellations.clone(),
                availability: self.availability.clone(),
                progress: Arc::new(move |event| events.lock().unwrap().push(event)),
                control: self.control.clone(),
                sign_outs: self.control.sign_outs(),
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

        /// Writes a file outside every Watched Folder and sends it, as the command does.
        async fn send(&self, elsewhere: &std::path::Path, name: &str, content: &[u8]) {
            let path = elsewhere.join(name);
            fs::write(&path, content).unwrap();
            let paths = vec![path.to_str().unwrap().to_owned()];
            let report = crate::sent_files::send(&self.pool, paths).await.unwrap();
            assert_eq!(report.queued, 1);
        }

        /// The Synchronization fields of each row (not the hash cache hashing fills in).
        #[allow(clippy::type_complexity)]
        async fn outcomes(
            &self,
        ) -> Vec<(
            LocalFileState,
            i64,
            Option<i64>,
            Option<String>,
            Option<i64>,
            Option<String>,
        )> {
            self.rows()
                .await
                .into_iter()
                .map(|row| {
                    (
                        row.state,
                        row.attempts,
                        row.next_attempt_at,
                        row.failure_reason,
                        row.linked_document_id,
                        row.last_uploaded_sha256,
                    )
                })
                .collect()
        }

        fn service(&self, status: SyncStatusBoard) -> ServiceContext {
            let context = self.context();
            ServiceContext {
                pool: context.pool,
                app_pool: context.app_pool,
                hasher: context.hasher,
                cancellations: context.cancellations,
                availability: context.availability,
                progress: context.progress,
                control: context.control,
                status,
                start_refresh: StartRefresh::finished(),
            }
        }

        /// Starts the service with the fake as client.
        fn spawn_service(&self, status: SyncStatusBoard) -> tokio::task::JoinHandle<()> {
            self.spawn_service_after(status, StartRefresh::finished())
        }

        /// Starts the service with the fake as client while `signed_in` holds.
        fn spawn_service_while(
            &self,
            status: SyncStatusBoard,
            signed_in: Arc<std::sync::atomic::AtomicBool>,
        ) -> tokio::task::JoinHandle<()> {
            let client: Arc<dyn InstanceClient> = self.fake.clone();
            tokio::spawn(run_service(self.service(status), move || {
                let client = client.clone();
                let signed_in = signed_in.load(std::sync::atomic::Ordering::SeqCst);
                async move { signed_in.then_some(client) }
            }))
        }

        /// Starts the service with the fake as client; its first run waits for `start`.
        fn spawn_service_after(
            &self,
            status: SyncStatusBoard,
            start: StartRefresh,
        ) -> tokio::task::JoinHandle<()> {
            let client: Arc<dyn InstanceClient> = self.fake.clone();
            let service = ServiceContext {
                start_refresh: start,
                ..self.service(status)
            };
            tokio::spawn(run_service(service, move || {
                let client = client.clone();
                async move { Some(client) }
            }))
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
        assert_eq!(upload_parallelism(&fixture.app_pool).await, 3);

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
        // The same in bytes, which never go back.
        let bytes = rows.iter().map(|row| row.size).sum::<i64>() as u64;
        assert_eq!((last.done_bytes, last.total_bytes), (bytes, bytes));
        assert!(events.iter().all(|event| event.total_bytes == bytes));
        assert!(events.is_sorted_by_key(|event| event.done_bytes));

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
            settings::set(&fixture.app_pool, UPLOAD_PARALLELISM_SETTING, &setting)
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
        let pool = test_app_pool().await;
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
    async fn a_paperless_ai_that_now_reports_companion_mode_stops_synchronization() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(3).await;
        let before = fixture.outcomes().await;
        // The start check: the session now says the archive is Paperless-ngx.
        let switched = FakeInstance::builtin().with_session_archive_mode(ArchiveMode::Paperless);
        instance_settings::refresh(&fixture.pool, &switched).await;

        assert_eq!(
            run_until_idle(&fixture.context()).await.unwrap(),
            RunOutcome::CompanionMode
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        assert_eq!(fixture.fake.call_count(CallKind::FindDocumentByChecksum), 0);
        assert_eq!(fixture.outcomes().await, before);

        let status = SyncStatusBoard::default();
        let service = fixture.spawn_service(status.clone());
        wait_for("companion mode", Duration::from_secs(3), || {
            status.get() == SyncStatus::CompanionMode
        })
        .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        service.abort();
    }

    #[tokio::test]
    async fn a_queued_file_that_became_a_link_is_forgotten_and_not_uploaded() {
        use crate::watched_folders::admission::test_links::move_behind_link;
        for fake in [FakeInstance::builtin, || FakeInstance::ngx(10)] {
            for moved in ["batch/000.pdf", "batch"] {
                let fixture = Fixture::new(fake()).await;
                fixture.add_many(1).await;
                let outside = tempfile::tempdir().unwrap();
                if !move_behind_link(&fixture.dir.path().join(moved), outside.path()) {
                    continue;
                }

                run_until_idle(&fixture.context()).await.unwrap();

                assert_eq!(fixture.fake.call_count(CallKind::Upload), 0, "{moved}");
                assert!(fixture.rows().await.is_empty(), "{moved}");
                assert!(outside.path().read_dir().unwrap().next().is_some());
            }
        }
    }

    #[tokio::test]
    async fn a_refused_http_address_stops_the_run_and_leaves_the_rows_alone() {
        for (fake, refused_call) in [
            (FakeInstance::builtin(), CallKind::Upload),
            (FakeInstance::ngx(9), CallKind::FindDocumentByChecksum),
        ] {
            let fixture = Fixture::new(fake).await;
            fixture.add_many(1).await;
            let before = fixture.outcomes().await;
            let refused = InstanceError::HttpRefused {
                host: "nas.example.com".into(),
            };
            fixture.fake.fail_next(refused_call, refused.clone());

            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(
                outcome,
                RunOutcome::Interrupted(refused, RunSummary::default())
            );
            assert_eq!(
                after_run(&outcome, &mut 0),
                (SyncStatus::HttpRefused, HTTP_REFUSED_DELAY)
            );
            assert_eq!(fixture.outcomes().await, before);

            // Local again: the same row is due at once and goes through.
            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert!(
                matches!(outcome, RunOutcome::Idle(summary) if summary.uploaded == 1),
                "{outcome:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_refusing_proxy_stops_the_run_and_leaves_the_rows_alone() {
        let proxy = || InstanceError::ProxyRefused { status: 302 };
        let certificate = || InstanceError::ClientCertificate(CertificateProblem::Expired);
        let lookup = CallKind::FindDocumentByChecksum;
        for (fake, refused_call, refused, status) in [
            (
                FakeInstance::builtin(),
                CallKind::Upload,
                proxy(),
                SyncStatus::ProxyRefused,
            ),
            (
                FakeInstance::ngx(9),
                lookup,
                proxy(),
                SyncStatus::ProxyRefused,
            ),
            (
                FakeInstance::builtin(),
                CallKind::Upload,
                certificate(),
                SyncStatus::ClientCertificateExpired,
            ),
        ] {
            let fixture = Fixture::new(fake).await;
            fixture.add_many(1).await;
            let before = fixture.outcomes().await;
            fixture.fake.fail_next(refused_call, refused.clone());

            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(
                outcome,
                RunOutcome::Interrupted(refused, RunSummary::default())
            );
            assert_eq!(after_run(&outcome, &mut 0), (status, PROXY_REFUSED_DELAY));
            assert_eq!(fixture.outcomes().await, before);

            // The proxy lets it through again: the same row is due at once and goes through.
            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert!(
                matches!(outcome, RunOutcome::Idle(summary) if summary.uploaded == 1),
                "{outcome:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_service_shows_a_refused_http_address_and_goes_on_when_woken() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(1).await;
        fixture.fake.fail_next(
            CallKind::Upload,
            InstanceError::HttpRefused {
                host: "nas.example.com".into(),
            },
        );
        let status = SyncStatusBoard::default();
        let service = fixture.spawn_service(status.clone());
        wait_for("http refused", Duration::from_secs(3), || {
            status.get() == SyncStatus::HttpRefused
        })
        .await;

        fixture.control.wake();
        wait_for("synchronized", Duration::from_secs(3), || {
            status.get() == SyncStatus::Synchronized
        })
        .await;
        assert_eq!(fixture.fake.documents().len(), 1);
        service.abort();
    }

    #[tokio::test]
    async fn the_first_run_waits_for_the_start_refresh_that_finds_companion_mode() {
        for paused in [false, true] {
            // The last app run stored the Built-in Archive.
            let fixture = Fixture::new(FakeInstance::builtin()).await;
            fixture.add_many(3).await;
            let before = fixture.outcomes().await;
            if paused {
                fixture.control.pause(&fixture.pool).await.unwrap();
            }
            let initial = if paused {
                SyncStatus::Paused
            } else {
                SyncStatus::Synchronized
            };
            let status = SyncStatusBoard::with_initial(initial, Arc::new(|_| {}));
            let start = StartRefresh::pending();
            let calls = fixture.fake.calls();
            let service = fixture.spawn_service_after(status.clone(), start.clone());

            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(fixture.fake.calls(), calls, "paused: {paused}");
            assert_eq!(status.get(), initial, "paused: {paused}");

            // The start refresh: the session now says the archive is Paperless-ngx.
            let switched =
                FakeInstance::builtin().with_session_archive_mode(ArchiveMode::Paperless);
            instance_settings::refresh(&fixture.pool, &switched).await;
            start.finish();

            wait_for("companion mode", Duration::from_secs(3), || {
                status.get() == SyncStatus::CompanionMode
            })
            .await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(
                fixture.fake.call_count(CallKind::Upload),
                0,
                "paused: {paused}"
            );
            assert_eq!(fixture.outcomes().await, before, "paused: {paused}");
            service.abort();
        }
    }

    #[tokio::test]
    async fn paused_without_companion_mode_stays_paused() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(1).await;
        fixture.control.pause(&fixture.pool).await.unwrap();
        let status = SyncStatusBoard::default();
        let service = fixture.spawn_service(status.clone());
        wait_for("paused", Duration::from_secs(3), || {
            status.get() == SyncStatus::Paused
        })
        .await;
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        service.abort();
    }

    #[tokio::test]
    async fn a_paperless_ngx_upgraded_to_3_since_the_last_run_gets_sha256_and_document_versions() {
        // The client starts from the API version the last run stored (9); the server now
        // speaks 10.
        let fixture = Fixture::new(FakeInstance::ngx(9)).await;
        instance_settings::store_kind(&fixture.pool, InstanceKind::PaperlessNgx, Some(9)).await;
        fixture.fake.upgrade_ngx(10);
        assert_eq!(fixture.fake.capabilities(), Capabilities::paperless_ngx(9));
        let known = fixture.fake.add_document(&sha256_hex(b"known scan"));
        let known_id = fixture.add("known.pdf", b"known scan").await;
        let contract_id = fixture.add("contract.pdf", b"draft").await;

        run_through_outcomes(&fixture).await;

        assert_eq!(fixture.fake.call_count(CallKind::NgxConnect), 1);
        assert!(lookups(&fixture.fake)
            .iter()
            .all(|checksum| checksum.len() == 64));
        let row = local_files::get(&fixture.pool, known_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.state, LocalFileState::Duplicate);
        assert_eq!(row.linked_document_id, Some(known));
        assert_eq!(
            fixture.fake.call_count(CallKind::Upload),
            1,
            "only the new file"
        );

        fixture.add("contract.pdf", b"signed version").await;
        run_through_outcomes(&fixture).await;

        let contract = local_files::get(&fixture.pool, contract_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(contract.state, LocalFileState::Synchronized);
        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 1);
        assert_eq!(
            fixture.fake.call_count(CallKind::Upload),
            1,
            "no new Document"
        );
    }

    #[tokio::test]
    async fn a_paperless_ngx_upgraded_while_the_app_runs_is_noticed_at_the_next_run() {
        let fixture = Fixture::new(FakeInstance::ngx(9)).await;
        let first = fixture.add("first.pdf", b"on 2.x").await;
        run_through_outcomes(&fixture).await;
        assert!(lookups(&fixture.fake)
            .iter()
            .all(|checksum| checksum.len() == 32));
        let first_document = fixture.fake.documents()[0].id;

        // Upgraded to 3.x; the client (kept between runs) still agreed on API 9.
        fixture.fake.upgrade_ngx(10);
        let known = fixture.fake.add_document(&sha256_hex(b"stored on 3.x"));
        let second = fixture.add("second.pdf", b"stored on 3.x").await;
        fixture.add("first.pdf", b"changed on 3.x").await;
        run_through_outcomes(&fixture).await;

        assert_eq!(fixture.fake.capabilities(), Capabilities::paperless_ngx(10));
        let row = local_files::get(&fixture.pool, second)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.state, LocalFileState::Duplicate, "found by its SHA-256");
        assert_eq!(row.linked_document_id, Some(known));
        assert!(fixture.fake.calls().contains(&Call::UploadVersion {
            document_id: first_document,
            filename: "first.pdf".into(),
            comment: crate::instance::VERSION_COMMENT.into(),
        }));
        let row = local_files::get(&fixture.pool, first)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.linked_document_id, Some(first_document));
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
    }

    #[tokio::test]
    async fn a_run_that_cannot_ask_what_the_instance_offers_sends_nothing() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"scan").await;
        fixture.fake.fail_next(
            CallKind::NgxConnect,
            InstanceError::Network("offline".into()),
        );

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(
            matches!(
                outcome,
                RunOutcome::Interrupted(InstanceError::Network(_), _)
            ),
            "{outcome:?}"
        );
        assert_eq!(fixture.fake.call_count(CallKind::FindDocumentByChecksum), 0);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);

        // Nothing due: no request at all.
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let calls = fixture.fake.calls();
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.calls(), calls);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_401_for_replaced_credentials_does_not_ask_to_sign_in_again() {
        let fixture =
            Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(300)))
                .await;
        fixture.add("a.pdf", b"a").await;
        fixture.fake.fail_next(
            CallKind::Upload,
            InstanceError::Unauthorized {
                code: None,
                message: None,
            },
        );
        let status = SyncStatusBoard::default();
        let service = fixture.service(status.clone());
        let client: Arc<dyn InstanceClient> = fixture.fake.clone();
        let run = tokio::spawn(async move {
            let client_for = || {
                let client = client.clone();
                async move { Some(client) }
            };
            run_once(&service, &client_for, &mut 0).await
        });
        wait_for("an upload", Duration::from_secs(5), || {
            fixture.fake.most_uploads_in_flight() == 1
        })
        .await;

        // Another sign-in replaces the credentials while the upload waits for its answer.
        drop(fixture.control.begin_sign_out());
        run.await.unwrap();
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        assert_ne!(status.get(), SyncStatus::SignInRequired);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_out_during_a_block_stops_it_and_sends_nothing_more() {
        use crate::sync::SyncEngine;
        use std::sync::atomic::{AtomicBool, Ordering};

        let fixture =
            Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(30)))
                .await;
        fixture.add_many(40).await;
        let status = SyncStatusBoard::default();
        let engine = SyncEngine::from_parts(
            fixture.pool.clone(),
            fixture.control.clone(),
            status.clone(),
        );
        let signed_in = Arc::new(AtomicBool::new(true));
        let service = fixture.spawn_service_while(status.clone(), signed_in.clone());
        wait_for("the first uploads", Duration::from_secs(5), || {
            fixture.fake.call_count(CallKind::Upload) >= 3
        })
        .await;
        assert_eq!(status.get(), SyncStatus::Synchronizing);

        let fake = fixture.fake.clone();
        engine
            .change_credentials(async {
                // Running files have finished; while the credentials are removed nothing starts.
                let calls = fake.calls().len();
                tokio::time::sleep(Duration::from_millis(200)).await;
                assert_eq!(fake.calls().len(), calls, "a call during the sign-out");
                signed_in.store(false, Ordering::SeqCst);
                Ok::<_, std::convert::Infallible>(())
            })
            .await
            .unwrap();

        let calls = fixture.fake.calls().len();
        let uploads = fixture.fake.call_count(CallKind::Upload);
        assert!(uploads < 40, "the block was stopped: {uploads}");
        assert_eq!(status.get(), SyncStatus::Synchronized);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            fixture.fake.calls().len(),
            calls,
            "a call after the sign-out"
        );
        assert_eq!(status.get(), SyncStatus::Synchronized);
        // The files not sent stay as they were: pending, not failed, not charged an attempt.
        let rows = fixture.rows().await;
        assert_eq!(
            rows.iter()
                .filter(|row| row.state == LocalFileState::Synchronized)
                .count(),
            uploads
        );
        assert!(rows
            .iter()
            .filter(|row| row.state != LocalFileState::Synchronized)
            .all(|row| row.state == LocalFileState::Pending
                && row.attempts == 0
                && row.failure_reason.is_none()));
        service.abort();
    }

    #[tokio::test]
    async fn the_client_of_a_run_refuses_every_call_after_a_sign_out() {
        let fake = Arc::new(FakeInstance::ngx(10));
        let control = SyncControl::default();
        let client = StopsAtSignOut {
            client: fake.clone(),
            control: control.clone(),
            sign_outs: control.sign_outs(),
        };
        assert_eq!(client.find_document_by_checksum("abc").await, Ok(None));
        let _signing_out = control.begin_sign_out();
        let calls = fake.calls();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        fs::write(&path, b"scan").unwrap();
        let file = UploadFile {
            path: &path,
            filename: "scan.pdf",
            sha256: "abc",
            tag: None,
        };
        assert_eq!(client.upload(&file).await, Err(InstanceError::SignedOut));
        assert_eq!(
            client.upload_version(1, &path, "scan.pdf", "comment").await,
            Err(InstanceError::SignedOut)
        );
        assert_eq!(
            client.find_document_by_checksum("abc").await,
            Err(InstanceError::SignedOut)
        );
        assert_eq!(
            client.refresh_capabilities().await,
            Err(InstanceError::SignedOut)
        );
        let tasks = client
            .upload_tasks()
            .expect("Paperless-ngx answers with tasks");
        assert_eq!(
            tasks.upload_outcome("task-1").await,
            Err(InstanceError::SignedOut)
        );
        assert_eq!(fake.calls(), calls, "nothing reached the Instance");
    }

    #[tokio::test]
    async fn after_moving_to_paperless_ngx_earlier_uploads_are_duplicates() {
        // Synchronized with the Paperless-AI Instance first.
        let paperless_ai = Fixture::new(FakeInstance::builtin()).await;
        let contents: Vec<Vec<u8>> = (0..3).map(|n| format!("scan {n}").into_bytes()).collect();
        for (n, content) in contents.iter().enumerate() {
            paperless_ai.add(&format!("scan-{n}.pdf"), content).await;
        }
        run_until_idle(&paperless_ai.context()).await.unwrap();
        assert_eq!(paperless_ai.fake.documents().len(), 3);

        // Its archive moved to Paperless-ngx 3.x, which now holds those Documents. Signing in to it
        // is another Account with its own, empty database; the checksum lookup finds every file.
        let ngx = Fixture::new(FakeInstance::ngx(10)).await;
        for (n, content) in contents.iter().enumerate() {
            ngx.fake.add_document(&sha256_hex(content));
            ngx.add(&format!("scan-{n}.pdf"), content).await;
        }
        run_until_idle(&ngx.context()).await.unwrap();

        assert_eq!(ngx.fake.call_count(CallKind::Upload), 0);
        assert_eq!(ngx.fake.call_count(CallKind::FindDocumentByChecksum), 3);
        let rows = ngx.rows().await;
        assert_eq!(rows.len(), 3);
        assert!(rows
            .iter()
            .all(|row| row.state == LocalFileState::Duplicate && row.linked_document_id.is_some()));
    }

    #[tokio::test]
    async fn sent_files_go_through_the_queue_of_both_kinds_of_instance() {
        for fake in [
            FakeInstance::builtin(),
            FakeInstance::ngx(9),
            FakeInstance::ngx(10),
        ] {
            let checksum: fn(&[u8]) -> String = if fake.capabilities().checksum == ChecksumKind::Md5
            {
                md5_hex
            } else {
                sha256_hex
            };
            let known = fake.add_document(&checksum(b"known"));
            let fixture = Fixture::new(fake).await;
            let elsewhere = tempfile::tempdir().unwrap();
            fixture.send(elsewhere.path(), "new.pdf", b"new").await;
            fixture.send(elsewhere.path(), "known.pdf", b"known").await;

            run_through_outcomes(&fixture).await;

            // The lookup comes first: only the new file is uploaded.
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            let mut activity = crate::db::activity::list(&fixture.pool).await.unwrap();
            activity.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
            assert_eq!(activity.len(), 2);
            assert_eq!(activity[0].kind, ActivityKind::Duplicate);
            assert_eq!(activity[0].document_id, Some(known));
            assert_eq!(activity[1].kind, ActivityKind::Uploaded);
            let sent_from = elsewhere.path().display().to_string();
            assert!(activity.iter().all(|entry| entry.folder_path == sent_from));

            // Changed later: nothing happens until it is sent again, then it is a Document of its own.
            fs::write(elsewhere.path().join("new.pdf"), b"another letter").unwrap();
            run_through_outcomes(&fixture).await;
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            fixture
                .send(elsewhere.path(), "new.pdf", b"another letter")
                .await;
            run_through_outcomes(&fixture).await;
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
            assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 0);
        }
    }

    #[tokio::test]
    async fn a_sent_file_is_never_a_document_version() {
        // Sent again with new content while Paperless-ngx still works on the first upload.
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let elsewhere = tempfile::tempdir().unwrap();
        fixture.send(elsewhere.path(), "scan.pdf", b"one").await;
        run_until_idle(&fixture.context()).await.unwrap();
        fixture.send(elsewhere.path(), "scan.pdf", b"another").await;

        run_through_outcomes(&fixture).await;
        run_through_outcomes(&fixture).await;

        assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 0);
    }

    #[tokio::test]
    async fn a_sent_file_sent_again_during_its_upload_is_uploaded_with_its_new_content() {
        let refused = UploadResult {
            status: crate::instance::UploadStatus::Rejected,
            document_id: None,
            document_ids: Vec::new(),
            duplicate_copy: None,
            reason: None,
            failure_code: None,
            tag_refused: false,
        };
        for first_answer in [None, Some(refused)] {
            let refused = first_answer.is_some();
            let fake = FakeInstance::builtin().with_answer_delay(Duration::from_millis(300));
            if let Some(answer) = first_answer {
                fake.answer_next_upload(answer);
            }
            let fixture = Fixture::new(fake).await;
            let elsewhere = tempfile::tempdir().unwrap();
            fixture.send(elsewhere.path(), "scan.pdf", b"draft").await;

            let context = fixture.context();
            let (outcome, ()) = tokio::join!(run_until_idle(&context), async {
                while fixture.fake.call_count(CallKind::Upload) == 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                fixture
                    .send(elsewhere.path(), "scan.pdf", b"the final text")
                    .await;
            });
            outcome.unwrap();

            assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
            let stored: Vec<_> = fixture
                .fake
                .documents()
                .into_iter()
                .filter_map(|document| document.sha256)
                .collect();
            assert!(stored.contains(&sha256_hex(b"the final text")));
            assert_eq!(stored.contains(&sha256_hex(b"draft")), !refused);
            let failed = crate::problems::list(&fixture.pool).await.unwrap();
            assert!(failed.is_empty());
        }
    }

    #[tokio::test]
    async fn a_sent_file_that_changes_before_its_upload_is_sent_as_it_is_now() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let elsewhere = tempfile::tempdir().unwrap();
        fixture.send(elsewhere.path(), "scan.pdf", b"one").await;
        fs::write(elsewhere.path().join("scan.pdf"), b"the final text").unwrap();

        run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(fixture.fake.documents().len(), 1);
        assert_eq!(lookups(&fixture.fake), [sha256_hex(b"the final text")]);
    }

    #[tokio::test]
    async fn a_sent_file_that_is_gone_is_a_failed_synchronization_the_user_can_retry_or_forget() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let elsewhere = tempfile::tempdir().unwrap();
        fixture.send(elsewhere.path(), "scan.pdf", b"one").await;
        fs::remove_file(elsewhere.path().join("scan.pdf")).unwrap();

        run_until_idle(&fixture.context()).await.unwrap();

        let failed = crate::problems::list(&fixture.pool).await.unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].watched_folder_id, None);
        assert_eq!(
            failed[0].folder_path,
            elsewhere.path().display().to_string()
        );
        assert_eq!(
            failed[0].reason,
            Some(FailureReason::code(FailureCode::Missing))
        );
        let activity = crate::db::activity::list(&fixture.pool).await.unwrap();
        assert_eq!(activity[0].kind, ActivityKind::Failed);
        let folder = crate::problems::reveal_target(&fixture.pool, failed[0].id)
            .await
            .unwrap();
        assert!(matches!(
            folder,
            Some(crate::problems::RevealTarget::Folder(_))
        ));

        // Back again: a retry sends it.
        fs::write(elsewhere.path().join("scan.pdf"), b"one").unwrap();
        crate::problems::retry(&fixture.pool, None).await.unwrap();
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.documents().len(), 1);

        // Only a failed Sent File can be forgotten.
        let forget = |id| crate::problems::forget_sent(&fixture.pool, id);
        assert!(!forget(failed[0].id).await.unwrap());
        let watched = fixture.add("watched.pdf", b"watched").await;
        for id in [watched, failed[0].id] {
            let reason = FailureReason::code(FailureCode::Rejected);
            local_files::mark_failed(&fixture.pool, id, &reason)
                .await
                .unwrap();
        }
        assert!(!forget(watched).await.unwrap());
        assert!(forget(failed[0].id).await.unwrap());
        assert_eq!(crate::problems::list(&fixture.pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_sent_file_waits_while_paused_or_offline() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let elsewhere = tempfile::tempdir().unwrap();
        fixture.send(elsewhere.path(), "scan.pdf", b"one").await;

        fixture.control.pause(&fixture.pool).await.unwrap();
        run_until_idle(&fixture.context()).await.unwrap();
        assert!(fixture.fake.documents().is_empty());

        fixture.control.resume(&fixture.pool).await.unwrap();
        fixture.fake.set_offline(true);
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(local_files::count_failed(&fixture.pool).await.unwrap(), 0);

        fixture.fake.set_offline(false);
        local_files::make_all_due(&fixture.pool).await;
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.documents().len(), 1);
    }

    fn md5_hex(content: &[u8]) -> String {
        format!("{:x}", <md5::Md5 as md5::Digest>::digest(content))
    }

    fn sha256_hex(content: &[u8]) -> String {
        format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(content))
    }

    /// The checksums the fake was asked for, in order.
    fn lookups(fake: &FakeInstance) -> Vec<String> {
        fake.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::FindDocumentByChecksum { checksum } => Some(checksum),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_first_synchronization_of_archived_files_asks_ngx_3_by_list_pages() {
        const FILES: usize = 120;
        let fixture = Fixture::new(FakeInstance::ngx(10).with_page_size(50)).await;
        for n in 0..FILES {
            let content = format!("scan {n}");
            fixture.fake.add_document(&sha256_hex(content.as_bytes()));
            fixture.add(&format!("{n}.pdf"), content.as_bytes()).await;
        }
        let context = QueueContext {
            client: Arc::new(crate::remote_index::PaperlessNgxInstance::new(
                fixture.fake.clone(),
                fixture.pool.clone(),
            )),
            ..fixture.context()
        };

        let outcome = run_until_idle(&context).await.unwrap();

        assert_eq!(
            outcome,
            RunOutcome::Idle(RunSummary {
                processed: FILES,
                duplicates: FILES,
                ..RunSummary::default()
            })
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        assert_eq!(fixture.fake.call_count(CallKind::ListDocuments), 3);
        // The first few lookups, before the index pays off.
        assert_eq!(lookups(&fixture.fake).len(), 25);
    }

    #[tokio::test]
    async fn paperless_ngx_is_asked_by_sha256_on_3_and_md5_on_2() {
        for (api_version, checksum_of) in [(10, sha256_hex as fn(&[u8]) -> String), (9, md5_hex)] {
            let fixture = Fixture::new(FakeInstance::ngx(api_version)).await;
            fixture.add("known.pdf", b"already archived").await;
            let existing = fixture.fake.add_document(&checksum_of(b"already archived"));

            let outcome = run_until_idle(&fixture.context()).await.unwrap();

            assert_eq!(
                outcome,
                RunOutcome::Idle(RunSummary {
                    processed: 1,
                    duplicates: 1,
                    ..RunSummary::default()
                }),
                "API {api_version}"
            );
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
            assert_eq!(
                lookups(&fixture.fake),
                vec![checksum_of(b"already archived")],
                "API {api_version}"
            );
            let row = &fixture.rows().await[0];
            assert_eq!(row.state, LocalFileState::Duplicate);
            assert_eq!(row.linked_document_id, Some(existing));
            // SHA-256 stays the identity of the content.
            assert_eq!(row.sha256, Some(sha256_hex(b"already archived")));
        }
    }

    #[tokio::test]
    async fn the_lookup_is_made_only_for_files_that_would_be_uploaded() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"uploaded before").await;
        let sha256 = sha256_hex(b"uploaded before");
        local_files::mark_synchronized(&fixture.pool, id, Some(5), &sha256)
            .await
            .unwrap();
        // The file is pending again with the same content (e.g. its mtime was touched).
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        local_files::upsert_discovered(
            &fixture.pool,
            fixture.folder_id,
            "scan.pdf",
            row.size,
            row.mtime + 1,
        )
        .await
        .unwrap();
        let path = fixture.dir.path().join("scan.pdf");
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_millis((row.mtime + 1) as u64))
            .unwrap();

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert_eq!(
            outcome,
            RunOutcome::Idle(RunSummary {
                processed: 1,
                skipped: 1,
                ..RunSummary::default()
            })
        );
        assert!(lookups(&fixture.fake).is_empty());
    }

    #[tokio::test]
    async fn a_lookup_that_does_not_get_through_never_uploads() {
        // Offline: the run stops, the file is due again after the back-off.
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"fresh").await;
        fixture.fake.fail_next(
            CallKind::FindDocumentByChecksum,
            InstanceError::Network("offline".into()),
        );
        let outcome = run_until_idle(&fixture.context()).await.unwrap();
        assert!(
            matches!(
                outcome,
                RunOutcome::Interrupted(InstanceError::Network(_), _)
            ),
            "{outcome:?}"
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        assert!(row.next_attempt_at.is_some_and(|due| due > now_ms()));

        // Any other answer: the file is put aside with the back-off; the run does not stop.
        let fixture = Fixture::new(FakeInstance::ngx(9)).await;
        let id = fixture.add("odd.pdf", b"odd").await;
        fixture.fake.fail_next(
            CallKind::FindDocumentByChecksum,
            InstanceError::Other("Paperless-ngx sent an answer the app cannot read".into()),
        );
        let outcome = run_until_idle(&fixture.context()).await.unwrap();
        assert!(matches!(outcome, RunOutcome::Idle(_)), "{outcome:?}");
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        assert!(row.next_attempt_at.is_some_and(|due| due > now_ms()));
        assert!(row.failure_reason.is_some());
    }

    /// Makes every awaited outcome due now instead of after the poll interval.
    async fn make_polls_due(pool: &SqlitePool) {
        local_files::make_polls_due(pool).await;
    }

    #[tokio::test]
    async fn paperless_ngx_uploads_count_only_once_the_outcome_is_known() {
        for api in [9, 10] {
            let fixture = Fixture::new(FakeInstance::ngx(api).with_pending_polls(1)).await;
            let id = fixture.add("scan.pdf", b"new scan").await;

            // The upload answers a task: the file waits in the queue.
            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(
                outcome,
                RunOutcome::Idle(RunSummary {
                    uploaded: 1,
                    ..RunSummary::default()
                }),
                "API {api}"
            );
            let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Pending);
            assert!(row.task_id.is_some());

            // Not due yet: nothing is asked, nothing uploaded again.
            run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 0);

            // Still pending at the first poll, stored at the second.
            make_polls_due(&fixture.pool).await;
            run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(
                local_files::get(&fixture.pool, id)
                    .await
                    .unwrap()
                    .unwrap()
                    .state,
                LocalFileState::Pending
            );
            make_polls_due(&fixture.pool).await;
            let outcome = run_until_idle(&fixture.context()).await.unwrap();
            assert_eq!(
                outcome,
                RunOutcome::Idle(RunSummary {
                    processed: 1,
                    ..RunSummary::default()
                })
            );
            let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Synchronized, "API {api}");
            assert_eq!(row.linked_document_id, Some(fixture.fake.documents()[0].id));
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 2);
        }
    }

    /// Runs until the awaited outcomes are recorded (Paperless-ngx answers every upload later).
    async fn run_through_outcomes(fixture: &Fixture) {
        run_until_idle(&fixture.context()).await.unwrap();
        while local_files::count_awaiting_outcome(&fixture.pool)
            .await
            .unwrap()
            > 0
        {
            make_polls_due(&fixture.pool).await;
            run_until_idle(&fixture.context()).await.unwrap();
        }
    }

    /// The Activity log as (kind, Document), oldest first.
    async fn activity_kinds(
        fixture: &Fixture,
    ) -> Vec<(crate::db::activity::ActivityKind, Option<i64>)> {
        let mut entries: Vec<_> = crate::db::activity::list(&fixture.pool)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| (entry.kind, entry.document_id))
            .collect();
        entries.reverse();
        entries
    }

    #[tokio::test]
    async fn paperless_ngx_3_a_changed_file_becomes_a_version_of_its_document() {
        use crate::db::activity::ActivityKind;
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("contract.pdf", b"draft").await;
        run_through_outcomes(&fixture).await;
        let document = fixture.fake.documents()[0].id;

        fixture.add("contract.pdf", b"signed version").await;
        run_until_idle(&fixture.context()).await.unwrap();

        // Sent as a version of the Linked Document; the outcome is awaited as for any upload.
        assert!(fixture.fake.calls().contains(&Call::UploadVersion {
            document_id: document,
            filename: "contract.pdf".into(),
            comment: crate::instance::VERSION_COMMENT.into(),
        }));
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        assert_eq!(row.task_version_of, Some(document));

        run_through_outcomes(&fixture).await;

        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        // Linked to the Document, not to the version row the task names.
        assert_eq!(row.linked_document_id, Some(document));
        assert_eq!(
            row.last_uploaded_sha256,
            Some(sha256_hex(b"signed version"))
        );
        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 1, "no new Document");
        assert_eq!(documents[0].versions, 2);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        assert_eq!(
            activity_kinds(&fixture).await,
            vec![
                (ActivityKind::Uploaded, Some(document)),
                (ActivityKind::VersionUploaded, Some(document)),
            ]
        );

        // The same content is not sent again.
        run_through_outcomes(&fixture).await;
        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 1);
    }

    #[tokio::test]
    async fn paperless_ngx_3_a_deleted_linked_document_uploads_the_file_as_new() {
        use crate::db::activity::ActivityKind;
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("contract.pdf", b"draft").await;
        run_through_outcomes(&fixture).await;
        let old = fixture.fake.documents()[0].id;
        assert!(fixture.fake.delete_document(old));

        fixture.add("contract.pdf", b"signed version").await;
        run_through_outcomes(&fixture).await;

        assert_eq!(
            fixture.fake.call_count(CallKind::UploadVersion),
            1,
            "answered 404"
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 1);
        let new = documents[0].id;
        assert_ne!(new, old);
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(row.linked_document_id, Some(new));
        assert_eq!(row.task_version_of, None);
        assert_eq!(
            activity_kinds(&fixture).await,
            vec![
                (ActivityKind::Uploaded, Some(old)),
                (ActivityKind::Uploaded, Some(new)),
            ]
        );
    }

    #[tokio::test]
    async fn paperless_ngx_2_a_changed_file_becomes_a_new_document_and_the_old_one_stays() {
        use crate::db::activity::ActivityKind;
        let fixture = Fixture::new(FakeInstance::ngx(9)).await;
        let id = fixture.add("contract.pdf", b"draft").await;
        run_through_outcomes(&fixture).await;
        let old = fixture.fake.documents()[0].id;

        fixture.add("contract.pdf", b"signed version").await;
        run_through_outcomes(&fixture).await;

        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 0);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 2, "the old Linked Document stays");
        assert!(documents.iter().any(|document| document.id == old));
        let new = documents
            .iter()
            .map(|document| document.id)
            .find(|d| *d != old)
            .unwrap();
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(row.linked_document_id, Some(new));
        assert_eq!(
            row.last_uploaded_sha256,
            Some(sha256_hex(b"signed version"))
        );
        assert_eq!(
            activity_kinds(&fixture).await,
            vec![
                (ActivityKind::Uploaded, Some(old)),
                (ActivityKind::Uploaded, Some(new)),
            ]
        );
    }

    #[tokio::test]
    async fn paperless_ngx_a_dropped_upload_answer_ends_with_one_document_after_a_restart() {
        for api in [9, 10] {
            let dir = tempfile::tempdir().unwrap();
            let files = dir.path().join("Scans");
            fs::create_dir_all(&files).unwrap();
            let database = crate::db::account_database_path(&dir.path().join("data"), 1);
            let fake = Arc::new(FakeInstance::ngx(api));
            let app_pool = test_app_pool().await;
            let context = |pool: &SqlitePool| QueueContext {
                app_pool: app_pool.clone(),
                pool: pool.clone(),
                client: fake.clone(),
                hasher: Hasher::default(),
                cancellations: FolderCancellations::default(),
                availability: FolderAvailability::default(),
                progress: Arc::new(|_| {}),
                control: SyncControl::default(),
                sign_outs: 0,
            };
            let pool = crate::db::open_account(&database).await.unwrap();
            instance_settings::store_kind(&pool, InstanceKind::PaperlessNgx, Some(api)).await;
            let folder_id = folders::add_folder(&pool, &files.display().to_string(), None)
                .await
                .unwrap();
            let path = files.join("scan.pdf");
            fs::write(&path, b"scanned letter").unwrap();
            let metadata = fs::metadata(&path).unwrap();
            let id = local_files::upsert_discovered(
                &pool,
                folder_id,
                "scan.pdf",
                metadata.len() as i64,
                to_ms(metadata.modified().unwrap()),
            )
            .await
            .unwrap()
            .id;
            // Paperless-ngx takes and stores the file, but the answer is lost.
            fake.drop_next_upload_answer(true);

            let outcome = run_until_idle(&context(&pool)).await.unwrap();

            assert!(
                matches!(
                    outcome,
                    RunOutcome::Interrupted(InstanceError::Network(_), _)
                ),
                "API {api}: {outcome:?}"
            );
            let row = local_files::get(&pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Pending);
            assert_eq!(
                row.upload_started_sha256,
                Some(sha256_hex(b"scanned letter"))
            );
            assert_eq!(row.task_id, None);
            assert_eq!(fake.documents().len(), 1, "stored on the Instance");
            pool.close().await;

            // Restart; the back-off is over.
            let pool = crate::db::open_account(&database).await.unwrap();
            local_files::make_all_due(&pool).await;
            let outcome = run_until_idle(&context(&pool)).await.unwrap();

            assert!(
                matches!(outcome, RunOutcome::Idle(_)),
                "API {api}: {outcome:?}"
            );
            let documents = fake.documents();
            assert_eq!(documents.len(), 1, "API {api}: no second Document");
            assert_eq!(fake.call_count(CallKind::Upload), 1, "API {api}");
            assert_eq!(fake.call_count(CallKind::FindDocumentByChecksum), 2);
            let row = local_files::get(&pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Duplicate);
            assert_eq!(row.linked_document_id, Some(documents[0].id));
            // Counted as this client's upload, so it is never sent again.
            assert_eq!(
                row.last_uploaded_sha256,
                Some(sha256_hex(b"scanned letter"))
            );
            assert_eq!(row.upload_started_sha256, None);
            pool.close().await;
        }
    }

    #[tokio::test]
    async fn paperless_ngx_an_upload_never_taken_is_sent_again_after_a_restart() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"scanned letter").await;
        // The upload was marked as started, then the app died before sending it.
        local_files::mark_upload_started(&fixture.pool, id, &sha256_hex(b"scanned letter"))
            .await
            .unwrap();

        run_through_outcomes(&fixture).await;

        assert_eq!(fixture.fake.call_count(CallKind::FindDocumentByChecksum), 1);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        assert_eq!(fixture.fake.documents().len(), 1);
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(row.upload_started_sha256, None);
    }

    #[tokio::test]
    async fn every_answer_clears_the_upload_started_mark() {
        for fake in [FakeInstance::ngx(10), FakeInstance::builtin()] {
            let fixture = Fixture::new(fake).await;
            let stored = fixture.add("stored.pdf", b"stored").await;
            run_through_outcomes(&fixture).await;
            fixture.fake.fail_next(
                CallKind::Upload,
                InstanceError::UnsupportedFile {
                    reason: "not supported".into(),
                },
            );
            let refused = fixture.add("refused.pdf", b"refused").await;
            run_through_outcomes(&fixture).await;
            for id in [stored, refused] {
                let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
                assert_eq!(row.upload_started_sha256, None, "{}", row.relative_path);
            }
        }
    }

    #[tokio::test]
    async fn pausing_stops_the_poller() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"new scan").await;
        run_until_idle(&fixture.context()).await.unwrap();
        make_polls_due(&fixture.pool).await;

        fixture.control.pause(&fixture.pool).await.unwrap();
        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(matches!(outcome, RunOutcome::Paused(_)), "{outcome:?}");
        assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 0);

        fixture.control.resume(&fixture.pool).await.unwrap();
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 1);
        assert_eq!(
            local_files::get(&fixture.pool, id)
                .await
                .unwrap()
                .unwrap()
                .state,
            LocalFileState::Synchronized
        );
    }

    #[tokio::test]
    async fn the_status_stays_synchronizing_while_an_outcome_is_awaited() {
        let fixture = Fixture::new(FakeInstance::ngx(10).with_pending_polls(u32::MAX)).await;
        fixture.add("scan.pdf", b"new scan").await;
        let status = SyncStatusBoard::default();
        let service = fixture.service(status.clone());
        let client: Arc<dyn InstanceClient> = fixture.fake.clone();
        let client_for = move || {
            let client = client.clone();
            async move { Some(client) }
        };

        run_once(&service, &client_for, &mut 0).await;

        assert_eq!(status.get(), SyncStatus::Synchronizing);
    }

    #[tokio::test]
    async fn an_unreachable_instance_while_polling_interrupts_the_run() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let id = fixture.add("scan.pdf", b"new scan").await;
        run_until_idle(&fixture.context()).await.unwrap();
        make_polls_due(&fixture.pool).await;
        fixture.fake.fail_next(
            CallKind::UploadOutcome,
            InstanceError::Network("offline".into()),
        );

        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(
            matches!(
                outcome,
                RunOutcome::Interrupted(InstanceError::Network(_), _)
            ),
            "{outcome:?}"
        );
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        assert!(row.task_sha256.is_some());
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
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
        settings::set(&fixture.app_pool, UPLOAD_PARALLELISM_SETTING, &1)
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

        // Back online: the other nine go through; the one that failed waits out its back-off.
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.documents().len(), 9);
        let waiting: Vec<_> = fixture
            .rows()
            .await
            .into_iter()
            .filter(|row| row.state == LocalFileState::Pending)
            .collect();
        assert_eq!(waiting.len(), 1);
        local_files::defer(&fixture.pool, waiting[0].id, 0)
            .await
            .unwrap();
        run_until_idle(&fixture.context()).await.unwrap();
        assert_eq!(fixture.fake.documents().len(), 10);
    }

    #[tokio::test]
    async fn network_and_server_errors_back_off_and_never_fail() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let id = fixture.add("scan.pdf", b"x").await;
        let errors = [
            InstanceError::Network("offline".into()),
            InstanceError::Server { status: 502 },
            InstanceError::Network("timeout".into()),
            InstanceError::Server { status: 503 },
            InstanceError::Network("offline".into()),
            InstanceError::Server { status: 500 },
        ];
        let expected_secs = [5, 30, 120, 600, 1800, 1800];
        for (attempt, (error, secs)) in errors.into_iter().zip(expected_secs).enumerate() {
            fixture.fake.fail_next(CallKind::Upload, error.clone());
            let before = now_ms();

            let outcome = run_until_idle(&fixture.context()).await.unwrap();

            assert_eq!(
                outcome,
                RunOutcome::Interrupted(error.clone(), RunSummary::default())
            );
            let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Pending, "{error:?}");
            assert_eq!(row.attempts, attempt as i64 + 1);
            assert_eq!(row.failure_reason, Some(error.to_string()));
            let wait = row.next_attempt_at.unwrap() - before;
            assert!(
                (secs * 1000..secs * 1000 + 2000).contains(&wait),
                "attempt {}: waits {wait} ms, expected {secs} s",
                attempt + 1
            );
            // Not due before the back-off ends.
            assert_eq!(
                run_until_idle(&fixture.context()).await.unwrap(),
                RunOutcome::Idle(RunSummary::default())
            );
            local_files::defer(&fixture.pool, id, 0).await.unwrap();
        }
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 6);

        // Back online: synchronized, the counter reset.
        run_until_idle(&fixture.context()).await.unwrap();
        let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!((row.attempts, row.next_attempt_at), (0, None));
    }

    #[tokio::test]
    async fn rate_limits_and_401_leave_the_rows_unchanged() {
        for error in [
            InstanceError::RateLimited {
                retry_after_secs: Some(7),
            },
            InstanceError::Unauthorized {
                code: None,
                message: Some("API key revoked".into()),
            },
        ] {
            let fixture = Fixture::new(FakeInstance::builtin()).await;
            fixture.add_many(5).await;
            settings::set(&fixture.app_pool, UPLOAD_PARALLELISM_SETTING, &1)
                .await
                .unwrap();
            let before = fixture.outcomes().await;
            fixture.fake.fail_next(CallKind::Upload, error.clone());

            let outcome = run_until_idle(&fixture.context()).await.unwrap();

            assert_eq!(
                outcome,
                RunOutcome::Interrupted(error.clone(), RunSummary::default())
            );
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            assert_eq!(fixture.outcomes().await, before, "{error:?}");
            // While the app waits, the progress still shows them as due.
            let last = fixture.events.lock().unwrap().last().cloned().unwrap();
            assert_eq!((last.done, last.total), (0, 5));
            assert_eq!(last.done_bytes, 0);
            assert!(last.total_bytes > 0);
        }
    }

    #[test]
    fn the_state_after_each_kind_of_run() {
        let summary = |processed| RunSummary {
            processed,
            ..RunSummary::default()
        };
        let offline =
            RunOutcome::Interrupted(InstanceError::Network("down".into()), RunSummary::default());
        let mut offline_runs = 0;

        assert_eq!(
            after_run(&RunOutcome::Idle(summary(3)), &mut offline_runs),
            (SyncStatus::Synchronized, IDLE_POLL)
        );
        assert_eq!(
            after_run(&RunOutcome::Paused(summary(1)), &mut offline_runs),
            (SyncStatus::Paused, IDLE_POLL)
        );

        // Offline: the wait grows with each unreachable run.
        for secs in [5, 30, 120, 600, 1800, 1800] {
            assert_eq!(
                after_run(&offline, &mut offline_runs),
                (SyncStatus::Offline, Duration::from_secs(secs))
            );
        }
        let server =
            RunOutcome::Interrupted(InstanceError::Server { status: 503 }, RunSummary::default());
        assert_eq!(after_run(&server, &mut offline_runs).0, SyncStatus::Offline);
        // Only backed-off files left: still Offline.
        assert_eq!(
            after_run(&RunOutcome::Idle(summary(0)), &mut offline_runs),
            (SyncStatus::Offline, IDLE_POLL)
        );
        // A run that got something through ends it.
        assert_eq!(
            after_run(&RunOutcome::Idle(summary(1)), &mut offline_runs),
            (SyncStatus::Synchronized, IDLE_POLL)
        );
        assert_eq!(offline_runs, 0);
        assert_eq!(
            after_run(&offline, &mut offline_runs),
            (SyncStatus::Offline, Duration::from_secs(5))
        );

        // 429: everything waits Retry-After (default 60 s); not Offline.
        let limited = |retry_after_secs| {
            RunOutcome::Interrupted(
                InstanceError::RateLimited { retry_after_secs },
                RunSummary::default(),
            )
        };
        assert_eq!(
            after_run(&limited(Some(42)), &mut offline_runs),
            (SyncStatus::Synchronizing, Duration::from_secs(42))
        );
        assert_eq!(
            after_run(&limited(None), &mut offline_runs),
            (SyncStatus::Synchronizing, Duration::from_secs(60))
        );

        // 401.
        let unauthorized = RunOutcome::Interrupted(
            InstanceError::Unauthorized {
                code: None,
                message: None,
            },
            RunSummary::default(),
        );
        assert_eq!(
            after_run(&unauthorized, &mut offline_runs).0,
            SyncStatus::SignInRequired
        );
    }

    #[tokio::test]
    async fn a_401_from_paperless_ngx_asks_to_sign_in_again() {
        // A token regenerated in My Profile: the checksum lookup answers 401.
        for api in [9, 10] {
            let fixture = Fixture::new(FakeInstance::ngx(api)).await;
            let id = fixture.add("scan.pdf", b"after a new token").await;
            let unauthorized = InstanceError::Unauthorized {
                code: None,
                message: Some("Invalid token.".into()),
            };
            fixture
                .fake
                .fail_next(CallKind::FindDocumentByChecksum, unauthorized.clone());

            let outcome = run_until_idle(&fixture.context()).await.unwrap();

            assert_eq!(
                outcome,
                RunOutcome::Interrupted(unauthorized, RunSummary::default()),
                "API {api}"
            );
            assert_eq!(after_run(&outcome, &mut 0).0, SyncStatus::SignInRequired);
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 0, "API {api}");
            let row = local_files::get(&fixture.pool, id).await.unwrap().unwrap();
            assert_eq!(row.state, LocalFileState::Pending, "API {api}");
            assert_eq!(row.failure(), None, "API {api}");
        }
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
    async fn the_log_shows_a_whole_run() {
        crate::logging::capture::install();
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("log-run/a.pdf", b"log run a").await;
        fixture.add("log-run/b.pdf", b"log run b").await;
        fixture.add("log-run/c.pdf", b"log run c").await;
        fixture.add("log-run/known.pdf", b"log run known").await;
        fixture.add("log-run/letter.docx", b"office is off").await;
        let known = format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(b"log run known")
        );
        let existing = fixture.fake.add_document(&known);
        crate::remote_index::refresh(&fixture.pool, fixture.fake.as_ref())
            .await
            .unwrap();

        run_until_idle(&fixture.context()).await.unwrap();

        let lines = crate::logging::capture::lines();
        let position = |needle: &str| {
            lines
                .iter()
                .position(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("no line with {needle:?} in {lines:#?}"))
        };
        let folder = FolderPath::parse(fixture.dir.path().to_str().unwrap()).unwrap();
        let file_line = |relative: &str| {
            let path = crate::hashing::absolute_path(&folder, relative)
                .display()
                .to_string();
            let index = position(&path);
            (index, lines[index].clone())
        };
        let start = position("Synchronization started: 5 Local Files due");
        let files = [
            file_line("log-run/a.pdf"),
            file_line("log-run/b.pdf"),
            file_line("log-run/c.pdf"),
            file_line("log-run/known.pdf"),
            file_line("log-run/letter.docx"),
        ];
        let end = position(
            "Synchronization finished: 5 Local Files processed \
             (3 uploaded, 1 Duplicate, 0 skipped, 1 failed)",
        );
        for (index, line) in &files {
            assert!(start < *index && *index < end, "{line} outside the run");
        }
        assert!(
            files[0].1.contains("uploaded as Document"),
            "{}",
            files[0].1
        );
        assert!(
            files[3]
                .1
                .contains(&format!("Duplicate of Document {existing}")),
            "{}",
            files[3].1
        );
        assert!(files[4].1.contains("failed:"), "{}", files[4].1);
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pausing_stops_new_files_and_resuming_finishes_them() {
        let fixture =
            Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(20)))
                .await;
        fixture.add_many(30).await;
        let context = fixture.context();
        let running = tokio::spawn(async move { run_until_idle(&context).await });
        while fixture.fake.call_count(CallKind::Upload) < 3 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }

        fixture.control.pause(&fixture.pool).await.unwrap();
        let outcome = running.await.unwrap().unwrap();

        assert!(matches!(outcome, RunOutcome::Paused(_)), "{outcome:?}");
        assert!(sync_state::get(&fixture.pool).await.unwrap().paused);
        let uploads = fixture.fake.call_count(CallKind::Upload);
        assert!(uploads < 30, "{uploads} uploads after pausing");
        // The files that were running finished; the rest is still pending.
        let rows = fixture.rows().await;
        let synchronized = rows
            .iter()
            .filter(|row| row.state == LocalFileState::Synchronized)
            .count();
        assert_eq!(synchronized, uploads);
        assert_eq!(rows.len() - synchronized, 30 - uploads);
        // A paused run starts nothing.
        assert_eq!(
            run_until_idle(&fixture.context()).await.unwrap(),
            RunOutcome::Paused(RunSummary::default())
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), uploads);

        fixture.control.resume(&fixture.pool).await.unwrap();
        let outcome = run_until_idle(&fixture.context()).await.unwrap();

        assert!(matches!(outcome, RunOutcome::Idle(_)), "{outcome:?}");
        assert_eq!(fixture.fake.documents().len(), 30);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 30);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn resuming_while_uploads_still_run_shows_synchronizing_again() {
        use crate::sync::SyncEngine;

        let fixture =
            Fixture::new(FakeInstance::builtin().with_upload_delay(Duration::from_millis(1500)))
                .await;
        fixture.add_many(6).await;
        let status = SyncStatusBoard::default();
        let engine = SyncEngine::from_parts(
            fixture.pool.clone(),
            fixture.control.clone(),
            status.clone(),
        );
        let service = fixture.spawn_service(status.clone());
        wait_for("the first uploads", Duration::from_secs(5), || {
            // Counted when an upload starts; its call only when it is answered.
            fixture.fake.most_uploads_in_flight() == 3
        })
        .await;

        // The run does not end in between: its uploads are still on their way.
        engine.pause().await.unwrap();
        assert_eq!(status.get(), SyncStatus::Paused);
        engine.resume().await.unwrap();
        assert_eq!(status.get(), SyncStatus::Synchronizing);

        wait_for("the end of the run", Duration::from_secs(10), || {
            status.get() == SyncStatus::Synchronized
        })
        .await;
        assert_eq!(fixture.fake.documents().len(), 6);

        // With no run going on, nothing claims to synchronize.
        engine.pause().await.unwrap();
        engine.resume().await.unwrap();
        assert_eq!(status.get(), SyncStatus::Synchronized);
        service.abort();
    }

    #[tokio::test]
    async fn the_service_wakes_up_on_resume() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("scan.pdf", b"x").await;
        fixture.control.pause(&fixture.pool).await.unwrap();
        let client: Arc<dyn InstanceClient> = fixture.fake.clone();
        let service = tokio::spawn(run_service(
            fixture.service(SyncStatusBoard::default()),
            move || {
                let client = client.clone();
                async move { Some(client) }
            },
        ));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);

        fixture.control.resume(&fixture.pool).await.unwrap();
        // Well before the 5 s poll interval.
        let started = std::time::Instant::now();
        while fixture.fake.documents().is_empty() {
            assert!(started.elapsed() < Duration::from_secs(3), "not woken");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        service.abort();
    }

    /// A small deterministic random source, so a failing crash run can be repeated.
    struct XorShift(u64);

    impl XorShift {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % bound
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn crashes_at_random_points_never_lose_or_duplicate_a_document() {
        const RUNS: u64 = 20;
        const FILES: usize = 200;
        const CRASHES: usize = 3;
        let mut replays = 0;
        for run in 0..RUNS {
            let mut random = XorShift(0x9E37_79B9_7F4A_7C15 ^ (run + 1));
            let dir = tempfile::tempdir().unwrap();
            let files = dir.path().join("Scans");
            let database = crate::db::account_database_path(&dir.path().join("data"), 1);
            // Every upload is stored halfway through and answered later, so a crash can land
            // between "stored on the Instance" and "recorded locally".
            let fake = Arc::new(
                // No index refresh between the crashes: the Idempotency-Key alone must hold.
                FakeInstance::builtin()
                    .with_upload_delay(Duration::from_millis(1))
                    .with_answer_delay(Duration::from_millis(2))
                    .with_stale_checksum_index(),
            );

            let mut pool = crate::db::open_account(&database).await.unwrap();
            fs::create_dir_all(&files).unwrap();
            let folder_id = folders::add_folder(&pool, &files.display().to_string(), None)
                .await
                .unwrap();
            settings::set(
                &pool,
                instance_settings::ARCHIVE_MODE_SETTING,
                &Some(ArchiveMode::Builtin),
            )
            .await
            .unwrap();
            for index in 0..FILES {
                let relative = format!("{index:03}.pdf");
                let path = files.join(&relative);
                fs::write(&path, format!("run {run} document {index}")).unwrap();
                let metadata = fs::metadata(&path).unwrap();
                local_files::upsert_discovered(
                    &pool,
                    folder_id,
                    &relative,
                    metadata.len() as i64,
                    to_ms(metadata.modified().unwrap()),
                )
                .await
                .unwrap();
            }

            let app_pool = test_app_pool().await;
            let start = |pool: &SqlitePool, control: SyncControl| QueueContext {
                app_pool: app_pool.clone(),
                pool: pool.clone(),
                client: fake.clone(),
                hasher: Hasher::default(),
                cancellations: FolderCancellations::default(),
                availability: FolderAvailability::default(),
                progress: Arc::new(|_| {}),
                control,
                sign_outs: 0,
            };
            for _ in 0..CRASHES {
                let context = start(&pool, SyncControl::load(&pool).await.unwrap());
                let running = tokio::spawn(async move { run_until_idle(&context).await });
                tokio::time::sleep(Duration::from_millis(random.below(150))).await;
                // The process dies: the run stops wherever it was, and nothing more reaches the
                // database.
                running.abort();
                let _ = running.await;
                pool.close().await;

                // Restart.
                pool = crate::db::open_account(&database).await.unwrap();
                let rows = local_files::list_for_folder(&pool, folder_id)
                    .await
                    .unwrap();
                assert_eq!(rows.len(), FILES, "run {run}");
                assert!(
                    rows.iter().all(|row| matches!(
                        row.state,
                        LocalFileState::Pending | LocalFileState::Synchronized
                    )),
                    "run {run}: work cut off must be pending again"
                );
            }

            let context = start(&pool, SyncControl::load(&pool).await.unwrap());
            let outcome = run_until_idle(&context).await.unwrap();

            assert!(
                matches!(outcome, RunOutcome::Idle(_)),
                "run {run}: {outcome:?}"
            );
            assert_eq!(fake.documents().len(), FILES, "run {run}");
            let rows = local_files::list_for_folder(&pool, folder_id)
                .await
                .unwrap();
            let mut linked: Vec<i64> = rows
                .iter()
                .map(|row| {
                    // Synchronized, not Duplicate: a resent file got the first answer back.
                    assert_eq!(row.state, LocalFileState::Synchronized, "run {run}");
                    assert_eq!(row.last_uploaded_sha256, row.sha256, "run {run}");
                    let document = fake.document(row.linked_document_id.unwrap()).unwrap();
                    assert_eq!(document.sha256, row.sha256, "run {run}");
                    document.id
                })
                .collect();
            linked.sort_unstable();
            linked.dedup();
            assert_eq!(linked.len(), FILES, "run {run}");
            replays += fake.idempotent_replays();
            pool.close().await;
        }
        // The crashes did land between storing and recording.
        assert!(replays > 0, "no upload was ever resent");
    }

    async fn wait_for(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < timeout, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_401_stops_the_service_until_the_user_signs_in_again() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(3).await;
        let before = fixture.outcomes().await;
        let status = SyncStatusBoard::default();
        fixture.fake.fail_next(
            CallKind::Upload,
            InstanceError::Unauthorized {
                code: None,
                message: None,
            },
        );
        settings::set(&fixture.app_pool, UPLOAD_PARALLELISM_SETTING, &1)
            .await
            .unwrap();
        let service = fixture.spawn_service(status.clone());

        wait_for("sign-in required", Duration::from_secs(3), || {
            status.get() == SyncStatus::SignInRequired
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
        assert_eq!(fixture.outcomes().await, before);
        assert!(fixture.fake.documents().is_empty());

        // Signed in again (AccountRuntime::start_sync).
        assert!(status.clear_after_sign_in());
        fixture.control.wake();
        wait_for("the uploads", Duration::from_secs(3), || {
            fixture.fake.documents().len() == 3
        })
        .await;
        wait_for("synchronized", Duration::from_secs(3), || {
            status.get() == SyncStatus::Synchronized
        })
        .await;
        service.abort();
    }

    #[tokio::test]
    async fn a_rate_limit_holds_every_upload_for_retry_after() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add_many(4).await;
        let status = SyncStatusBoard::default();
        fixture.fake.fail_next(
            CallKind::Upload,
            InstanceError::RateLimited {
                retry_after_secs: Some(1),
            },
        );
        settings::set(&fixture.app_pool, UPLOAD_PARALLELISM_SETTING, &1)
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let service = fixture.spawn_service(status.clone());

        wait_for("the 429", Duration::from_secs(3), || {
            fixture.fake.call_count(CallKind::Upload) == 1
        })
        .await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(
            fixture.fake.call_count(CallKind::Upload),
            1,
            "no upload during Retry-After"
        );
        assert_eq!(status.get(), SyncStatus::Synchronizing);
        assert!(fixture.rows().await.iter().all(|row| row.attempts == 0));

        wait_for("the uploads", Duration::from_secs(4), || {
            fixture.fake.documents().len() == 4
        })
        .await;
        assert!(started.elapsed() >= Duration::from_secs(1));
        service.abort();
    }

    #[tokio::test]
    async fn an_unreachable_instance_shows_offline() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        fixture.add("scan.pdf", b"x").await;
        let status = SyncStatusBoard::default();
        fixture
            .fake
            .fail_next(CallKind::Upload, InstanceError::Network("offline".into()));
        let service = fixture.spawn_service(status.clone());

        wait_for("offline", Duration::from_secs(3), || {
            status.get() == SyncStatus::Offline
        })
        .await;
        let row = &fixture.rows().await[0];
        assert_eq!((row.state, row.attempts), (LocalFileState::Pending, 1));
        service.abort();
    }
}
