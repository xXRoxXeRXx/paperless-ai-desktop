//! Waiting for the outcome of an upload (Paperless-ngx).
//!
//! Paperless-ngx answers `post_document/` and `update_version/` with a task id only; whether the
//! file became a Document, was a Duplicate or failed is learnt from the client's
//! [`crate::instance::UploadTasks::upload_outcome`].
//! [`super::process`] leaves such a Local File `pending` with its task, the uploaded SHA-256 and
//! the time of the upload; it is not uploaded again. [`poll_due`] asks for every awaited outcome
//! that is due: every [`FAST_POLL`] during the first [`FAST_PERIOD`], then every [`SLOW_POLL`].
//! After [`GIVE_UP_AFTER`] without an outcome the file becomes a Failed Synchronization
//! ([`FailureCode::NoOutcome`]), unless it changed meanwhile: then its new content goes back into the queue.
//!
//! The queue runner calls [`poll_due`] on each run, so pausing Synchronization stops polling too.
//! The tasks are stored on the rows, so a restart resumes polling for every one of them.

use super::process::{failure_of, linked_document, record_activity, record_outcome};
use super::retry::Interruption;
use super::Processed;
use crate::db::{local_files, local_files::AwaitedUpload};
use crate::failure::{FailureCode, FailureReason};
use crate::instance::{InstanceClient, InstanceError, UploadStatus};
use sqlx::SqlitePool;
use std::time::Duration;

/// How often an outcome is asked for during the first [`FAST_PERIOD`] after the upload.
pub const FAST_POLL: Duration = Duration::from_secs(5);
/// How long after an upload [`FAST_POLL`] applies.
pub const FAST_PERIOD: Duration = Duration::from_secs(60);
/// How often an outcome is asked for after the [`FAST_PERIOD`].
pub const SLOW_POLL: Duration = Duration::from_secs(30);
/// Without an outcome this long after the upload, the file becomes a Failed Synchronization.
pub const GIVE_UP_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Most awaited outcomes asked for in one call of [`poll_due`].
const BATCH: i64 = 100;

fn ms(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// When to ask next for the outcome of an upload sent at `started_at`, asked at `now`.
pub fn next_poll_at(started_at: i64, now: i64) -> i64 {
    let interval = if now.saturating_sub(started_at) < ms(FAST_PERIOD) {
        FAST_POLL
    } else {
        SLOW_POLL
    };
    now.saturating_add(ms(interval))
}

/// What one call of [`poll_due`] learnt.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Polled {
    /// The final outcomes recorded (Synchronized, Duplicate or Failed), one per Local File.
    pub outcomes: Vec<Processed>,
    /// A call that did not get through (offline, 5xx, 429, 401): polling stopped there, and the
    /// rest stays due.
    pub interruption: Option<InstanceError>,
}

/// Asks for the outcome of every awaited upload whose poll is due at `now` and records what
/// Paperless-ngx reports.
pub async fn poll_due(
    pool: &SqlitePool,
    client: &dyn InstanceClient,
    now: i64,
) -> Result<Polled, sqlx::Error> {
    let mut polled = Polled::default();
    // An Instance that answers every upload at once leaves no upload awaiting an outcome.
    let Some(tasks) = client.upload_tasks() else {
        return Ok(polled);
    };
    for upload in local_files::list_due_outcomes(pool, now, BATCH).await? {
        match tasks.upload_outcome(&upload.task_id).await {
            Ok(result) if matches!(result.status, UploadStatus::Pending { .. }) => {
                still_waiting(pool, &upload, now, &mut polled).await?;
            }
            Ok(result) => {
                let processed = if upload.sha256.as_deref() == Some(upload.task_sha256.as_str()) {
                    record_outcome(
                        pool,
                        upload.id,
                        &upload.task_sha256,
                        result,
                        upload.task_version_of,
                    )
                    .await?
                } else {
                    settle_changed(pool, &upload, result).await?
                };
                log_outcome(&upload, &processed);
                record_activity(
                    pool,
                    &upload.folder_path,
                    &upload.relative_path,
                    &processed,
                    upload.task_version_of,
                )
                .await?;
                polled.outcomes.push(processed);
            }
            Err(error) if Interruption::of(&error).is_some() => {
                polled.interruption = Some(error);
                break;
            }
            Err(error) => {
                log::warn!(
                    "{}: cannot ask for the outcome of task {}: {error}",
                    upload.relative_path,
                    upload.task_id
                );
                still_waiting(pool, &upload, now, &mut polled).await?;
            }
        }
    }
    Ok(polled)
}

/// No outcome yet: ask again later, or give up after [`GIVE_UP_AFTER`]. A file that changed
/// meanwhile is not failed: its new content goes back into the queue.
async fn still_waiting(
    pool: &SqlitePool,
    upload: &AwaitedUpload,
    now: i64,
    polled: &mut Polled,
) -> Result<(), sqlx::Error> {
    if now.saturating_sub(upload.task_started_at) < ms(GIVE_UP_AFTER) {
        return local_files::schedule_poll(
            pool,
            upload.id,
            next_poll_at(upload.task_started_at, now),
        )
        .await;
    }
    log::warn!(
        "{}: no outcome for task {} after {} h",
        upload.relative_path,
        upload.task_id,
        GIVE_UP_AFTER.as_secs() / 3600
    );
    if upload.sha256.as_deref() != Some(upload.task_sha256.as_str()) {
        log::info!(
            "{}: changed since that upload, its new content goes back into the queue",
            upload.relative_path
        );
        return local_files::abandon_task_of_changed(pool, upload.id).await;
    }
    let reason = FailureReason::code(FailureCode::NoOutcome);
    local_files::mark_failed(pool, upload.id, &reason).await?;
    let processed = Processed::Failed { reason };
    record_activity(
        pool,
        &upload.folder_path,
        &upload.relative_path,
        &processed,
        upload.task_version_of,
    )
    .await?;
    polled.outcomes.push(processed);
    Ok(())
}

/// The outcome of an upload whose Local File changed meanwhile: what reached Paperless-ngx is
/// recorded (so a new content becomes a Document Version of it), and the file goes back into the
/// queue for its new content.
async fn settle_changed(
    pool: &SqlitePool,
    upload: &AwaitedUpload,
    result: crate::instance::UploadResult,
) -> Result<Processed, sqlx::Error> {
    let document_id = linked_document(&result, upload.task_version_of);
    let (linked, uploaded, processed) = match result.status {
        UploadStatus::Rejected | UploadStatus::Failed => (
            None,
            None,
            Processed::Failed {
                reason: failure_of(&result),
            },
        ),
        UploadStatus::Duplicate if document_id.is_some() => (
            document_id,
            Some(upload.task_sha256.as_str()),
            Processed::Duplicate {
                document_id: document_id.unwrap_or_default(),
                uploaded: true,
                duplicate_copy: result.duplicate_copy,
            },
        ),
        _ => (
            document_id,
            Some(upload.task_sha256.as_str()),
            Processed::Synchronized { document_id },
        ),
    };
    local_files::settle_outcome_of_changed(
        pool,
        upload.id,
        linked,
        uploaded,
        result.duplicate_copy,
    )
    .await?;
    Ok(processed)
}

fn log_outcome(upload: &AwaitedUpload, processed: &Processed) {
    let path = &upload.relative_path;
    match processed {
        Processed::Synchronized {
            document_id: Some(id),
        } => log::info!("{path}: stored by Paperless-ngx as Document {id}"),
        Processed::Duplicate {
            document_id,
            duplicate_copy: Some(copy),
            ..
        } => log::info!("{path}: Duplicate of Document {document_id}, Duplicate Copy {copy}"),
        Processed::Duplicate { document_id, .. } => {
            log::info!("{path}: Duplicate of Document {document_id} (by Paperless-ngx)")
        }
        Processed::Failed { reason } => log::warn!("{path}: Paperless-ngx failed: {reason}"),
        other => log::info!("{path}: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::activity::{self, ActivityKind};
    use crate::db::{
        folders, local_files::LocalFile, local_files::LocalFileState, now_ms, test_pool, to_ms,
    };
    use crate::hashing::{absolute_path, FileHash, Hasher};
    use crate::instance::fake::{CallKind, FakeInstance};
    use crate::sync::{process, Action};
    use crate::watched_folders::cancel::CancelToken;
    use crate::watched_folders::paths::FolderPath;
    use std::fs;
    use std::sync::Arc;

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        folder_id: i64,
        fake: Arc<FakeInstance>,
    }

    impl Fixture {
        async fn new(fake: FakeInstance) -> Self {
            Self::with(
                test_pool().await,
                tempfile::tempdir().unwrap(),
                Arc::new(fake),
            )
            .await
        }

        async fn with(pool: SqlitePool, dir: tempfile::TempDir, fake: Arc<FakeInstance>) -> Self {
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

        fn checksum(&self) -> crate::instance::ChecksumKind {
            self.fake.capabilities().checksum
        }

        async fn add(&self, relative: &str, content: &[u8]) -> (LocalFile, FileHash) {
            let path = absolute_path(&self.folder_path(), relative);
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
                    self.checksum(),
                    &CancelToken::default(),
                )
                .await
                .unwrap();
            (self.row(row.id).await, hash)
        }

        async fn row(&self, id: i64) -> LocalFile {
            local_files::get(&self.pool, id).await.unwrap().unwrap()
        }

        /// Uploads a file as new; Paperless-ngx answers with a task.
        async fn upload(&self, relative: &str, content: &[u8]) -> (LocalFile, FileHash) {
            let (file, hash) = self.add(relative, content).await;
            let processed = process(
                &self.pool,
                self.fake.as_ref(),
                &self.folder_path(),
                &file,
                &hash,
                Action::UploadNew,
                &CancelToken::default(),
            )
            .await
            .unwrap();
            assert!(
                matches!(processed, Processed::AwaitingOutcome { .. }),
                "{processed:?}"
            );
            (self.row(file.id).await, hash)
        }

        /// Uploads changed content of `relative` as a Document Version of `document_id`;
        /// Paperless-ngx answers with a task.
        async fn upload_version(&self, relative: &str, content: &[u8], document_id: i64) {
            let (file, hash) = self.add(relative, content).await;
            let processed = process(
                &self.pool,
                self.fake.as_ref(),
                &self.folder_path(),
                &file,
                &hash,
                Action::UploadVersion(document_id),
                &CancelToken::default(),
            )
            .await
            .unwrap();
            assert!(
                matches!(processed, Processed::AwaitingOutcome { .. }),
                "{processed:?}"
            );
        }

        /// Writes new content to `relative` and records it as the scanner does.
        async fn change(&self, relative: &str, content: &[u8]) {
            let path = absolute_path(&self.folder_path(), relative);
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
            .unwrap();
        }

        /// Polls as if `after` had passed since now.
        async fn poll_after(&self, after: Duration) -> Polled {
            poll_due(&self.pool, self.fake.as_ref(), now_ms() + ms(after))
                .await
                .unwrap()
        }

        async fn activity(
            &self,
        ) -> Vec<(
            ActivityKind,
            Option<i64>,
            Option<i64>,
            Option<FailureReason>,
        )> {
            let mut entries: Vec<_> = activity::list(&self.pool)
                .await
                .unwrap()
                .into_iter()
                .map(|e| {
                    (
                        e.kind,
                        e.document_id,
                        e.duplicate_copy_document_id,
                        e.reason,
                    )
                })
                .collect();
            entries.reverse();
            entries
        }
    }

    const BOTH: [u32; 2] = [9, 10];

    #[tokio::test]
    async fn a_pending_upload_waits_in_the_queue_with_its_task_and_is_not_uploaded_again() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api).with_pending_polls(3)).await;
            let (file, hash) = fixture.upload("scan.pdf", b"scan").await;

            assert_eq!(file.state, LocalFileState::Pending, "API {api}");
            assert!(file.task_id.is_some());
            assert_eq!(file.task_sha256.as_deref(), Some(hash.sha256.as_str()));
            assert!(file.task_started_at.is_some());
            assert_eq!(file.last_uploaded_sha256, None, "not synchronized yet");
            // Not taken by the queue, so not uploaded again.
            let due = local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
                .await
                .unwrap();
            assert!(due.is_empty());
            assert_eq!(
                local_files::count_due_pending(&fixture.pool, i64::MAX)
                    .await
                    .unwrap(),
                0
            );
            assert_eq!(
                local_files::count_awaiting_outcome(&fixture.pool)
                    .await
                    .unwrap(),
                1
            );
            // Counted as queued for its Watched Folder.
            let counts = local_files::counts_by_folder(&fixture.pool).await.unwrap();
            assert_eq!(counts[&fixture.folder_id].pending, 1);
            // Nothing in the Activity log until the outcome is known.
            assert!(fixture.activity().await.is_empty());
        }
    }

    #[tokio::test]
    async fn stored_links_the_new_document() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api).with_pending_polls(2)).await;
            let (file, hash) = fixture.upload("invoice.pdf", b"invoice").await;

            // Not due before the first poll interval.
            assert_eq!(fixture.poll_after(Duration::ZERO).await, Polled::default());
            // Pending twice, then stored.
            for poll in 1..=2 {
                let polled = fixture.poll_after(FAST_POLL * poll).await;
                assert!(polled.outcomes.is_empty(), "API {api}");
                assert_eq!(fixture.row(file.id).await.state, LocalFileState::Pending);
            }
            let polled = fixture.poll_after(FAST_POLL * 3).await;

            let document = fixture.fake.documents()[0].id;
            assert_eq!(
                polled.outcomes,
                vec![Processed::Synchronized {
                    document_id: Some(document)
                }],
                "API {api}"
            );
            let row = fixture.row(file.id).await;
            assert_eq!(row.state, LocalFileState::Synchronized);
            assert_eq!(row.linked_document_id, Some(document));
            assert_eq!(
                row.last_uploaded_sha256.as_deref(),
                Some(hash.sha256.as_str())
            );
            assert_eq!(row.task_sha256, None);
            assert_eq!(fixture.fake.call_count(CallKind::Upload), 1);
            assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 3);
            assert_eq!(
                fixture.activity().await,
                vec![(ActivityKind::Uploaded, Some(document), None, None)]
            );
            // Polled no more.
            assert_eq!(fixture.poll_after(GIVE_UP_AFTER).await, Polled::default());
        }
    }

    #[tokio::test]
    async fn duplicate_links_the_existing_document_and_keeps_the_duplicate_copy() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api)).await;
            let (_, existing_hash) = fixture.add("original.pdf", b"same content").await;
            let checksum = if api >= 10 {
                existing_hash.sha256.clone()
            } else {
                existing_hash.md5.clone().unwrap()
            };
            let existing = fixture.fake.add_document(&checksum);
            let (file, hash) = fixture.upload("copy.pdf", b"same content").await;

            let polled = fixture.poll_after(FAST_POLL).await;

            // 2.x makes no Document; 3.x keeps a Duplicate Copy.
            let copy = (api >= 10).then(|| {
                fixture
                    .fake
                    .documents()
                    .iter()
                    .map(|document| document.id)
                    .find(|id| *id != existing)
                    .unwrap()
            });
            assert_eq!(
                polled.outcomes,
                vec![Processed::Duplicate {
                    document_id: existing,
                    uploaded: true,
                    duplicate_copy: copy,
                }],
                "API {api}"
            );
            let row = fixture.row(file.id).await;
            assert_eq!(row.state, LocalFileState::Duplicate);
            assert_eq!(row.linked_document_id, Some(existing));
            assert_eq!(row.duplicate_copy_document_id, copy);
            assert_eq!(
                row.last_uploaded_sha256.as_deref(),
                Some(hash.sha256.as_str())
            );
            assert_eq!(
                fixture.activity().await,
                vec![(ActivityKind::Duplicate, Some(existing), copy, None)]
            );
        }
    }

    #[tokio::test]
    async fn failed_fails_with_the_reason() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api)).await;
            fixture.fake.fail_next_task("Encrypted PDF");
            let (file, _) = fixture.upload("locked.pdf", b"locked").await;

            let polled = fixture.poll_after(FAST_POLL).await;

            let reason = polled
                .outcomes
                .first()
                .and_then(|outcome| match outcome {
                    Processed::Failed { reason } => Some(reason.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("API {api}: {polled:?}"));
            assert_eq!(
                reason,
                FailureReason::instance("Encrypted PDF"),
                "API {api}"
            );
            let row = fixture.row(file.id).await;
            assert_eq!(row.state, LocalFileState::Failed);
            assert_eq!(row.failure(), Some(reason.clone()));
            assert_eq!(row.task_id, None);
            assert_eq!(row.task_sha256, None);
            assert_eq!(row.last_uploaded_sha256, None);
            assert_eq!(
                fixture.activity().await,
                vec![(ActivityKind::Failed, None, None, Some(reason))]
            );
            // A retry uploads it again.
            local_files::retry_failed(&fixture.pool, None)
                .await
                .unwrap();
            let due = local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
                .await
                .unwrap();
            assert_eq!(due.len(), 1);
        }
    }

    #[tokio::test]
    async fn no_outcome_after_24_hours_is_a_failed_synchronization() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api).with_pending_polls(u32::MAX)).await;
            let (file, _) = fixture.upload("slow.pdf", b"slow").await;

            let polled = fixture
                .poll_after(GIVE_UP_AFTER - Duration::from_secs(60))
                .await;
            assert!(polled.outcomes.is_empty(), "API {api}");
            assert_eq!(fixture.row(file.id).await.state, LocalFileState::Pending);

            let polled = fixture
                .poll_after(GIVE_UP_AFTER + Duration::from_secs(60))
                .await;

            assert_eq!(
                polled.outcomes,
                vec![Processed::Failed {
                    reason: FailureReason::code(FailureCode::NoOutcome)
                }]
            );
            let row = fixture.row(file.id).await;
            assert_eq!(row.state, LocalFileState::Failed);
            assert_eq!(row.failure_code, Some(FailureCode::NoOutcome));
            assert_eq!(row.failure_reason, None, "no English text");
            assert_eq!(
                fixture.activity().await,
                vec![(
                    ActivityKind::Failed,
                    None,
                    None,
                    Some(FailureReason::code(FailureCode::NoOutcome))
                )]
            );
        }
    }

    #[tokio::test]
    async fn no_outcome_after_24_hours_for_a_file_changed_meanwhile_queues_its_new_content() {
        for api in BOTH {
            let fixture = Fixture::new(FakeInstance::ngx(api).with_pending_polls(u32::MAX)).await;
            let (file, _) = fixture.upload("slow.pdf", b"slow").await;
            fixture.change("slow.pdf", b"changed while waiting").await;

            let polled = fixture
                .poll_after(GIVE_UP_AFTER + Duration::from_secs(60))
                .await;

            assert_eq!(polled, Polled::default(), "API {api}");
            let row = fixture.row(file.id).await;
            assert_eq!(row.state, LocalFileState::Pending, "API {api}");
            assert_eq!(row.failure_reason, None);
            assert_eq!(row.task_id, None);
            assert_eq!(row.task_sha256, None);
            assert_eq!(row.task_started_at, None);
            assert_eq!(
                fixture.activity().await,
                vec![],
                "no Failed Synchronization"
            );
            let due = local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
                .await
                .unwrap();
            assert_eq!(due.len(), 1, "the new content is due");
            assert!(local_files::list_due_outcomes(&fixture.pool, i64::MAX, 50)
                .await
                .unwrap()
                .is_empty());
        }
    }

    fn sha256_hex(content: &[u8]) -> String {
        format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(content))
    }

    /// Paperless-ngx 3.x deleting Duplicates, with `contract.pdf` synchronized as one Document and
    /// `other.pdf` (content `signed`) as another. Answers the fixture and both Documents.
    async fn two_documents_deleting_duplicates() -> (Fixture, i64, i64, i64) {
        let fixture = Fixture::new(FakeInstance::ngx(10).with_delete_duplicates()).await;
        let (contract, _) = fixture.upload("contract.pdf", b"draft").await;
        fixture.upload("other.pdf", b"signed").await;
        fixture.poll_after(FAST_POLL).await;
        let documents = fixture.fake.documents();
        assert_eq!(documents.len(), 2);
        let linked = fixture.row(contract.id).await.linked_document_id.unwrap();
        let other = documents.iter().find(|d| d.id != linked).unwrap().id;
        (fixture, contract.id, linked, other)
    }

    #[tokio::test]
    async fn a_document_version_answered_as_a_duplicate_keeps_its_linked_document() {
        // The new content is another Document's, or the Linked Document's own first upload.
        for (content, named_other) in [(&b"signed"[..], true), (&b"draft"[..], false)] {
            let (fixture, contract, linked, other) = two_documents_deleting_duplicates().await;
            fixture
                .upload_version("contract.pdf", content, linked)
                .await;

            let polled = fixture.poll_after(FAST_POLL).await;

            assert_eq!(
                polled.outcomes,
                vec![Processed::Duplicate {
                    document_id: linked,
                    uploaded: true,
                    duplicate_copy: None,
                }],
                "other: {named_other}"
            );
            let row = fixture.row(contract).await;
            assert_eq!(row.state, LocalFileState::Duplicate);
            assert_eq!(row.linked_document_id, Some(linked), "not {other}");
            assert_eq!(row.last_uploaded_sha256, Some(sha256_hex(content)));
            assert_eq!(row.task_sha256, None);
            assert_eq!(fixture.fake.document(linked).unwrap().versions, 1);
            assert_eq!(fixture.fake.documents().len(), 2, "nothing stored");
        }
    }

    #[tokio::test]
    async fn a_document_version_answered_as_a_duplicate_after_a_change_keeps_its_linked_document() {
        let (fixture, contract, linked, other) = two_documents_deleting_duplicates().await;
        fixture
            .upload_version("contract.pdf", b"signed", linked)
            .await;
        // Changed again before the outcome arrives.
        fixture.change("contract.pdf", b"signed and stamped").await;

        let polled = fixture.poll_after(FAST_POLL).await;

        assert_eq!(
            polled.outcomes,
            vec![Processed::Duplicate {
                document_id: linked,
                uploaded: true,
                duplicate_copy: None,
            }]
        );
        let row = fixture.row(contract).await;
        assert_eq!(row.state, LocalFileState::Pending, "the new content is due");
        assert_eq!(row.linked_document_id, Some(linked), "not {other}");
        assert_eq!(row.last_uploaded_sha256, Some(sha256_hex(b"signed")));
        assert_eq!(row.task_sha256, None);
    }

    #[test]
    fn polls_every_5_s_for_a_minute_then_every_30_s() {
        let start = 1_000_000;
        assert_eq!(next_poll_at(start, start), start + 5_000);
        assert_eq!(next_poll_at(start, start + 59_999), start + 59_999 + 5_000);
        assert_eq!(next_poll_at(start, start + 60_000), start + 60_000 + 30_000);
        assert_eq!(
            next_poll_at(start, start + 3_600_000),
            start + 3_600_000 + 30_000
        );
    }

    #[tokio::test]
    async fn the_poll_schedule_is_stored_on_the_row() {
        let fixture = Fixture::new(FakeInstance::ngx(10).with_pending_polls(u32::MAX)).await;
        let (file, _) = fixture.upload("scan.pdf", b"scan").await;
        let started = file.task_started_at.unwrap();
        assert_eq!(file.next_attempt_at, Some(started + 5_000));

        poll_due(&fixture.pool, fixture.fake.as_ref(), started + 5_000)
            .await
            .unwrap();
        assert_eq!(
            fixture.row(file.id).await.next_attempt_at,
            Some(started + 10_000)
        );
        // Not due in between.
        poll_due(&fixture.pool, fixture.fake.as_ref(), started + 9_000)
            .await
            .unwrap();
        assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 1);

        poll_due(&fixture.pool, fixture.fake.as_ref(), started + 70_000)
            .await
            .unwrap();
        assert_eq!(
            fixture.row(file.id).await.next_attempt_at,
            Some(started + 100_000)
        );
    }

    #[tokio::test]
    async fn an_unreachable_instance_stops_polling_and_leaves_the_rows() {
        for error in [
            InstanceError::Network("offline".into()),
            InstanceError::Server { status: 502 },
            InstanceError::RateLimited {
                retry_after_secs: Some(10),
            },
            InstanceError::Unauthorized {
                code: None,
                message: None,
            },
        ] {
            let fixture = Fixture::new(FakeInstance::ngx(10)).await;
            let (first, _) = fixture.upload("a.pdf", b"a").await;
            let (second, _) = fixture.upload("b.pdf", b"b").await;
            fixture
                .fake
                .fail_next(CallKind::UploadOutcome, error.clone());

            let polled = fixture.poll_after(FAST_POLL).await;

            assert_eq!(polled.interruption, Some(error));
            assert!(polled.outcomes.is_empty());
            assert_eq!(fixture.row(first.id).await, first);
            assert_eq!(fixture.row(second.id).await, second);
            assert_eq!(fixture.fake.call_count(CallKind::UploadOutcome), 1);
            // The next poll gets the outcome.
            assert_eq!(fixture.poll_after(FAST_POLL).await.outcomes.len(), 2);
        }
    }

    #[tokio::test]
    async fn another_error_asks_again_later() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let (file, _) = fixture.upload("a.pdf", b"a").await;
        fixture
            .fake
            .fail_next(CallKind::UploadOutcome, InstanceError::NotFound);

        let polled = fixture.poll_after(FAST_POLL).await;

        assert_eq!(polled, Polled::default());
        let row = fixture.row(file.id).await;
        assert_eq!(row.state, LocalFileState::Pending);
        assert!(row.next_attempt_at > file.next_attempt_at);
    }

    #[tokio::test]
    async fn a_file_changed_while_waiting_records_the_outcome_and_goes_back_into_the_queue() {
        let fixture = Fixture::new(FakeInstance::ngx(10)).await;
        let (file, hash) = fixture.upload("scan.pdf", b"first").await;
        // The file changes before the outcome arrives.
        let path = absolute_path(&fixture.folder_path(), "scan.pdf");
        fs::write(&path, b"second, longer").unwrap();
        let metadata = fs::metadata(&path).unwrap();
        local_files::upsert_discovered(
            &fixture.pool,
            fixture.folder_id,
            "scan.pdf",
            metadata.len() as i64,
            to_ms(metadata.modified().unwrap()),
        )
        .await
        .unwrap();
        // Still waiting, not in the queue.
        assert!(local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
            .await
            .unwrap()
            .is_empty());

        let polled = fixture.poll_after(FAST_POLL).await;

        let document = fixture.fake.documents()[0].id;
        assert_eq!(
            polled.outcomes,
            vec![Processed::Synchronized {
                document_id: Some(document)
            }]
        );
        let row = fixture.row(file.id).await;
        assert_eq!(
            row.state,
            LocalFileState::Pending,
            "the new content is still to upload"
        );
        assert_eq!(row.linked_document_id, Some(document));
        assert_eq!(
            row.last_uploaded_sha256.as_deref(),
            Some(hash.sha256.as_str())
        );
        assert_eq!(row.task_sha256, None);
        let due = local_files::list_due_pending(&fixture.pool, i64::MAX, 50)
            .await
            .unwrap();
        assert_eq!(due.len(), 1);
    }

    #[tokio::test]
    async fn polling_resumes_after_a_restart() {
        let data = tempfile::tempdir().unwrap();
        let db_path = data.path().join("sync.db");
        let fake = Arc::new(FakeInstance::ngx(9).with_pending_polls(1));
        let pool = crate::db::open_account(&db_path).await.unwrap();
        let fixture = Fixture::with(pool, tempfile::tempdir().unwrap(), fake.clone()).await;
        let (file, _) = fixture.upload("scan.pdf", b"scan").await;
        assert!(fixture.poll_after(FAST_POLL).await.outcomes.is_empty());
        fixture.pool.close().await;

        // The app starts again: the stored task is polled.
        let pool = crate::db::open_account(&db_path).await.unwrap();
        let polled = poll_due(&pool, fake.as_ref(), now_ms() + 3_600_000)
            .await
            .unwrap();

        assert_eq!(polled.outcomes.len(), 1);
        let row = local_files::get(&pool, file.id).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Synchronized);
        assert_eq!(fake.call_count(CallKind::Upload), 1);
        pool.close().await;
    }
}
