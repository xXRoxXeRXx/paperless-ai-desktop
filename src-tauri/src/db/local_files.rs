//! The `local_files` table: one row per discovered Local File and its Synchronization outcome.
//!
//! A Sent File is a row here too: it has no Watched Folder but the directory it was sent from
//! ([`LocalFile::sent_from`]). What this module says of Local Files holds for it as well, except that
//! nothing discovers it: only [`queue_sent`] adds it.

use super::time::now_ms;
use crate::failure::{FailureCode, FailureReason};
use crate::watched_folders::paths::FolderPath;
use serde::Serialize;
use sqlx::{FromRow, Sqlite, SqliteConnection, SqliteExecutor, SqlitePool, Transaction};
use std::collections::HashMap;

/// Where a Local File stands in Synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum LocalFileState {
    /// Waiting to be checked or uploaded (including while a retry is scheduled).
    Pending,
    Synchronized,
    /// The Instance already holds the content as a Document.
    Duplicate,
    /// A Failed Synchronization: the outcome was not reached; available for retry.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    pub id: i64,
    /// `None` for a Sent File.
    pub watched_folder_id: Option<i64>,
    /// The directory a Sent File was sent from; `None` for a Local File of a Watched Folder.
    pub sent_from: Option<String>,
    /// Path inside the Watched Folder, with `/` as separator; the file name of a Sent File.
    pub relative_path: String,
    pub size: i64,
    /// Modification time, Unix milliseconds.
    pub mtime: i64,
    /// SHA-256 of the current content; `None` until hashed or after the file changed.
    pub sha256: Option<String>,
    /// MD5 of the current content, only for an Instance that looks Documents up by MD5
    /// (Paperless-ngx 2.x); cleared together with `sha256`. Used for the lookup only.
    pub md5: Option<String>,
    pub state: LocalFileState,
    pub linked_document_id: Option<i64>,
    /// The content this client last uploaded; the same content is never uploaded again.
    pub last_uploaded_sha256: Option<String>,
    /// The Paperless-ngx task id of an upload whose outcome is awaited (with `task_sha256`).
    pub task_id: Option<String>,
    /// Set while the outcome of the upload `task_id` is awaited: the uploaded content. The row stays
    /// `pending` but is left to the poller ([`list_due_outcomes`]) instead of the queue.
    pub task_sha256: Option<String>,
    /// When the awaited upload was sent, Unix milliseconds.
    pub task_started_at: Option<i64>,
    /// The Linked Document the awaited upload adds a Document Version to; `None` for a new Document.
    pub task_version_of: Option<i64>,
    /// The Duplicate Copy Paperless-ngx kept when the content was a Duplicate.
    pub duplicate_copy_document_id: Option<i64>,
    /// The content whose upload was started and not answered yet (crash safety without
    /// Idempotency-Key); `None` once the Instance answered.
    pub upload_started_sha256: Option<String>,
    /// The Instance's message, or the detail that goes with `failure_code` (see [`Self::failure`]).
    pub failure_reason: Option<String>,
    /// Why it failed or waits, when the app gives the reason itself.
    pub failure_code: Option<FailureCode>,
    pub attempts: i64,
    /// When a scheduled retry is due, Unix milliseconds.
    pub next_attempt_at: Option<i64>,
    /// Unix milliseconds.
    pub updated_at: i64,
}

impl LocalFile {
    /// Whether the user sent it from the file manager, so it lies in no Watched Folder.
    pub fn is_sent(&self) -> bool {
        self.sent_from.is_some()
    }

    /// The directory `relative_path` starts at: its Watched Folder's among `folders`, or the one it
    /// was sent from. `None` when that Watched Folder is gone.
    pub fn root(&self, folders: &HashMap<i64, FolderPath>) -> Option<FolderPath> {
        match (&self.sent_from, self.watched_folder_id) {
            (Some(directory), _) => FolderPath::parse(directory),
            (None, Some(id)) => folders.get(&id).cloned(),
            (None, None) => None,
        }
    }

    /// Why it failed or waits for a retry; `None` when no reason is stored.
    pub fn failure(&self) -> Option<FailureReason> {
        FailureReason::from_columns(self.failure_code, self.failure_reason.clone())
    }
}

/// Number of Local Files per state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateCounts {
    pub pending: i64,
    pub synchronized: i64,
    pub duplicate: i64,
    pub failed: i64,
}

const COLUMNS: &str =
    "id, watched_folder_id, sent_from, relative_path, size, mtime, sha256, md5, state, \
     linked_document_id, last_uploaded_sha256, task_id, failure_reason, attempts, \
     next_attempt_at, updated_at, task_sha256, task_started_at, task_version_of, \
     duplicate_copy_document_id, upload_started_sha256, failure_code";

/// A pending row that the queue takes: not waiting for the outcome of an upload.
const IN_QUEUE: &str = "state = 'pending' AND task_sha256 IS NULL";

/// Records a discovered Local File and returns its row.
///
/// A new file is inserted as `pending`. A known file whose size or mtime changed loses its hash
/// and goes back to `pending` (its Linked Document and `last_uploaded_sha256` stay, so it can
/// become a Document Version). A known, unchanged file is left as it is.
pub async fn upsert_discovered(
    pool: &SqlitePool,
    watched_folder_id: i64,
    relative_path: &str,
    size: i64,
    mtime: i64,
) -> Result<LocalFile, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    upsert_discovered_on(&mut conn, watched_folder_id, relative_path, size, mtime).await
}

/// [`upsert_discovered`] on one connection, so a scan can record many files in one transaction.
pub async fn upsert_discovered_on(
    conn: &mut SqliteConnection,
    watched_folder_id: i64,
    relative_path: &str,
    size: i64,
    mtime: i64,
) -> Result<LocalFile, sqlx::Error> {
    let changed = sqlx::query_as::<_, LocalFile>(&format!(
        "INSERT INTO local_files (watched_folder_id, relative_path, size, mtime, updated_at)          VALUES (?1, ?2, ?3, ?4, ?5)          ON CONFLICT (watched_folder_id, relative_path) DO UPDATE SET            size = excluded.size, mtime = excluded.mtime, sha256 = NULL, md5 = NULL, upload_started_sha256 = NULL, state = 'pending',            failure_reason = NULL, failure_code = NULL, attempts = 0, next_attempt_at = NULL,            updated_at = excluded.updated_at          WHERE local_files.size != excluded.size OR local_files.mtime != excluded.mtime          RETURNING {COLUMNS}"
    ))
    .bind(watched_folder_id)
    .bind(relative_path)
    .bind(size)
    .bind(mtime)
    .bind(now_ms())
    .fetch_optional(&mut *conn)
    .await?;
    match changed {
        Some(row) => Ok(row),
        // RETURNING yields no row when the conflict update was skipped: the file is unchanged.
        None => sqlx::query_as::<_, LocalFile>(&format!(
            "SELECT {COLUMNS} FROM local_files WHERE watched_folder_id = ? AND relative_path = ?"
        ))
        .bind(watched_folder_id)
        .bind(relative_path)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(sqlx::Error::RowNotFound),
    }
}

/// Queues a Sent File: a file with `name` that the user sent from `directory`.
///
/// Every sending starts afresh: a file that was sent before loses its outcome and its Linked
/// Document, so the Instance is asked again whether it holds the content. A row that still waits for
/// the outcome of its last upload keeps waiting; if the file changed since, its new content follows.
pub async fn queue_sent(
    pool: &SqlitePool,
    directory: &str,
    name: &str,
    size: i64,
    mtime: i64,
) -> Result<LocalFile, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!(
        "INSERT INTO local_files (sent_from, relative_path, size, mtime, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (sent_from, relative_path) WHERE sent_from IS NOT NULL DO UPDATE SET \
           sha256 = CASE WHEN size = excluded.size AND mtime = excluded.mtime THEN sha256 END, \
           md5 = CASE WHEN size = excluded.size AND mtime = excluded.mtime THEN md5 END, \
           size = excluded.size, mtime = excluded.mtime, state = 'pending', \
           linked_document_id = NULL, duplicate_copy_document_id = NULL, \
           last_uploaded_sha256 = NULL, failure_reason = NULL, failure_code = NULL, attempts = 0, \
           next_attempt_at = CASE WHEN task_sha256 IS NOT NULL THEN next_attempt_at END, \
           updated_at = excluded.updated_at \
         RETURNING {COLUMNS}"
    ))
    .bind(directory)
    .bind(name)
    .bind(size)
    .bind(mtime)
    .bind(now_ms())
    .fetch_one(pool)
    .await
}

/// A Sent File changed on disk before it was uploaded: its new size and mtime are recorded and its
/// hash is cleared, so the content it has now is sent.
pub async fn restamp_sent(
    pool: &SqlitePool,
    id: i64,
    size: i64,
    mtime: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET size = ?, mtime = ?, sha256 = NULL, md5 = NULL, \
         upload_started_sha256 = NULL, updated_at = ? WHERE id = ? AND sent_from IS NOT NULL",
    )
    .bind(size)
    .bind(mtime)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Forgets a Sent File whose Synchronization failed. Returns whether there was one: a Local File of a
/// Watched Folder is never forgotten this way, the next scan would find it again.
pub async fn forget_failed_sent(pool: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM local_files WHERE id = ? AND sent_from IS NOT NULL AND state = 'failed'",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// A pending Local File does not wait for its next attempt any longer. One that waits for the outcome
/// of an upload is left to the poller.
pub async fn make_due(pool: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(&format!(
        "UPDATE local_files SET next_attempt_at = NULL WHERE id = ? AND {IN_QUEUE}"
    ))
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get(pool: &SqlitePool, id: i64) -> Result<Option<LocalFile>, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!("SELECT {COLUMNS} FROM local_files WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn get_by_path(
    pool: &SqlitePool,
    watched_folder_id: i64,
    relative_path: &str,
) -> Result<Option<LocalFile>, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!(
        "SELECT {COLUMNS} FROM local_files WHERE watched_folder_id = ? AND relative_path = ?"
    ))
    .bind(watched_folder_id)
    .bind(relative_path)
    .fetch_optional(pool)
    .await
}

/// The Local Files of one Watched Folder, by path.
pub async fn list_for_folder(
    pool: &SqlitePool,
    watched_folder_id: i64,
) -> Result<Vec<LocalFile>, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!(
        "SELECT {COLUMNS} FROM local_files WHERE watched_folder_id = ? ORDER BY relative_path"
    ))
    .bind(watched_folder_id)
    .fetch_all(pool)
    .await
}

/// Stores the hash of the current content.
pub async fn set_sha256(pool: &SqlitePool, id: i64, sha256: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE local_files SET sha256 = ?, updated_at = ? WHERE id = ?")
        .bind(sha256)
        .bind(now_ms())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Stores the hashes only while the row still has the size and mtime that were hashed. Returns
/// `false` when the row changed meanwhile (or is gone), so a stale hash is never stored. An `md5`
/// of `None` keeps the stored one.
pub async fn set_hashes_if_unchanged(
    pool: &SqlitePool,
    id: i64,
    size: i64,
    mtime: i64,
    sha256: &str,
    md5: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE local_files SET sha256 = ?, md5 = COALESCE(?, md5), updated_at = ?          WHERE id = ? AND size = ? AND mtime = ?",
    )
    .bind(sha256)
    .bind(md5)
    .bind(now_ms())
    .bind(id)
    .bind(size)
    .bind(mtime)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Pending Local Files whose retry is due at `now` (or that never failed): Sent Files first, since
/// the user waits for them, then oldest first. Files
/// waiting for the outcome of an upload are not among them.
pub async fn list_due_pending(
    pool: &SqlitePool,
    now: i64,
    limit: i64,
) -> Result<Vec<LocalFile>, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!(
        "SELECT {COLUMNS} FROM local_files \
         WHERE {IN_QUEUE} AND (next_attempt_at IS NULL OR next_attempt_at <= ?) \
         ORDER BY sent_from IS NULL, id LIMIT ?"
    ))
    .bind(now)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// How many pending Local Files are due at `now`.
pub async fn count_due_pending(pool: &SqlitePool, now: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT COUNT(*) FROM local_files \
         WHERE {IN_QUEUE} AND (next_attempt_at IS NULL OR next_attempt_at <= ?)"
    ))
    .bind(now)
    .fetch_one(pool)
    .await
}

/// Puts a pending Local File aside until `until` without counting an attempt or giving a reason
/// (the file is still being written, or its Watched Folder is not available).
pub async fn defer(pool: &SqlitePool, id: i64, until: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET next_attempt_at = ?, updated_at = ? \
         WHERE id = ? AND state = 'pending' AND task_sha256 IS NULL",
    )
    .bind(until)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// The earliest scheduled retry among pending Local Files, if any.
pub async fn next_retry_at(pool: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT MIN(next_attempt_at) FROM local_files WHERE {IN_QUEUE} AND next_attempt_at IS NOT NULL"
    ))
    .fetch_one(pool)
    .await
}

/// Locks the database to record an outcome for the content with the hash `sha256`. `None` when that is
/// not the row's current content any more: the file was found changed, or was sent again with new
/// content, while the Instance worked on it. Marking the row then would lose the new content.
pub async fn lock_if_unchanged(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
) -> Result<Option<Transaction<'static, Sqlite>>, sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current: Option<Option<String>> =
        sqlx::query_scalar("SELECT sha256 FROM local_files WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    Ok((current.flatten().as_deref() == Some(sha256)).then_some(tx))
}

/// The upload of `uploaded_sha256` reached the Instance. `linked_document_id` is `None` when the
/// Instance named no Document (a Built-in Archive `queued` answer without an id).
pub async fn mark_synchronized(
    executor: impl SqliteExecutor<'_>,
    id: i64,
    linked_document_id: Option<i64>,
    uploaded_sha256: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'synchronized', linked_document_id = ?, \
         last_uploaded_sha256 = ?, task_id = NULL, failure_reason = NULL, failure_code = NULL, attempts = 0, \
         next_attempt_at = NULL, task_sha256 = NULL, upload_started_sha256 = NULL, task_started_at = NULL, \
         task_version_of = NULL, duplicate_copy_document_id = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(linked_document_id)
    .bind(uploaded_sha256)
    .bind(now_ms())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}

/// A Local File went back to `pending` (e.g. only its mtime changed) but its content is the one
/// this client last uploaded: it is synchronized again, with its Linked Document kept. Rows that
/// are not pending or failed stay as they are.
pub async fn settle_unchanged(
    executor: impl SqliteExecutor<'_>,
    id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'synchronized', failure_reason = NULL, failure_code = NULL, attempts = 0,          next_attempt_at = NULL, updated_at = ? WHERE id = ? AND state IN ('pending', 'failed')",
    )
    .bind(now_ms())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}

/// The Instance already holds the content as `document_id`. `uploaded_sha256` is set when the
/// Instance answered `duplicate` to an upload, and `None` when the checksum lookup found it.
/// `duplicate_copy` is the Duplicate Copy Paperless-ngx kept, if any.
pub async fn mark_duplicate(
    executor: impl SqliteExecutor<'_>,
    id: i64,
    document_id: i64,
    uploaded_sha256: Option<&str>,
    duplicate_copy: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'duplicate', linked_document_id = ?, \
         last_uploaded_sha256 = COALESCE(?, last_uploaded_sha256), failure_reason = NULL, failure_code = NULL, \
         attempts = 0, next_attempt_at = NULL, task_sha256 = NULL, upload_started_sha256 = NULL, task_started_at = NULL, \
         task_version_of = NULL, duplicate_copy_document_id = ?, updated_at = ? WHERE id = ?",
    )
    .bind(document_id)
    .bind(uploaded_sha256)
    .bind(duplicate_copy)
    .bind(now_ms())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}

/// A Failed Synchronization with `reason`. It is not retried until the user asks.
pub async fn mark_failed(
    executor: impl SqliteExecutor<'_>,
    id: i64,
    reason: &FailureReason,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'failed', failure_code = ?, failure_reason = ?, \
         attempts = attempts + 1, next_attempt_at = NULL, task_id = NULL, task_sha256 = NULL, \
         upload_started_sha256 = NULL, task_started_at = NULL, task_version_of = NULL, \
         updated_at = ? WHERE id = ?",
    )
    .bind(reason.code)
    .bind(reason.detail.as_deref())
    .bind(now_ms())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}

/// Persists that the upload of `sha256` starts now, before it is sent. Paperless-ngx has no
/// Idempotency-Key: a row found with this set (crash, dropped connection) is looked up by checksum
/// before it is uploaded again.
pub async fn mark_upload_started(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE local_files SET upload_started_sha256 = ?, updated_at = ? WHERE id = ?")
        .bind(sha256)
        .bind(now_ms())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Takes [`mark_upload_started`] back: the upload of `sha256` failed before the file was sent.
pub async fn unmark_upload_started(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET upload_started_sha256 = NULL, updated_at = ? \
         WHERE id = ? AND upload_started_sha256 = ?",
    )
    .bind(now_ms())
    .bind(id)
    .bind(sha256)
    .execute(pool)
    .await?;
    Ok(())
}

/// An upload of `uploaded_sha256` was accepted as the task `task_id` (Paperless-ngx): the file stays
/// `pending` (Queued Synchronization) and leaves the queue until the poller learns the outcome; the
/// first poll is due at `next_poll_at`. `version_of` is the Linked Document a Document Version was
/// uploaded to.
pub async fn await_outcome(
    pool: &SqlitePool,
    id: i64,
    task_id: &str,
    uploaded_sha256: &str,
    version_of: Option<i64>,
    started_at: i64,
    next_poll_at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'pending', task_id = ?, task_sha256 = ?, upload_started_sha256 = NULL, \
         task_version_of = ?, task_started_at = ?, next_attempt_at = ?, failure_reason = NULL, failure_code = NULL, \
         updated_at = ? WHERE id = ?",
    )
    .bind(task_id)
    .bind(uploaded_sha256)
    .bind(version_of)
    .bind(started_at)
    .bind(next_poll_at)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// A Local File waiting for the outcome of an upload, with the path of its Watched Folder (of a Sent
/// File: the directory it was sent from).
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct AwaitedUpload {
    pub id: i64,
    pub folder_path: String,
    pub relative_path: String,
    pub task_id: String,
    pub task_sha256: String,
    /// The current content's hash; differs from `task_sha256` (or is `None`) once the file changed.
    pub sha256: Option<String>,
    pub task_started_at: i64,
    pub task_version_of: Option<i64>,
    pub linked_document_id: Option<i64>,
}

/// Awaited uploads whose next poll is due at `now`, oldest first.
pub async fn list_due_outcomes(
    pool: &SqlitePool,
    now: i64,
    limit: i64,
) -> Result<Vec<AwaitedUpload>, sqlx::Error> {
    sqlx::query_as::<_, AwaitedUpload>(
        "SELECT f.id, COALESCE(w.path, f.sent_from) AS folder_path, f.relative_path, f.task_id, f.task_sha256, \
         f.sha256, COALESCE(f.task_started_at, f.updated_at) AS task_started_at, f.task_version_of, \
         f.linked_document_id \
         FROM local_files f LEFT JOIN watched_folders w ON w.id = f.watched_folder_id \
         WHERE f.state = 'pending' AND f.task_sha256 IS NOT NULL AND f.task_id IS NOT NULL \
         AND (f.next_attempt_at IS NULL OR f.next_attempt_at <= ?) \
         ORDER BY f.next_attempt_at, f.id LIMIT ?",
    )
    .bind(now)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// How many Local Files wait for the outcome of an upload.
pub async fn count_awaiting_outcome(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM local_files WHERE state = 'pending' AND task_sha256 IS NOT NULL",
    )
    .fetch_one(pool)
    .await
}

/// The next poll of an awaited upload is due at `next_poll_at`.
pub async fn schedule_poll(
    pool: &SqlitePool,
    id: i64,
    next_poll_at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET next_attempt_at = ? WHERE id = ? AND task_sha256 IS NOT NULL",
    )
    .bind(next_poll_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// The outcome of an upload arrived but the Local File changed since it was uploaded: the
/// Linked Document and the uploaded content (both `None` when the upload failed) are recorded, and
/// the file goes back into the queue (`pending`) for its new content.
pub async fn settle_outcome_of_changed(
    pool: &SqlitePool,
    id: i64,
    linked_document_id: Option<i64>,
    uploaded_sha256: Option<&str>,
    duplicate_copy: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'pending', \
         linked_document_id = COALESCE(?, linked_document_id), \
         last_uploaded_sha256 = COALESCE(?, last_uploaded_sha256), \
         duplicate_copy_document_id = ?, task_sha256 = NULL, upload_started_sha256 = NULL, task_started_at = NULL, \
         task_version_of = NULL, next_attempt_at = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(linked_document_id)
    .bind(uploaded_sha256)
    .bind(duplicate_copy)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// No outcome of an awaited upload arrived, and the Local File changed since it was uploaded: the
/// task is forgotten and the file goes back into the queue (`pending`, due now) for its new content.
/// What the earlier upload became stays unknown, so the Linked Document and the last uploaded
/// content stay as they were.
pub async fn abandon_task_of_changed(pool: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'pending', task_id = NULL, task_sha256 = NULL,          upload_started_sha256 = NULL, task_started_at = NULL, task_version_of = NULL,          next_attempt_at = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// A transient error: the file stays `pending` and is due again at `next_attempt_at`.
pub async fn schedule_retry(
    pool: &SqlitePool,
    id: i64,
    next_attempt_at: i64,
    reason: &FailureReason,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE local_files SET state = 'pending', failure_code = ?, failure_reason = ?, \
         attempts = attempts + 1, next_attempt_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(reason.code)
    .bind(reason.detail.as_deref())
    .bind(next_attempt_at)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// All Failed Synchronizations, most recent first.
pub async fn list_failed(pool: &SqlitePool) -> Result<Vec<LocalFile>, sqlx::Error> {
    sqlx::query_as::<_, LocalFile>(&format!(
        "SELECT {COLUMNS} FROM local_files WHERE state = 'failed' ORDER BY updated_at DESC, id DESC"
    ))
    .fetch_all(pool)
    .await
}

/// The number of Failed Synchronizations (the tray shows a problem while there are any).
pub async fn count_failed(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM local_files WHERE state = 'failed'")
        .fetch_one(pool)
        .await
}

/// Puts Failed Synchronizations back to `pending` for another try: the given ids, or all when
/// `ids` is `None`. Returns how many were reset.
pub async fn retry_failed(pool: &SqlitePool, ids: Option<&[i64]>) -> Result<u64, sqlx::Error> {
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "UPDATE local_files SET state = 'pending', failure_reason = NULL, failure_code = NULL, attempts = 0, \
         next_attempt_at = NULL, updated_at = ",
    );
    query.push_bind(now_ms());
    query.push(" WHERE state = 'failed'");
    if let Some(ids) = ids {
        if ids.is_empty() {
            return Ok(0);
        }
        query.push(" AND id IN (");
        let mut separated = query.separated(", ");
        for id in ids {
            separated.push_bind(*id);
        }
        separated.push_unseparated(")");
    }
    Ok(query.build().execute(pool).await?.rows_affected())
}

/// Number of Local Files per state for each Watched Folder (folders without files are absent).
pub async fn counts_by_folder(pool: &SqlitePool) -> Result<HashMap<i64, StateCounts>, sqlx::Error> {
    let rows: Vec<(i64, LocalFileState, i64)> = sqlx::query_as(
        "SELECT watched_folder_id, state, COUNT(*) FROM local_files \
         WHERE watched_folder_id IS NOT NULL GROUP BY watched_folder_id, state",
    )
    .fetch_all(pool)
    .await?;
    let mut counts: HashMap<i64, StateCounts> = HashMap::new();
    for (folder_id, state, count) in rows {
        let entry = counts.entry(folder_id).or_default();
        match state {
            LocalFileState::Pending => entry.pending = count,
            LocalFileState::Synchronized => entry.synchronized = count,
            LocalFileState::Duplicate => entry.duplicate = count,
            LocalFileState::Failed => entry.failed = count,
        }
    }
    Ok(counts)
}

/// Forgets one Local File (for example after it was excluded). Returns whether it existed.
pub async fn delete(pool: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM local_files WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Forgets several Local Files at once (for example after they became excluded).
pub async fn delete_many(pool: &SqlitePool, ids: &[i64]) -> Result<u64, sqlx::Error> {
    if ids.is_empty() {
        return Ok(0);
    }
    let json = serde_json::to_string(ids).expect("a list of ids serializes");
    Ok(
        sqlx::query("DELETE FROM local_files WHERE id IN (SELECT value FROM json_each(?))")
            .bind(json)
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

/// Tests: every Local File waiting for a retry or a poll is due now.
#[cfg(test)]
pub async fn make_all_due(pool: &SqlitePool) {
    sqlx::query("UPDATE local_files SET next_attempt_at = 0")
        .execute(pool)
        .await
        .unwrap();
}

/// Tests: every awaited upload outcome is due now instead of after the poll interval.
#[cfg(test)]
pub async fn make_polls_due(pool: &SqlitePool) {
    sqlx::query("UPDATE local_files SET next_attempt_at = 0 WHERE task_sha256 IS NOT NULL")
        .execute(pool)
        .await
        .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool};

    async fn folder(pool: &SqlitePool, path: &str) -> i64 {
        folders::add_folder(pool, path, None).await.unwrap()
    }

    #[tokio::test]
    async fn a_new_file_is_pending() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;

        let file = upsert_discovered(&pool, folder_id, "a/invoice.pdf", 100, 1_000)
            .await
            .unwrap();
        assert_eq!(file.state, LocalFileState::Pending);
        assert_eq!(file.relative_path, "a/invoice.pdf");
        assert_eq!((file.size, file.mtime, file.attempts), (100, 1_000, 0));
        assert_eq!(file.sha256, None);
        assert_eq!(get(&pool, file.id).await.unwrap(), Some(file.clone()));
        assert_eq!(
            get_by_path(&pool, folder_id, "a/invoice.pdf")
                .await
                .unwrap(),
            Some(file)
        );
    }

    #[tokio::test]
    async fn an_unchanged_file_keeps_its_state() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let file = upsert_discovered(&pool, folder_id, "a.pdf", 100, 1_000)
            .await
            .unwrap();
        set_sha256(&pool, file.id, "aaa").await.unwrap();
        mark_synchronized(&pool, file.id, Some(7), "aaa")
            .await
            .unwrap();

        let again = upsert_discovered(&pool, folder_id, "a.pdf", 100, 1_000)
            .await
            .unwrap();
        assert_eq!(again.id, file.id);
        assert_eq!(again.state, LocalFileState::Synchronized);
        assert_eq!(again.sha256.as_deref(), Some("aaa"));
    }

    #[tokio::test]
    async fn a_changed_file_goes_back_to_pending_and_keeps_its_link() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let file = upsert_discovered(&pool, folder_id, "a.pdf", 100, 1_000)
            .await
            .unwrap();
        set_sha256(&pool, file.id, "aaa").await.unwrap();
        mark_synchronized(&pool, file.id, Some(7), "aaa")
            .await
            .unwrap();

        let changed = upsert_discovered(&pool, folder_id, "a.pdf", 120, 2_000)
            .await
            .unwrap();
        assert_eq!(changed.id, file.id);
        assert_eq!(changed.state, LocalFileState::Pending);
        assert_eq!((changed.size, changed.mtime), (120, 2_000));
        assert_eq!(changed.sha256, None);
        assert_eq!(changed.linked_document_id, Some(7));
        assert_eq!(changed.last_uploaded_sha256.as_deref(), Some("aaa"));
    }

    #[tokio::test]
    async fn outcomes_are_recorded() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let stored = upsert_discovered(&pool, folder_id, "stored.pdf", 1, 1)
            .await
            .unwrap();
        let queued = upsert_discovered(&pool, folder_id, "queued.pdf", 1, 1)
            .await
            .unwrap();
        let indexed = upsert_discovered(&pool, folder_id, "indexed.pdf", 1, 1)
            .await
            .unwrap();
        let answered = upsert_discovered(&pool, folder_id, "answered.pdf", 1, 1)
            .await
            .unwrap();

        mark_synchronized(&pool, stored.id, Some(1), "s1")
            .await
            .unwrap();
        mark_synchronized(&pool, queued.id, None, "s2")
            .await
            .unwrap();
        mark_duplicate(&pool, indexed.id, 3, None, None)
            .await
            .unwrap();
        mark_duplicate(&pool, answered.id, 4, Some("s4"), None)
            .await
            .unwrap();

        let stored = get(&pool, stored.id).await.unwrap().unwrap();
        assert_eq!(stored.state, LocalFileState::Synchronized);
        assert_eq!(stored.linked_document_id, Some(1));
        assert_eq!(stored.last_uploaded_sha256.as_deref(), Some("s1"));

        let queued = get(&pool, queued.id).await.unwrap().unwrap();
        assert_eq!(queued.state, LocalFileState::Synchronized);
        assert_eq!(queued.linked_document_id, None);
        assert_eq!(queued.last_uploaded_sha256.as_deref(), Some("s2"));

        let indexed = get(&pool, indexed.id).await.unwrap().unwrap();
        assert_eq!(indexed.state, LocalFileState::Duplicate);
        assert_eq!(indexed.linked_document_id, Some(3));
        assert_eq!(indexed.last_uploaded_sha256, None);

        let answered = get(&pool, answered.id).await.unwrap().unwrap();
        assert_eq!(answered.last_uploaded_sha256.as_deref(), Some("s4"));
    }

    #[tokio::test]
    async fn retries_wait_until_due() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let waiting = upsert_discovered(&pool, folder_id, "waiting.pdf", 1, 1)
            .await
            .unwrap();
        let fresh = upsert_discovered(&pool, folder_id, "fresh.pdf", 1, 1)
            .await
            .unwrap();

        schedule_retry(
            &pool,
            waiting.id,
            5_000,
            &FailureReason::instance("HTTP 503"),
        )
        .await
        .unwrap();
        let waiting_row = get(&pool, waiting.id).await.unwrap().unwrap();
        assert_eq!(waiting_row.state, LocalFileState::Pending);
        assert_eq!(waiting_row.attempts, 1);
        assert_eq!(waiting_row.failure_reason.as_deref(), Some("HTTP 503"));
        assert_eq!(next_retry_at(&pool).await.unwrap(), Some(5_000));

        let due_early: Vec<i64> = list_due_pending(&pool, 4_999, 50)
            .await
            .unwrap()
            .iter()
            .map(|file| file.id)
            .collect();
        assert_eq!(due_early, vec![fresh.id]);

        let due_later: Vec<i64> = list_due_pending(&pool, 5_000, 50)
            .await
            .unwrap()
            .iter()
            .map(|file| file.id)
            .collect();
        assert_eq!(due_later, vec![waiting.id, fresh.id]);
        assert_eq!(list_due_pending(&pool, 5_000, 1).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn failed_files_are_listed_and_retried() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let a = upsert_discovered(&pool, folder_id, "a.docx", 1, 1)
            .await
            .unwrap();
        let b = upsert_discovered(&pool, folder_id, "b.docx", 1, 1)
            .await
            .unwrap();
        mark_failed(&pool, a.id, &FailureReason::instance("encrypted"))
            .await
            .unwrap();
        mark_failed(&pool, b.id, &FailureReason::instance("unsupported"))
            .await
            .unwrap();

        let failed = list_failed(&pool).await.unwrap();
        assert_eq!(failed.len(), 2);
        assert_eq!(count_failed(&pool).await.unwrap(), 2);
        assert!(failed
            .iter()
            .all(|file| file.state == LocalFileState::Failed));
        assert_eq!(get(&pool, a.id).await.unwrap().unwrap().attempts, 1);

        assert_eq!(retry_failed(&pool, Some(&[a.id])).await.unwrap(), 1);
        let a = get(&pool, a.id).await.unwrap().unwrap();
        assert_eq!(a.state, LocalFileState::Pending);
        assert_eq!((a.attempts, a.failure_reason), (0, None));

        assert_eq!(retry_failed(&pool, Some(&[])).await.unwrap(), 0);
        assert_eq!(retry_failed(&pool, None).await.unwrap(), 1);
        assert!(list_failed(&pool).await.unwrap().is_empty());
        assert_eq!(count_failed(&pool).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn counts_are_grouped_by_folder_and_state() {
        let pool = test_pool().await;
        let one = folder(&pool, "/one").await;
        let two = folder(&pool, "/two").await;
        let a = upsert_discovered(&pool, one, "a.pdf", 1, 1).await.unwrap();
        let b = upsert_discovered(&pool, one, "b.pdf", 1, 1).await.unwrap();
        upsert_discovered(&pool, one, "c.pdf", 1, 1).await.unwrap();
        let d = upsert_discovered(&pool, two, "d.pdf", 1, 1).await.unwrap();
        mark_synchronized(&pool, a.id, Some(1), "x").await.unwrap();
        mark_duplicate(&pool, b.id, 2, None, None).await.unwrap();
        mark_failed(&pool, d.id, &FailureReason::code(FailureCode::Rejected))
            .await
            .unwrap();

        let counts = counts_by_folder(&pool).await.unwrap();
        assert_eq!(
            counts[&one],
            StateCounts {
                pending: 1,
                synchronized: 1,
                duplicate: 1,
                failed: 0
            }
        );
        assert_eq!(counts[&two].failed, 1);
    }

    #[tokio::test]
    async fn removing_a_folder_deletes_its_files() {
        let pool = test_pool().await;
        let keep = folder(&pool, "/keep").await;
        let drop = folder(&pool, "/drop").await;
        upsert_discovered(&pool, keep, "a.pdf", 1, 1).await.unwrap();
        upsert_discovered(&pool, drop, "b.pdf", 1, 1).await.unwrap();

        folders::remove_folder(&pool, drop).await.unwrap();
        assert!(list_for_folder(&pool, drop).await.unwrap().is_empty());
        assert_eq!(list_for_folder(&pool, keep).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn files_can_be_forgotten_one_by_one() {
        let pool = test_pool().await;
        let folder_id = folder(&pool, "/scans").await;
        let a = upsert_discovered(&pool, folder_id, "a.pdf", 1, 1)
            .await
            .unwrap();
        upsert_discovered(&pool, folder_id, "b.pdf", 1, 1)
            .await
            .unwrap();

        assert!(delete(&pool, a.id).await.unwrap());
        assert!(!delete(&pool, a.id).await.unwrap());
        let left = list_for_folder(&pool, folder_id).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].relative_path, "b.pdf");
    }
}
