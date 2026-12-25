//! Carries out the [`Action`] decided for a Local File and records the outcome on its row.
//!
//! - Depends only on the [`InstanceClient`] trait (FR-30); tests use `FakeInstance`.
//! - An upload carries `Idempotency-Key: <sha256>` and nothing but the file (FR-21) and the tag of
//!   its Watched Folder (FR-25). A Sent File and a Document Version have no tag. The Instance
//!   picks the user's default Library and its AI fills in the metadata.
//! - Right before every upload the file is checked again: it must be as it was hashed and must not
//!   have become a link out of the Watched Folder. Between this check and opening the file a link
//!   could still slip in; that takes someone who can already write to the Watched Folder and hits
//!   that moment, and is accepted.
//! - After a successful upload `last_uploaded_sha256` is the uploaded hash, so this client never
//!   uploads the same content for the Local File again (FR-22).
//! - `rejected`, `failed` and 415 make a Failed Synchronization that is not retried on its own.
//!   Errors that may pass (network, 5xx, 429) and 401 leave the row as it is; the queue runner
//!   decides when to try again or stops (US-034).
//! - A changed Local File with a Linked Document becomes a Document Version of it (Built-in
//!   Archive, Paperless-ngx >= 3.0). When the Linked Document is gone (404), or the Instance offers
//!   no versions (409, Paperless-ngx 2.x), it is uploaded as a new Document and linked to that
//!   one; the old Linked Document stays (ADR-0003). The Local File stays linked to the Document a
//!   version was added to, although Paperless-ngx names the new version row in its outcome.
//! - Uploads, Duplicates, Document Versions and Failed Synchronizations go into the Activity log.
//! - A Local File that changes, or a Sent File that is sent again with new content, while its upload
//!   runs stays pending: what reached the Instance is recorded, and the new content follows.
//! - Crash safety without Idempotency-Key (Paperless-ngx): before an upload is sent, the row is
//!   marked "upload started" with the SHA-256 (`upload_started_sha256`); any answer clears it. A
//!   row still marked after a crash or a dropped connection has no task to wait for, so it goes
//!   through [`super::decide`] again, which asks `find_document_by_checksum` before any upload: a
//!   hit records a Duplicate of that Document (counted as this client's upload), no hit uploads
//!   again. Known gap: Paperless-ngx finds a file only once its consumer has stored it, so when the
//!   first upload is still being consumed, the lookup finds nothing and a second Document can
//!   appear (on 3.x as a flagged Duplicate Copy). A Document Version is found only when the remote
//!   checksum index answers (`checksum__iexact` matches a Document's first upload only).
//! - Paperless-ngx answers an upload with a task id only (`Pending`): the Local File stays pending
//!   with the task and the uploaded content stored, and [`super::outcomes`] records the outcome
//!   once Paperless-ngx reports it ([`record_outcome`]).

use super::Action;
use crate::db::activity::{self, ActivityKind, NewActivity};
use crate::db::{folders, local_files, local_files::LocalFile, now_ms, to_ms};
use crate::failure::{FailureCode, FailureReason};
use crate::hashing::{absolute_path, FileHash};
use crate::instance::{
    InstanceClient, InstanceError, UploadFile, UploadResult, UploadStatus, VERSION_COMMENT,
};
use crate::watched_folders::admission::is_behind_link;
use crate::watched_folders::cancel::CancelToken;
use crate::watched_folders::paths::FolderPath;
use sqlx::SqlitePool;
use std::path::PathBuf;

/// What processing a Local File led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    /// The Instance already had this content from this Local File; nothing was sent.
    Skipped,
    /// Recorded as a Duplicate of `document_id`; `uploaded` when the Instance said so after an
    /// upload, rather than the checksum lookup before one. `duplicate_copy` is the Duplicate
    /// Copy Paperless-ngx kept.
    Duplicate {
        document_id: i64,
        uploaded: bool,
        duplicate_copy: Option<i64>,
    },
    /// Uploaded. `document_id` is `None` when the Instance did not name a Document (`queued`
    /// without an id).
    Synchronized { document_id: Option<i64> },
    /// Uploaded; Paperless-ngx works on it as the task `task_id`. The Local File stays pending until
    /// the poller learns the outcome.
    AwaitingOutcome { task_id: String },
    /// A Failed Synchronization with the Instance's reason.
    Failed { reason: FailureReason },
    /// The call did not get through (offline, 5xx, 429, 401). The row is unchanged.
    Interrupted(InstanceError),
    /// The file changed or vanished since it was hashed; nothing was sent. The row stays pending
    /// and the scanner or watcher records the new state.
    FileChanged,
    /// The Watched Folder was removed; nothing was sent.
    Cancelled,
}

/// The first poll for the outcome of an upload is due this long after it was sent.
pub const FIRST_POLL_AFTER_MS: i64 = 5_000;

/// Carries out `action` for `file` (inside the Watched Folder at `folder_path`) whose content
/// hashed to `hash`.
pub async fn process(
    pool: &SqlitePool,
    client: &dyn InstanceClient,
    folder_path: &FolderPath,
    file: &LocalFile,
    hash: &FileHash,
    action: Action,
    cancel: &CancelToken,
) -> Result<Processed, sqlx::Error> {
    let processed = carry_out(pool, client, folder_path, file, hash, action, cancel).await?;
    let version_of = match action {
        Action::UploadVersion(linked) => Some(linked),
        _ => None,
    };
    record_activity(
        pool,
        &folder_path.to_string(),
        &file.relative_path,
        &processed,
        version_of,
    )
    .await?;
    Ok(processed)
}

/// Writes the Activity log entry for an outcome, if anything happened. `version_of` is the Linked
/// Document a Document Version was uploaded to.
pub(crate) async fn record_activity(
    pool: &SqlitePool,
    folder_path: &str,
    relative_path: &str,
    processed: &Processed,
    version_of: Option<i64>,
) -> Result<(), sqlx::Error> {
    match activity_of(processed, version_of, folder_path, relative_path) {
        Some(entry) => activity::record(pool, entry).await,
        None => Ok(()),
    }
}

/// The Activity log entry for an outcome; `None` when nothing happened (yet).
fn activity_of<'a>(
    processed: &'a Processed,
    version_of: Option<i64>,
    folder_path: &'a str,
    relative_path: &'a str,
) -> Option<NewActivity<'a>> {
    let entry = |kind, document_id, duplicate_copy_document_id, reason| NewActivity {
        kind,
        folder_path,
        relative_path,
        document_id,
        duplicate_copy_document_id,
        reason,
    };
    match processed {
        Processed::Duplicate {
            document_id,
            duplicate_copy,
            ..
        } => Some(entry(
            ActivityKind::Duplicate,
            Some(*document_id),
            *duplicate_copy,
            None,
        )),
        Processed::Synchronized { document_id } => {
            // A version upload names its Linked Document; a fallback to a new Document names a
            // different one.
            let kind = match version_of {
                Some(linked) if *document_id == Some(linked) => ActivityKind::VersionUploaded,
                _ => ActivityKind::Uploaded,
            };
            Some(entry(kind, *document_id, None, None))
        }
        Processed::Failed { reason } => Some(entry(ActivityKind::Failed, None, None, Some(reason))),
        Processed::Skipped
        | Processed::AwaitingOutcome { .. }
        | Processed::Interrupted(_)
        | Processed::FileChanged
        | Processed::Cancelled => None,
    }
}

async fn carry_out(
    pool: &SqlitePool,
    client: &dyn InstanceClient,
    folder_path: &FolderPath,
    file: &LocalFile,
    hash: &FileHash,
    action: Action,
    cancel: &CancelToken,
) -> Result<Processed, sqlx::Error> {
    match action {
        Action::Skip => {
            let Some(mut tx) = local_files::lock_if_unchanged(pool, file.id, &hash.sha256).await?
            else {
                return Ok(Processed::FileChanged);
            };
            local_files::settle_unchanged(&mut *tx, file.id).await?;
            tx.commit().await?;
            Ok(Processed::Skipped)
        }
        Action::MarkDuplicate(document_id) => {
            // An upload of this content was started and never answered (crash, dropped
            // connection), and the Instance holds it now: most likely that upload, so it counts as
            // uploaded by this client.
            let interrupted_upload = file.upload_started_sha256.as_deref() == Some(&hash.sha256);
            if interrupted_upload {
                log::info!(
                    "{}: an unanswered upload reached the Instance as Document {document_id}",
                    file.relative_path
                );
            }
            let uploaded = interrupted_upload.then_some(hash.sha256.as_str());
            let Some(mut tx) = local_files::lock_if_unchanged(pool, file.id, &hash.sha256).await?
            else {
                return Ok(Processed::FileChanged);
            };
            local_files::mark_duplicate(&mut *tx, file.id, document_id, uploaded, None).await?;
            tx.commit().await?;
            Ok(Processed::Duplicate {
                document_id,
                uploaded: false,
                duplicate_copy: None,
            })
        }
        Action::UploadNew | Action::UploadVersion(_) => {
            if cancel.is_cancelled() {
                return Ok(Processed::Cancelled);
            }
            match action {
                Action::UploadVersion(document_id) => {
                    upload_version(pool, client, folder_path, file, hash, document_id).await
                }
                _ => upload_new(pool, client, folder_path, file, hash).await,
            }
        }
    }
}

async fn upload_new(
    pool: &SqlitePool,
    client: &dyn InstanceClient,
    folder_path: &FolderPath,
    file: &LocalFile,
    hash: &FileHash,
) -> Result<Processed, sqlx::Error> {
    let Some(path) = path_as_hashed(folder_path, file, hash) else {
        return Ok(Processed::FileChanged);
    };
    let id = file.id;
    let folder = match file.watched_folder_id {
        Some(folder) => folders::get_folder(pool, folder).await?,
        None => None,
    };
    let tag = folder.and_then(|folder| folder.tag);
    local_files::mark_upload_started(pool, id, &hash.sha256).await?;
    let upload = UploadFile {
        path: &path,
        filename: file_name(&file.relative_path),
        sha256: &hash.sha256,
        tag: tag.as_deref(),
    };
    match client.upload(&upload).await {
        Ok(result) => {
            let refused = result.tag_refused;
            let processed = record_upload(pool, id, &hash.sha256, result, None).await?;
            // Only a notice for the user: it must not cost the outcome of the upload.
            if let (Some(folder), Some(tag)) = (file.watched_folder_id, &tag) {
                if let Err(error) = folders::record_tag_refused(pool, folder, tag, refused).await {
                    log::warn!("cannot note whether the tag was refused: {error}");
                }
            }
            Ok(processed)
        }
        Err(error) => record_upload_error(pool, file, hash, error).await,
    }
}

/// [`record_error`] for an upload. One that cannot have reached the Instance does not count as
/// started, or the same content uploaded by somebody else would later pass as this upload.
async fn record_upload_error(
    pool: &SqlitePool,
    file: &LocalFile,
    hash: &FileHash,
    error: InstanceError,
) -> Result<Processed, sqlx::Error> {
    // An earlier upload of this content that was never answered still counts as started.
    if error.never_arrived() && file.upload_started_sha256.as_deref() != Some(&hash.sha256) {
        local_files::unmark_upload_started(pool, file.id, &hash.sha256).await?;
    }
    let error = match error {
        InstanceError::NotSent(error) => *error,
        error => error,
    };
    record_error(pool, file.id, &hash.sha256, error).await
}

async fn upload_version(
    pool: &SqlitePool,
    client: &dyn InstanceClient,
    folder_path: &FolderPath,
    file: &LocalFile,
    hash: &FileHash,
    document_id: i64,
) -> Result<Processed, sqlx::Error> {
    let Some(path) = path_as_hashed(folder_path, file, hash) else {
        return Ok(Processed::FileChanged);
    };
    let id = file.id;
    local_files::mark_upload_started(pool, id, &hash.sha256).await?;
    let filename = file_name(&file.relative_path);
    match client
        .upload_version(document_id, &path, filename, VERSION_COMMENT)
        .await
    {
        Ok(result) => record_upload(pool, id, &hash.sha256, result, Some(document_id)).await,
        // The Linked Document was deleted, or the Instance has no versions (any more): the content
        // becomes a new Document, and the Local File is linked to it.
        Err(InstanceError::NotFound | InstanceError::NotSupported(_)) => {
            upload_new(pool, client, folder_path, file, hash).await
        }
        Err(error) => record_upload_error(pool, file, hash, error).await,
    }
}

/// Records the Instance's answer to an upload of `sha256`. `version_of` is the Linked Document a
/// Document Version was added to.
async fn record_upload(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
    result: UploadResult,
    version_of: Option<i64>,
) -> Result<Processed, sqlx::Error> {
    if let UploadStatus::Pending { task_id } = &result.status {
        // Paperless-ngx took the file; the outcome comes later. Until then the file stays in
        // Queued Synchronization and is not uploaded again.
        let now = now_ms();
        local_files::await_outcome(
            pool,
            id,
            task_id,
            sha256,
            version_of,
            now,
            now + FIRST_POLL_AFTER_MS,
        )
        .await?;
        return Ok(Processed::AwaitingOutcome {
            task_id: task_id.clone(),
        });
    }
    record_outcome(pool, id, sha256, result, version_of).await
}

/// The Document an answer links the Local File to:
/// - A Document Version (`version_of`): always the Document it was uploaded to. When stored,
///   Paperless-ngx names the new version row instead. When Paperless-ngx answers a Duplicate
///   (`PAPERLESS_CONSUMER_DELETE_DUPLICATES`), the file keeps its Linked Document too, so later
///   changes stay versions of it (ADR-0004).
/// - Else the Document the answer names. A file split at separator pages becomes several
///   Documents: the first one is linked.
fn linked_document(result: &UploadResult, version_of: Option<i64>) -> Option<i64> {
    version_of
        .or(result.document_id)
        .or_else(|| result.document_ids.first().copied())
}

/// Records the final answer `result` (not `Pending`) to an upload of `sha256` on the Local File
/// `id`. Used for answers given at once and for outcomes learnt by the poller.
pub(crate) async fn record_outcome(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
    result: UploadResult,
    version_of: Option<i64>,
) -> Result<Processed, sqlx::Error> {
    let document_id = linked_document(&result, version_of);
    let processed = match (result.status.clone(), document_id) {
        (UploadStatus::Duplicate, Some(document_id)) => {
            if let Some(named) = result.document_id.filter(|named| *named != document_id) {
                log::info!(
                    "Document Version is a Duplicate of Document {named}; kept linked to Document {document_id}"
                );
            }
            Processed::Duplicate {
                document_id,
                uploaded: true,
                duplicate_copy: result.duplicate_copy,
            }
        }
        // Also a Duplicate without a Document to link: the content is on the Instance all the same.
        (UploadStatus::Stored | UploadStatus::Queued | UploadStatus::Duplicate, document_id) => {
            Processed::Synchronized { document_id }
        }
        (UploadStatus::Rejected | UploadStatus::Failed, _) => Processed::Failed {
            reason: failure_of(&result),
        },
        // Handled by `record_upload`; the poller passes only final outcomes.
        (UploadStatus::Pending { task_id }, _) => {
            return Ok(Processed::AwaitingOutcome { task_id })
        }
    };
    record_final(pool, id, sha256, &processed).await?;
    Ok(processed)
}

/// Stores the final outcome of an upload of `sha256`. When the Local File changed meanwhile, only
/// what reached the Instance is recorded (so the new content can become a Document Version of it),
/// and the file goes back into the queue for its new content.
async fn record_final(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
    processed: &Processed,
) -> Result<(), sqlx::Error> {
    let (document_id, uploaded, duplicate_copy) = match processed {
        Processed::Synchronized { document_id } => (*document_id, Some(sha256), None),
        Processed::Duplicate {
            document_id,
            duplicate_copy,
            ..
        } => (Some(*document_id), Some(sha256), *duplicate_copy),
        _ => (None, None, None),
    };
    let Some(mut tx) = local_files::lock_if_unchanged(pool, id, sha256).await? else {
        return local_files::settle_outcome_of_changed(
            pool,
            id,
            document_id,
            uploaded,
            duplicate_copy,
        )
        .await;
    };
    match processed {
        Processed::Synchronized { document_id } => {
            local_files::mark_synchronized(&mut *tx, id, *document_id, sha256).await?;
        }
        Processed::Duplicate { document_id, .. } => {
            local_files::mark_duplicate(&mut *tx, id, *document_id, uploaded, duplicate_copy)
                .await?;
        }
        Processed::Failed { reason } => local_files::mark_failed(&mut *tx, id, reason).await?,
        // Not final.
        _ => {}
    }
    tx.commit().await
}

/// Errors that may pass, and 401, leave the row alone; every other error is a Failed
/// Synchronization.
async fn record_error(
    pool: &SqlitePool,
    id: i64,
    sha256: &str,
    error: InstanceError,
) -> Result<Processed, sqlx::Error> {
    if error.is_transient()
        || matches!(
            error,
            InstanceError::Unauthorized { .. } | InstanceError::SignedOut
        )
    {
        return Ok(Processed::Interrupted(error));
    }
    let processed = Processed::Failed {
        reason: FailureReason::of_error(&error),
    };
    record_final(pool, id, sha256, &processed).await?;
    Ok(processed)
}

/// Why a rejected or failed answer failed: the Instance's message when it sent one, else the code
/// it came with, else rejected or could not store.
fn failure_of(result: &UploadResult) -> FailureReason {
    if let Some(message) = result.reason.as_deref().filter(|m| !m.trim().is_empty()) {
        return FailureReason::instance(message);
    }
    FailureReason::code(
        result
            .failure_code
            .unwrap_or(if result.status == UploadStatus::Rejected {
                FailureCode::Rejected
            } else {
                FailureCode::StoreFailed
            }),
    )
}

/// The path to upload `file` from, if the file on disk still has the size and mtime it had when it
/// was hashed (so the upload sends the content the `Idempotency-Key` names) and did not become a
/// link.
fn path_as_hashed(folder_path: &FolderPath, file: &LocalFile, hash: &FileHash) -> Option<PathBuf> {
    if is_behind_link(&folder_path.to_path_buf(), &file.relative_path) {
        return None;
    }
    let path = absolute_path(folder_path, &file.relative_path);
    let unchanged = std::fs::metadata(&path).is_ok_and(|metadata| {
        metadata.is_file()
            && i64::try_from(metadata.len()).ok() == Some(hash.size)
            && metadata.modified().map(to_ms).ok() == Some(hash.mtime)
    });
    unchanged.then_some(path)
}

/// The original file name: the last segment of the relative path.
fn file_name(relative_path: &str) -> &str {
    relative_path.rsplit('/').next().unwrap_or(relative_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::activity::ActivityKind;
    use crate::db::{local_files::LocalFileState, test_pool};
    use crate::hashing::Hasher;
    use crate::instance::fake::{Call, CallKind, FakeInstance};
    use crate::instance::{ArchiveMode, Capabilities, CertificateProblem, ChecksumKind};
    use crate::sync::decide;
    use crate::watched_folders::admission::test_links::move_behind_link;
    use std::fs;

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        folder_id: i64,
        fake: FakeInstance,
    }

    impl Fixture {
        async fn new(fake: FakeInstance) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let pool = test_pool().await;
            let folder_id = folders::add_folder(&pool, &dir.path().display().to_string(), None)
                .await
                .unwrap();
            Self {
                dir,
                pool,
                folder_id,
                fake,
            }
        }

        fn folder_path(&self) -> FolderPath {
            FolderPath::parse(self.dir.path().to_str().unwrap()).unwrap()
        }

        /// Writes and records a Local File and hashes it.
        async fn add(&self, relative: &str, content: &[u8]) -> (LocalFile, FileHash) {
            let path = absolute_path(&self.folder_path(), relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            let metadata = fs::metadata(&path).unwrap();
            let row = local_files::upsert_discovered(
                &self.pool,
                self.folder_id,
                relative,
                metadata.len() as i64,
                to_ms(metadata.modified().unwrap()),
            )
            .await
            .unwrap();
            let hash = Hasher::default()
                .hash_of(
                    &self.pool,
                    &self.folder_path(),
                    &row,
                    ChecksumKind::Sha256,
                    &CancelToken::default(),
                )
                .await
                .unwrap();
            (self.row(row.id).await, hash)
        }

        async fn row(&self, id: i64) -> LocalFile {
            local_files::get(&self.pool, id).await.unwrap().unwrap()
        }

        /// The row with `before`'s `updated_at`, to compare everything else.
        async fn unmarked_time(&self, id: i64, before: &LocalFile) -> LocalFile {
            LocalFile {
                updated_at: before.updated_at,
                ..self.row(id).await
            }
        }

        /// Decides against the stored index and processes, as the queue runner does.
        async fn sync(&self, file: &LocalFile, hash: &FileHash) -> Processed {
            let capabilities = Capabilities::BUILTIN_ARCHIVE;
            let checksums = decide::Checksums {
                sha256: &hash.sha256,
                md5: hash.md5.as_deref(),
            };
            let pool = self.pool.clone();
            let action = decide(Some(file), checksums, capabilities, |sha256| async move {
                Ok(
                    crate::db::remote_checksums::find_document_by_sha256(&pool, &sha256)
                        .await
                        .unwrap(),
                )
            })
            .await
            .unwrap();
            self.run(file, hash, action).await
        }

        async fn run(&self, file: &LocalFile, hash: &FileHash, action: Action) -> Processed {
            process(
                &self.pool,
                &self.fake,
                &self.folder_path(),
                file,
                hash,
                action,
                &CancelToken::default(),
            )
            .await
            .unwrap()
        }
    }

    fn answer(status: UploadStatus) -> UploadResult {
        UploadResult {
            status,
            document_id: None,
            document_ids: Vec::new(),
            duplicate_copy: None,
            reason: None,
            failure_code: None,
            tag_refused: false,
        }
    }

    #[tokio::test]
    async fn builtin_stored_links_the_new_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("2026/invoice.pdf", b"invoice").await;

        let outcome = fixture.sync(&file, &hash).await;

        let row = fixture.row(file.id).await;
        let document = fixture.fake.documents()[0].clone();
        assert_eq!(
            outcome,
            Processed::Synchronized {
                document_id: Some(document.id)
            }
        );
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(row.linked_document_id, Some(document.id));
        assert_eq!(
            row.last_uploaded_sha256.as_deref(),
            Some(hash.sha256.as_str())
        );
        assert_eq!(document.sha256.as_deref(), Some(hash.sha256.as_str()));
        // Only the file, with its original name and the hash as Idempotency-Key.
        assert_eq!(
            fixture.fake.calls(),
            vec![Call::Upload {
                filename: "invoice.pdf".into(),
                idempotency_key: hash.sha256.clone(),
                tag: None,
            }]
        );
    }

    /// The tags of the Documents on the fake, oldest first.
    fn tags_of(fake: &FakeInstance) -> Vec<Option<String>> {
        fake.documents()
            .into_iter()
            .map(|document| document.tag)
            .collect()
    }

    #[tokio::test]
    async fn uploads_carry_the_tag_the_folder_has_at_that_moment() {
        for fake in [
            FakeInstance::builtin(),
            FakeInstance::ngx(9),
            FakeInstance::ngx(10),
        ] {
            let fixture = Fixture::new(fake).await;
            for (n, tag) in [Some("Paperless Desktop"), Some("Invoice"), None]
                .into_iter()
                .enumerate()
            {
                folders::update_tag(&fixture.pool, fixture.folder_id, tag)
                    .await
                    .unwrap();
                let name = format!("{n}.pdf");
                let (file, hash) = fixture.add(&name, name.as_bytes()).await;
                let processed = fixture.run(&file, &hash, Action::UploadNew).await;
                if let Processed::AwaitingOutcome { task_id } = processed {
                    let tasks = fixture.fake.upload_tasks().unwrap();
                    tasks.upload_outcome(&task_id).await.unwrap();
                }
            }
            assert_eq!(
                tags_of(&fixture.fake),
                [
                    Some("Paperless Desktop".to_owned()),
                    Some("Invoice".to_owned()),
                    None
                ]
            );
        }
    }

    #[tokio::test]
    async fn an_upload_repeated_after_the_tag_changed_makes_no_second_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let set_tag = |tag| folders::update_tag(&fixture.pool, fixture.folder_id, Some(tag));
        let (file, hash) = fixture.add("a.pdf", b"a").await;
        set_tag("First").await.unwrap();
        fixture.run(&file, &hash, Action::UploadNew).await;
        set_tag("Second").await.unwrap();

        // As after a crash before the answer was recorded.
        let again = fixture.run(&file, &hash, Action::UploadNew).await;

        assert_eq!(
            again,
            Processed::Synchronized {
                document_id: Some(1)
            }
        );
        assert_eq!(fixture.fake.idempotent_replays(), 1);
        assert_eq!(tags_of(&fixture.fake), [Some("First".to_owned())]);
    }

    #[tokio::test]
    async fn a_file_that_was_not_sent_is_not_marked_as_started() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let not_sent = || {
            let error = InstanceError::Server { status: 503 };
            fixture
                .fake
                .fail_next(CallKind::Upload, InstanceError::NotSent(Box::new(error)));
        };
        let interrupted = Processed::Interrupted(InstanceError::Server { status: 503 });
        let (file, hash) = fixture.add("a.pdf", b"a").await;

        not_sent();
        let processed = fixture.run(&file, &hash, Action::UploadNew).await;
        assert_eq!(processed, interrupted);
        assert_eq!(fixture.row(file.id).await.upload_started_sha256, None);

        // An earlier upload whose answer was lost may still have arrived.
        fixture.fake.drop_next_upload_answer(false);
        fixture.run(&file, &hash, Action::UploadNew).await;
        let file = fixture.row(file.id).await;
        assert_eq!(file.upload_started_sha256.as_ref(), Some(&hash.sha256));
        not_sent();
        fixture.run(&file, &hash, Action::UploadNew).await;
        let row = fixture.row(file.id).await;
        assert_eq!(row.upload_started_sha256.as_ref(), Some(&hash.sha256));
    }

    #[tokio::test]
    async fn an_upload_refused_on_the_way_is_not_marked_as_started() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let (file, hash) = fixture.add("a.pdf", b"a").await;
        for (kind, action) in [
            (CallKind::Upload, Action::UploadNew),
            (CallKind::UploadVersion, Action::UploadVersion(1)),
        ] {
            for error in [
                InstanceError::ProxyRefused { status: 302 },
                InstanceError::ClientCertificate(CertificateProblem::Expired),
                InstanceError::HttpRefused { host: "nas".into() },
            ] {
                fixture.fake.fail_next(kind, error.clone());
                let processed = fixture.run(&file, &hash, action).await;
                assert_eq!(processed, Processed::Interrupted(error));
                assert_eq!(fixture.row(file.id).await.upload_started_sha256, None);
            }
        }
    }

    #[tokio::test]
    async fn a_tag_notice_that_cannot_be_stored_does_not_lose_the_upload() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        folders::update_tag(&fixture.pool, fixture.folder_id, Some("Scan"))
            .await
            .unwrap();
        sqlx::query(
            "CREATE TRIGGER broken BEFORE UPDATE ON watched_folders \
             BEGIN SELECT RAISE(ABORT, 'broken'); END",
        )
        .execute(&fixture.pool)
        .await
        .unwrap();
        fixture.fake.allow_tags(false);
        let (file, hash) = fixture.add("a.pdf", b"a").await;

        let processed = fixture.run(&file, &hash, Action::UploadNew).await;

        let Processed::AwaitingOutcome { task_id } = processed else {
            panic!("{processed:?}");
        };
        assert_eq!(fixture.row(file.id).await.task_id, Some(task_id));
    }

    #[tokio::test]
    async fn a_refused_tag_is_noted_on_the_folder_until_an_upload_carries_it() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        folders::update_tag(&fixture.pool, fixture.folder_id, Some("Scan"))
            .await
            .unwrap();
        for (allowed, name) in [(false, "a.pdf"), (true, "b.pdf")] {
            fixture.fake.allow_tags(allowed);
            let (file, hash) = fixture.add(name, name.as_bytes()).await;
            let processed = fixture.run(&file, &hash, Action::UploadNew).await;
            assert!(matches!(processed, Processed::AwaitingOutcome { .. }));
            let folder = folders::get_folder(&fixture.pool, fixture.folder_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(folder.tag_refused, !allowed);
        }
    }

    #[tokio::test]
    async fn builtin_duplicate_answer_links_the_existing_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"already there").await;
        // In the archive, but not in the local index yet.
        let existing = fixture.fake.add_document(&hash.sha256);

        let outcome = fixture.sync(&file, &hash).await;

        assert_eq!(
            outcome,
            Processed::Duplicate {
                document_id: existing,
                uploaded: true,
                duplicate_copy: None,
            }
        );
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Duplicate);
        assert_eq!(row.linked_document_id, Some(existing));
        assert_eq!(
            row.last_uploaded_sha256.as_deref(),
            Some(hash.sha256.as_str())
        );
        assert_eq!(fixture.fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn builtin_mark_duplicate_from_the_index_uploads_nothing() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"indexed").await;
        let existing = fixture.fake.add_document(&hash.sha256);
        crate::db::settings::set(
            &fixture.pool,
            crate::instance_settings::ARCHIVE_MODE_SETTING,
            &Some(ArchiveMode::Builtin),
        )
        .await
        .unwrap();
        crate::remote_index::refresh(&fixture.pool, &fixture.fake)
            .await
            .unwrap();

        let outcome = fixture.sync(&file, &hash).await;

        assert_eq!(
            outcome,
            Processed::Duplicate {
                document_id: existing,
                uploaded: false,
                duplicate_copy: None,
            }
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Duplicate);
        assert_eq!(row.linked_document_id, Some(existing));
        assert_eq!(row.last_uploaded_sha256, None);
    }

    #[tokio::test]
    async fn the_same_content_is_never_uploaded_twice() {
        {
            let fake = FakeInstance::builtin();
            let fixture = Fixture::new(fake).await;
            let (file, hash) = fixture.add("scan.pdf", b"once").await;
            fixture.sync(&file, &hash).await;

            // Touched without a content change: back to pending, then settled without an upload.
            let path = absolute_path(&fixture.folder_path(), "scan.pdf");
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60))
                .unwrap();
            let metadata = fs::metadata(&path).unwrap();
            let touched = local_files::upsert_discovered(
                &fixture.pool,
                fixture.folder_id,
                "scan.pdf",
                metadata.len() as i64,
                to_ms(metadata.modified().unwrap()),
            )
            .await
            .unwrap();
            assert_eq!(touched.state, LocalFileState::Pending);
            let hash = Hasher::default()
                .hash_of(
                    &fixture.pool,
                    &fixture.folder_path(),
                    &touched,
                    ChecksumKind::Sha256,
                    &CancelToken::default(),
                )
                .await
                .unwrap();
            let touched = fixture.row(file.id).await;

            assert_eq!(fixture.sync(&touched, &hash).await, Processed::Skipped);
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            assert_eq!(
                fixture.row(file.id).await.state,
                LocalFileState::Synchronized
            );
        }
    }

    #[tokio::test]
    async fn a_split_file_links_the_first_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("batch.pdf", b"three letters").await;
        fixture.fake.answer_next_upload(UploadResult {
            document_ids: vec![11, 12, 13],
            ..answer(UploadStatus::Stored)
        });

        let outcome = fixture.sync(&file, &hash).await;

        assert_eq!(
            outcome,
            Processed::Synchronized {
                document_id: Some(11)
            }
        );
        assert_eq!(fixture.row(file.id).await.linked_document_id, Some(11));
    }

    #[tokio::test]
    async fn queued_is_synchronized() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("big.pdf", b"later").await;
        fixture.fake.answer_next_upload(UploadResult {
            document_id: Some(5),
            ..answer(UploadStatus::Queued)
        });

        assert_eq!(
            fixture.sync(&file, &hash).await,
            Processed::Synchronized {
                document_id: Some(5)
            }
        );
        assert_eq!(
            fixture.row(file.id).await.state,
            LocalFileState::Synchronized
        );
    }

    #[tokio::test]
    async fn rejected_failed_and_unsupported_fail_with_the_reason_and_stay_failed() {
        {
            let fake = FakeInstance::builtin();
            let fixture = Fixture::new(fake.with_office_documents(false)).await;
            fixture.fake.answer_next_upload(UploadResult {
                reason: Some("Encrypted PDF".into()),
                ..answer(UploadStatus::Rejected)
            });
            fixture
                .fake
                .answer_next_upload(answer(UploadStatus::Failed));
            let cases = [
                ("locked.pdf", FailureReason::instance("Encrypted PDF")),
                // No message of the Instance's own: the app's code, no English text.
                ("broken.pdf", FailureReason::code(FailureCode::StoreFailed)),
                (
                    "letter.docx",
                    FailureReason::instance("Office documents are switched off (letter.docx)"),
                ),
            ];
            for (name, reason) in cases {
                let (file, hash) = fixture.add(name, name.as_bytes()).await;

                let outcome = fixture.sync(&file, &hash).await;

                assert_eq!(
                    outcome,
                    Processed::Failed {
                        reason: reason.clone()
                    },
                    "{name}"
                );
                let row = fixture.row(file.id).await;
                assert_eq!(row.state, LocalFileState::Failed, "{name}");
                assert_eq!(row.failure(), Some(reason));
                assert_eq!(row.next_attempt_at, None, "not retried on its own");
                assert_eq!(row.last_uploaded_sha256, None);
            }
            let due = local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
                .await
                .unwrap();
            assert!(due.is_empty());
        }
    }

    #[tokio::test]
    async fn other_4xx_errors_fail_too() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"x").await;
        fixture.fake.fail_next(
            CallKind::Upload,
            InstanceError::Forbidden {
                code: Some("missing_scope".into()),
                message: Some("The API key lacks the upload scope".into()),
            },
        );

        let outcome = fixture.sync(&file, &hash).await;

        // The app's code; the Instance's message goes with it as it is.
        let reason = FailureReason::with_detail(
            FailureCode::Forbidden,
            "The API key lacks the upload scope",
        );
        assert_eq!(
            outcome,
            Processed::Failed {
                reason: reason.clone()
            }
        );
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Failed);
        assert_eq!(row.failure(), Some(reason));
    }

    #[tokio::test]
    async fn transient_errors_and_401_leave_the_row_untouched() {
        let errors = [
            InstanceError::Network("offline".into()),
            InstanceError::Server { status: 503 },
            InstanceError::RateLimited {
                retry_after_secs: Some(30),
            },
            InstanceError::Unauthorized {
                code: None,
                message: None,
            },
        ];
        for error in errors {
            let fixture = Fixture::new(FakeInstance::builtin()).await;
            let (file, hash) = fixture.add("scan.pdf", b"x").await;
            fixture.fake.fail_next(CallKind::Upload, error.clone());

            let outcome = fixture.sync(&file, &hash).await;

            assert_eq!(outcome, Processed::Interrupted(error));
            // Unchanged but for the mark of the unanswered upload.
            assert_eq!(
                fixture.unmarked_time(file.id, &file).await,
                started(&file, &hash)
            );
            assert!(fixture.fake.documents().is_empty());
        }
    }

    #[tokio::test]
    async fn a_file_changed_since_hashing_is_not_uploaded() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"first").await;
        fs::write(
            absolute_path(&fixture.folder_path(), "scan.pdf"),
            b"second, longer",
        )
        .unwrap();

        assert_eq!(
            fixture.run(&file, &hash, Action::UploadNew).await,
            Processed::FileChanged
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
        assert_eq!(fixture.row(file.id).await.state, LocalFileState::Pending);
    }

    #[tokio::test]
    async fn a_file_that_became_a_link_since_hashing_is_not_uploaded() {
        for moved in ["Inbox/scan.pdf", "Inbox"] {
            for action in [Action::UploadNew, Action::UploadVersion(1)] {
                let fixture = Fixture::new(FakeInstance::builtin()).await;
                let (file, hash) = fixture.add("Inbox/scan.pdf", b"x").await;
                let outside = tempfile::tempdir().unwrap();
                let path = absolute_path(&fixture.folder_path(), moved);
                if !move_behind_link(&path, outside.path()) {
                    continue;
                }

                assert_eq!(
                    fixture.run(&file, &hash, action).await,
                    Processed::FileChanged,
                    "{moved}, {action:?}"
                );
                assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
                assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 0);
            }
        }
    }

    /// An Instance whose Linked Document is gone; while it answers that, the folder at `folder`
    /// becomes a link.
    struct LinksDuringVersion {
        fake: FakeInstance,
        folder: PathBuf,
        outside: tempfile::TempDir,
    }

    #[async_trait::async_trait]
    impl InstanceClient for LinksDuringVersion {
        fn capabilities(&self) -> Capabilities {
            InstanceClient::capabilities(&self.fake)
        }

        async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError> {
            InstanceClient::upload(&self.fake, file).await
        }

        async fn upload_version(
            &self,
            _document_id: i64,
            _path: &std::path::Path,
            _filename: &str,
            _comment: &str,
        ) -> Result<UploadResult, InstanceError> {
            assert!(move_behind_link(&self.folder, self.outside.path()));
            Err(InstanceError::NotFound)
        }

        async fn find_document_by_checksum(
            &self,
            checksum: &str,
        ) -> Result<Option<i64>, InstanceError> {
            InstanceClient::find_document_by_checksum(&self.fake, checksum).await
        }
    }

    #[tokio::test]
    async fn the_fallback_to_a_new_document_checks_for_a_link_again() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("Inbox/scan.pdf", b"x").await;
        let client = LinksDuringVersion {
            fake: FakeInstance::builtin(),
            folder: absolute_path(&fixture.folder_path(), "Inbox"),
            outside: tempfile::tempdir().unwrap(),
        };

        let outcome = process(
            &fixture.pool,
            &client,
            &fixture.folder_path(),
            &file,
            &hash,
            Action::UploadVersion(1),
            &CancelToken::default(),
        )
        .await
        .unwrap();

        assert_eq!(outcome, Processed::FileChanged);
        assert_eq!(client.fake.call_count(CallKind::Upload), 0);
    }

    #[tokio::test]
    async fn a_removed_folder_sends_nothing() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"x").await;
        let cancellations = crate::watched_folders::cancel::FolderCancellations::default();
        let token = cancellations.token(fixture.folder_id);
        cancellations.cancel(fixture.folder_id);

        let outcome = process(
            &fixture.pool,
            &fixture.fake,
            &fixture.folder_path(),
            &file,
            &hash,
            Action::UploadNew,
            &token,
        )
        .await
        .unwrap();

        assert_eq!(outcome, Processed::Cancelled);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 0);
    }

    #[tokio::test]
    async fn uploading_leaves_the_local_file_untouched() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"keep me").await;
        let path = absolute_path(&fixture.folder_path(), "scan.pdf");
        let before = fs::metadata(&path).unwrap().modified().unwrap();

        fixture.sync(&file, &hash).await;

        assert_eq!(fs::read(&path).unwrap(), b"keep me");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    /// Changes the content of a synchronized Local File and records and hashes it again, as the
    /// watcher and the hasher do.
    async fn change(fixture: &Fixture, file: &LocalFile, content: &[u8]) -> (LocalFile, FileHash) {
        let path = absolute_path(&fixture.folder_path(), &file.relative_path);
        fs::write(&path, content).unwrap();
        // Make sure the mtime moves even on coarse file systems.
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
            .unwrap();
        let metadata = fs::metadata(&path).unwrap();
        let row = local_files::upsert_discovered(
            &fixture.pool,
            fixture.folder_id,
            &file.relative_path,
            metadata.len() as i64,
            to_ms(metadata.modified().unwrap()),
        )
        .await
        .unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        let hash = Hasher::default()
            .hash_of(
                &fixture.pool,
                &fixture.folder_path(),
                &row,
                ChecksumKind::Sha256,
                &CancelToken::default(),
            )
            .await
            .unwrap();
        (fixture.row(file.id).await, hash)
    }

    #[tokio::test]
    async fn builtin_a_changed_file_becomes_a_version_of_the_same_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("contract.pdf", b"draft").await;
        fixture.sync(&file, &hash).await;
        let document = fixture.fake.documents()[0].id;

        let (changed, new_hash) = change(&fixture, &file, b"signed version").await;
        let outcome = fixture.sync(&changed, &new_hash).await;

        assert_eq!(
            outcome,
            Processed::Synchronized {
                document_id: Some(document)
            }
        );
        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 1, "no new Document");
        assert_eq!(documents[0].versions, 2);
        assert_eq!(
            documents[0].sha256.as_deref(),
            Some(new_hash.sha256.as_str())
        );
        assert!(fixture.fake.calls().contains(&Call::UploadVersion {
            document_id: document,
            filename: "contract.pdf".into(),
            comment: VERSION_COMMENT.into(),
        }));
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(row.linked_document_id, Some(document));
        assert_eq!(
            row.last_uploaded_sha256.as_deref(),
            Some(new_hash.sha256.as_str())
        );

        // The same content is not sent again.
        assert_eq!(
            fixture.sync(&fixture.row(file.id).await, &new_hash).await,
            Processed::Skipped
        );
        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 1);
    }

    #[tokio::test]
    async fn a_deleted_linked_document_falls_back_to_a_new_upload() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("contract.pdf", b"draft").await;
        fixture.sync(&file, &hash).await;
        let old = fixture.row(file.id).await.linked_document_id.unwrap();
        assert!(fixture.fake.delete_document(old));

        let (changed, new_hash) = change(&fixture, &file, b"signed version").await;
        let outcome = fixture.sync(&changed, &new_hash).await;

        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 1);
        let new = documents[0].id;
        assert_ne!(new, old);
        assert_eq!(
            outcome,
            Processed::Synchronized {
                document_id: Some(new)
            }
        );
        assert_eq!(fixture.fake.call_count(CallKind::UploadVersion), 1);
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 2);
        let row = fixture.row(file.id).await;
        assert_eq!(row.linked_document_id, Some(new));
        assert_eq!(row.state, LocalFileState::Synchronized);
    }

    #[tokio::test]
    async fn a_version_refused_by_the_archive_becomes_a_new_document() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("contract.pdf", b"draft").await;
        fixture.fake.fail_next(
            CallKind::UploadVersion,
            InstanceError::NotSupported("File versions is not supported".into()),
        );

        let outcome = fixture.run(&file, &hash, Action::UploadVersion(3)).await;

        let new = fixture.fake.documents()[0].id;
        assert_eq!(
            outcome,
            Processed::Synchronized {
                document_id: Some(new)
            }
        );
        assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
    }

    #[tokio::test]
    async fn version_upload_errors_follow_the_upload_rules() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("contract.pdf", b"draft").await;
        fixture.sync(&file, &hash).await;
        let document = fixture.row(file.id).await.linked_document_id.unwrap();
        let (changed, new_hash) = change(&fixture, &file, b"signed version").await;

        fixture.fake.fail_next(
            CallKind::UploadVersion,
            InstanceError::Server { status: 502 },
        );
        let outcome = fixture
            .run(&changed, &new_hash, Action::UploadVersion(document))
            .await;
        assert_eq!(
            outcome,
            Processed::Interrupted(InstanceError::Server { status: 502 })
        );
        assert_eq!(
            fixture.unmarked_time(file.id, &changed).await,
            started(&changed, &new_hash)
        );

        fixture.fake.fail_next(
            CallKind::UploadVersion,
            InstanceError::UnsupportedFile {
                reason: "not a PDF".into(),
            },
        );
        let outcome = fixture
            .run(&changed, &new_hash, Action::UploadVersion(document))
            .await;
        assert_eq!(
            outcome,
            Processed::Failed {
                reason: FailureReason::instance("not a PDF")
            }
        );
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Failed);
        assert_eq!(row.linked_document_id, Some(document), "the link stays");
        assert_eq!(fixture.fake.documents()[0].versions, 1);
    }

    /// `file` as an upload of `hash` that got no answer leaves it: marked as started.
    fn started(file: &LocalFile, hash: &FileHash) -> LocalFile {
        LocalFile {
            upload_started_sha256: Some(hash.sha256.clone()),
            ..file.clone()
        }
    }

    #[test]
    fn the_file_name_is_the_last_path_segment() {
        assert_eq!(file_name("a/b/scan.pdf"), "scan.pdf");
        assert_eq!(file_name("scan.pdf"), "scan.pdf");
    }

    /// The Activity log as (kind, file, Document, reason), oldest first.
    async fn activity_log(
        fixture: &Fixture,
    ) -> Vec<(ActivityKind, String, Option<i64>, Option<FailureReason>)> {
        let mut entries: Vec<_> = activity::list(&fixture.pool)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| {
                assert_eq!(entry.folder_path, fixture.folder_path().to_string());
                (
                    entry.kind,
                    entry.relative_path,
                    entry.document_id,
                    entry.reason,
                )
            })
            .collect();
        entries.reverse();
        entries
    }

    #[tokio::test]
    async fn builtin_outcomes_go_into_the_activity_log() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        // Uploaded, then changed into a Document Version.
        let (contract, hash) = fixture.add("2026/contract.pdf", b"draft").await;
        fixture.sync(&contract, &hash).await;
        let document = fixture.fake.documents()[0].id;
        let (changed, new_hash) = change(&fixture, &contract, b"signed").await;
        fixture.sync(&changed, &new_hash).await;
        // A Duplicate answered by the Instance.
        let (copy, copy_hash) = fixture.add("copy.pdf", b"already there").await;
        let existing = fixture.fake.add_document(&copy_hash.sha256);
        fixture.sync(&copy, &copy_hash).await;
        // A Failed Synchronization.
        let (broken, broken_hash) = fixture.add("broken.pdf", b"broken").await;
        fixture.fake.answer_next_upload(UploadResult {
            reason: Some("Encrypted PDF".into()),
            ..answer(UploadStatus::Failed)
        });
        fixture.sync(&broken, &broken_hash).await;
        // Nothing happened: skipped, interrupted.
        assert_eq!(
            fixture
                .sync(&fixture.row(contract.id).await, &new_hash)
                .await,
            Processed::Skipped
        );
        let (offline, offline_hash) = fixture.add("offline.pdf", b"offline").await;
        fixture
            .fake
            .fail_next(CallKind::Upload, InstanceError::Network("offline".into()));
        fixture.sync(&offline, &offline_hash).await;

        assert_eq!(
            activity_log(&fixture).await,
            vec![
                (
                    ActivityKind::Uploaded,
                    "2026/contract.pdf".into(),
                    Some(document),
                    None
                ),
                (
                    ActivityKind::VersionUploaded,
                    "2026/contract.pdf".into(),
                    Some(document),
                    None
                ),
                (
                    ActivityKind::Duplicate,
                    "copy.pdf".into(),
                    Some(existing),
                    None
                ),
                (
                    ActivityKind::Failed,
                    "broken.pdf".into(),
                    None,
                    Some(FailureReason::instance("Encrypted PDF"))
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_version_that_falls_back_to_a_new_document_is_logged_as_uploaded() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("contract.pdf", b"draft").await;
        fixture.sync(&file, &hash).await;
        let old = fixture.row(file.id).await.linked_document_id.unwrap();
        assert!(fixture.fake.delete_document(old));

        let (changed, new_hash) = change(&fixture, &file, b"signed").await;
        fixture.sync(&changed, &new_hash).await;

        let new = fixture.fake.documents()[0].id;
        let log = activity_log(&fixture).await;
        assert_eq!(log.len(), 2);
        assert_eq!(
            log[1],
            (
                ActivityKind::Uploaded,
                "contract.pdf".into(),
                Some(new),
                None
            )
        );
    }

    #[tokio::test]
    async fn a_duplicate_found_in_the_index_is_logged() {
        let fixture = Fixture::new(FakeInstance::builtin()).await;
        let (file, hash) = fixture.add("scan.pdf", b"indexed").await;

        fixture.run(&file, &hash, Action::MarkDuplicate(42)).await;

        assert_eq!(
            activity_log(&fixture).await,
            vec![(ActivityKind::Duplicate, "scan.pdf".into(), Some(42), None)]
        );
    }
}
