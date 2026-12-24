//! The remote checksum index of a Built-in Archive Instance (ADR-0003, FR-20), and
//! [`PaperlessAiInstance`], the sync engine's view of such an Instance, whose checksum lookups the
//! index answers (ADR-0005).
//!
//! - It covers every Document the API Key can read, in every Library: `list_documents` is called
//!   without a Library filter.
//! - First run (no cursor stored): page `GET /api/documents` until `next_cursor` is `None`, upsert
//!   every row and drop the rows of Documents no longer seen.
//! - Later runs: only the Documents modified since the cursor (`modifiedFrom`), then
//!   `GET /api/documents/ids` to drop the rows of deleted Documents.
//! - Any other stored archive mode (or none yet) does nothing.
//!
//! The cursor is derived from the Instance's own `modified` values, never from the local clock.
//! A Document edited while a run is paging can be missed by that run; its new `modified` lies
//! after the run started, so the stored cursor reaches back by the run's duration plus a margin.

use crate::db::{remote_checksums, remote_checksums::RemoteChecksum, sync_state};
use crate::instance::{
    ArchiveMode, Capabilities, InstanceClient, InstanceError, PaperlessAiClient, UploadFile,
    UploadResult,
};
use crate::instance_settings;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

/// How often the index is refreshed while the app runs.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// Extra reach-back of the cursor beyond a run's duration (clock steps on the Instance, rounding).
const CURSOR_MARGIN: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    #[error("the Instance could not be asked: {0}")]
    Instance(#[from] InstanceError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

/// What a refresh did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// Not a Built-in Archive: nothing to index.
    Skipped,
    Refreshed {
        /// A full run (no cursor stored) rather than an incremental one.
        full: bool,
        /// Documents written to the index.
        upserted: usize,
        /// Rows removed because their Document is gone.
        deleted: u64,
    },
}

/// Brings the index up to date with the Instance. On an error the cursor stays, so the next run
/// repeats the work; rows already written stay too (they are correct, only possibly incomplete).
pub async fn refresh(
    pool: &SqlitePool,
    client: &dyn PaperlessAiClient,
) -> Result<RefreshOutcome, RefreshError> {
    if instance_settings::archive_mode(pool).await != Some(ArchiveMode::Builtin) {
        log::debug!("remote checksum index: not a Built-in Archive, nothing to refresh");
        return Ok(RefreshOutcome::Skipped);
    }
    let started = Instant::now();
    let cursor = sync_state::get(pool).await?.remote_index_synced_at;
    let full = cursor.is_none();

    let mut page_cursor: Option<String> = None;
    let mut seen_ids = HashSet::new();
    let mut latest: Option<String> = None;
    let mut upserted = 0;
    loop {
        let page = client
            .list_documents(page_cursor.as_deref(), cursor.as_deref())
            .await?;
        let entries: Vec<RemoteChecksum> = page
            .results
            .into_iter()
            .map(|row| RemoteChecksum {
                document_id: row.id,
                sha256: row.sha256,
                original_sha256: row.original_sha256,
                modified: row.modified,
            })
            .collect();
        for entry in &entries {
            seen_ids.insert(entry.document_id);
            latest = Some(later(latest, &entry.modified));
        }
        remote_checksums::upsert_many(pool, &entries).await?;
        upserted += entries.len();
        match page.next_cursor {
            Some(next) => page_cursor = Some(next),
            None => break,
        }
    }

    let existing: Vec<i64> = if full {
        seen_ids.into_iter().collect()
    } else {
        client.list_document_ids().await?
    };
    let deleted = remote_checksums::delete_not_in(pool, &existing).await?;

    if let Some(latest) = latest {
        let reach_back = started.elapsed() + CURSOR_MARGIN;
        let next = earlier_by(&latest, reach_back);
        let next = match cursor {
            Some(previous) => later(Some(previous), &next),
            None => next,
        };
        sync_state::set_remote_index_synced_at(pool, Some(&next)).await?;
    }
    log::info!(
        "remote checksum index refreshed ({}): {upserted} Documents written, {deleted} removed, {} ms",
        if full { "full" } else { "incremental" },
        started.elapsed().as_millis()
    );
    Ok(RefreshOutcome::Refreshed {
        full,
        upserted,
        deleted,
    })
}

/// The index as Tauri state: one refresh at a time, and the time of the last successful one.
#[derive(Debug, Clone, Default)]
pub struct RemoteIndex {
    last_refresh: Arc<Mutex<Option<Instant>>>,
}

impl RemoteIndex {
    /// Refreshes now (before a full scan). Waits for a refresh already running.
    pub async fn refresh(
        &self,
        pool: &SqlitePool,
        client: &dyn PaperlessAiClient,
    ) -> Result<RefreshOutcome, RefreshError> {
        let mut last = self.last_refresh.lock().await;
        let outcome = refresh(pool, client).await?;
        *last = Some(Instant::now());
        Ok(outcome)
    }

    /// Refreshes when the last successful refresh is at least `max_age` ago; `None` otherwise.
    pub async fn refresh_if_due(
        &self,
        pool: &SqlitePool,
        client: &dyn PaperlessAiClient,
        max_age: Duration,
    ) -> Result<Option<RefreshOutcome>, RefreshError> {
        let mut last = self.last_refresh.lock().await;
        if last.is_some_and(|at| at.elapsed() < max_age) {
            return Ok(None);
        }
        let outcome = refresh(pool, client).await?;
        *last = Some(Instant::now());
        Ok(Some(outcome))
    }

    /// Runs until its Account stops: checks every [`REFRESH_INTERVAL`] and refreshes the index when
    /// the last refresh (periodic or before a full scan) is that old. `client_for` answers the
    /// client of the Account, or `None` (signed out).
    pub async fn run_periodic<F, Fut>(self, pool: SqlitePool, client_for: F)
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Option<Arc<dyn PaperlessAiClient>>>,
    {
        self.run_every(REFRESH_INTERVAL, pool, client_for).await
    }

    async fn run_every<F, Fut>(self, interval: Duration, pool: SqlitePool, client_for: F)
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Option<Arc<dyn PaperlessAiClient>>>,
    {
        let mut ticks = tokio::time::interval(interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick fires at once; the start already refreshes before its full scan.
        ticks.tick().await;
        loop {
            ticks.tick().await;
            let Some(client) = client_for().await else {
                continue;
            };
            if let Err(error) = self.refresh_if_due(&pool, client.as_ref(), interval).await {
                log::warn!("cannot refresh the remote checksum index: {error}");
            }
        }
    }
}

/// The later of two `modified` values (by time when both parse, else by text).
fn later(current: Option<String>, candidate: &str) -> String {
    match current {
        None => candidate.to_owned(),
        Some(current) => {
            let newer = match (iso_to_ms(&current), iso_to_ms(candidate)) {
                (Some(a), Some(b)) => b > a,
                _ => candidate > current.as_str(),
            };
            if newer {
                candidate.to_owned()
            } else {
                current
            }
        }
    }
}

/// `modified` moved back by `by`, in the API's format. Unparsable values are kept as they are.
fn earlier_by(modified: &str, by: Duration) -> String {
    match iso_to_ms(modified) {
        Some(ms) => ms_to_iso(ms - i64::try_from(by.as_millis()).unwrap_or(i64::MAX / 2)),
        None => modified.to_owned(),
    }
}

/// Parses `YYYY-MM-DDTHH:MM:SS[.fff…]Z` (what `Date.toISOString()` writes) to Unix ms.
fn iso_to_ms(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date_parts = date.splitn(3, '-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    let (clock, fraction) = match time.split_once('.') {
        Some((clock, fraction)) => (clock, fraction),
        None => (time, ""),
    };
    let mut clock_parts = clock.splitn(3, ':');
    let hour: i64 = clock_parts.next()?.parse().ok()?;
    let minute: i64 = clock_parts.next()?.parse().ok()?;
    let second: i64 = clock_parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let millis: i64 = if fraction.is_empty() {
        0
    } else {
        if !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        format!("{fraction:0<3}")[..3].parse().ok()?
    };
    let days = days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

/// Unix ms to `YYYY-MM-DDTHH:MM:SS.fffZ`.
fn ms_to_iso(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let in_day = ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    )
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A Paperless-AI Instance with the Built-in Archive, as the sync engine sees it: uploads go to
/// its API with the Local File's SHA-256 as `Idempotency-Key`, and checksum lookups are answered
/// from the remote checksum index in the database, without a request. The Paperless-AI API has no
/// lookup by checksum; [`RemoteIndex`] keeps the index current.
pub struct PaperlessAiInstance {
    api: Arc<dyn PaperlessAiClient>,
    index: SqlitePool,
}

impl PaperlessAiInstance {
    pub fn new(api: Arc<dyn PaperlessAiClient>, index: SqlitePool) -> Self {
        PaperlessAiInstance { api, index }
    }
}

#[async_trait::async_trait]
impl InstanceClient for PaperlessAiInstance {
    fn capabilities(&self) -> Capabilities {
        Capabilities::BUILTIN_ARCHIVE
    }

    /// Asks only while the archive mode is not known yet; else it is read at each start.
    async fn refresh_capabilities(&self) -> Result<Capabilities, InstanceError> {
        if instance_settings::archive_mode_unknown(&self.index).await {
            instance_settings::try_refresh(&self.index, self.api.as_ref()).await?;
        }
        Ok(self.capabilities())
    }

    async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError> {
        self.api
            .upload_document(file.path, file.filename, file.sha256)
            .await
    }

    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.api
            .upload_document_version(document_id, path, filename, comment)
            .await
    }

    async fn find_document_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<i64>, InstanceError> {
        remote_checksums::find_document_by_sha256(&self.index, checksum)
            .await
            .map_err(|error| InstanceError::Other(format!("remote checksum index: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{settings, test_pool};
    use crate::instance::fake::{Call, CallKind, FakeInstance};
    use crate::instance::UploadStatus;

    async fn pool_in(mode: Option<ArchiveMode>) -> SqlitePool {
        let pool = test_pool().await;
        settings::set(&pool, instance_settings::ARCHIVE_MODE_SETTING, &mode)
            .await
            .unwrap();
        assert_eq!(instance_settings::archive_mode(&pool).await, mode);
        pool
    }

    async fn indexed_ids(pool: &SqlitePool) -> Vec<i64> {
        remote_checksums::document_ids(pool).await
    }

    fn sha(n: usize) -> String {
        format!("{n:064x}")
    }

    #[tokio::test]
    async fn three_thousand_documents_take_twelve_list_calls_and_deletions_disappear() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin();
        for n in 0..3000 {
            fake.add_document(&sha(n));
        }

        let outcome = refresh(&pool, &fake).await.unwrap();

        assert_eq!(
            outcome,
            RefreshOutcome::Refreshed {
                full: true,
                upserted: 3000,
                deleted: 0
            }
        );
        assert_eq!(fake.call_count(CallKind::ListDocuments), 12);
        assert_eq!(indexed_ids(&pool).await.len(), 3000);
        let first = fake.documents()[0].id;
        assert_eq!(
            remote_checksums::find_document_by_sha256(&pool, &sha(0))
                .await
                .unwrap(),
            Some(first)
        );

        assert!(fake.delete_document(first));
        let outcome = refresh(&pool, &fake).await.unwrap();

        assert!(matches!(
            outcome,
            RefreshOutcome::Refreshed {
                full: false,
                deleted: 1,
                ..
            }
        ));
        assert_eq!(fake.call_count(CallKind::ListDocumentIds), 1);
        assert_eq!(indexed_ids(&pool).await.len(), 2999);
        assert_eq!(
            remote_checksums::find_document_by_sha256(&pool, &sha(0))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn later_runs_ask_only_for_documents_modified_since_the_cursor() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin().with_page_size(10);
        for n in 0..500 {
            fake.add_document(&sha(n));
        }
        refresh(&pool, &fake).await.unwrap();
        let cursor = sync_state::get(&pool)
            .await
            .unwrap()
            .remote_index_synced_at
            .expect("a cursor after the first run");
        let added = fake.add_document("new-content");

        let outcome = refresh(&pool, &fake).await.unwrap();

        let incremental: Vec<Option<String>> = fake
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                crate::instance::fake::Call::ListDocuments { modified_from, .. } => {
                    Some(modified_from)
                }
                _ => None,
            })
            .skip(50)
            .collect();
        assert!(!incremental.is_empty());
        assert!(incremental
            .iter()
            .all(|from| from.as_deref() == Some(&cursor)));
        // Only the recent Documents (within the reach-back), not all 500 again.
        let RefreshOutcome::Refreshed { full, upserted, .. } = outcome else {
            panic!("refreshed")
        };
        assert!(!full);
        assert!(upserted < 100, "{upserted} Documents fetched again");
        assert_eq!(
            remote_checksums::find_document_by_sha256(&pool, "new-content")
                .await
                .unwrap(),
            Some(added)
        );
    }

    #[tokio::test]
    async fn a_new_document_version_updates_the_checksum() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin();
        let id = fake.add_document(&sha(1));
        refresh(&pool, &fake).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"second version").unwrap();
        fake.upload_version(id, &file, "scan.pdf", "")
            .await
            .unwrap();
        let new_sha = fake.document(id).unwrap().sha256.unwrap();

        refresh(&pool, &fake).await.unwrap();

        assert_eq!(
            remote_checksums::find_document_by_sha256(&pool, &new_sha)
                .await
                .unwrap(),
            Some(id)
        );
    }

    #[tokio::test]
    async fn only_the_built_in_archive_is_indexed() {
        for mode in [Some(ArchiveMode::Paperless), None] {
            let pool = pool_in(mode).await;
            let fake = FakeInstance::builtin();
            fake.add_document(&sha(1));

            assert_eq!(
                refresh(&pool, &fake).await.unwrap(),
                RefreshOutcome::Skipped
            );
            assert!(fake.calls().is_empty(), "{:?}", fake.calls());
            assert!(indexed_ids(&pool).await.is_empty());
        }
    }

    #[tokio::test]
    async fn an_interrupted_first_run_keeps_no_cursor_and_runs_fully_again() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin().with_page_size(2);
        for n in 0..5 {
            fake.add_document(&sha(n));
        }
        // The first page succeeds, the second fails.
        let failing = FailSecondPage {
            inner: &fake,
            calls: std::sync::atomic::AtomicUsize::new(0),
        };

        assert!(refresh(&pool, &failing).await.is_err());
        assert_eq!(indexed_ids(&pool).await.len(), 2);
        assert_eq!(
            sync_state::get(&pool).await.unwrap().remote_index_synced_at,
            None
        );

        let outcome = refresh(&pool, &fake).await.unwrap();
        assert!(matches!(
            outcome,
            RefreshOutcome::Refreshed { full: true, .. }
        ));
        assert_eq!(indexed_ids(&pool).await.len(), 5);
    }

    #[tokio::test]
    async fn a_full_run_drops_rows_of_documents_no_longer_listed() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin();
        remote_checksums::upsert_many(
            &pool,
            &[RemoteChecksum {
                document_id: 999,
                sha256: Some("stale".into()),
                original_sha256: None,
                modified: "2025-01-01T00:00:00.000Z".into(),
            }],
        )
        .await
        .unwrap();
        let id = fake.add_document(&sha(1));

        let outcome = refresh(&pool, &fake).await.unwrap();

        assert!(matches!(
            outcome,
            RefreshOutcome::Refreshed {
                full: true,
                deleted: 1,
                ..
            }
        ));
        assert_eq!(indexed_ids(&pool).await, vec![id]);
    }

    #[tokio::test]
    async fn an_empty_archive_stores_no_cursor() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin();
        refresh(&pool, &fake).await.unwrap();
        assert_eq!(
            sync_state::get(&pool).await.unwrap().remote_index_synced_at,
            None
        );
        assert_eq!(fake.call_count(CallKind::ListDocuments), 1);
    }

    #[test]
    fn the_cursor_reaches_back_by_the_run_duration_and_margin() {
        assert_eq!(
            earlier_by("2026-01-01T00:01:00.000Z", Duration::from_secs(90)),
            "2025-12-31T23:59:30.000Z"
        );
        assert_eq!(
            earlier_by("2026-03-01T12:00:00Z", Duration::from_millis(1)),
            "2026-03-01T11:59:59.999Z"
        );
        assert_eq!(
            earlier_by("not a date", Duration::from_secs(1)),
            "not a date"
        );
    }

    #[test]
    fn iso_round_trip_and_ordering() {
        for text in [
            "1970-01-01T00:00:00.000Z",
            "2024-02-29T23:59:59.999Z",
            "2026-12-04T10:15:30.123Z",
        ] {
            assert_eq!(ms_to_iso(iso_to_ms(text).unwrap()), text);
        }
        assert_eq!(iso_to_ms("1970-01-01T00:00:01.5Z"), Some(1500));
        assert_eq!(iso_to_ms("2026-13-01T00:00:00Z"), None);
        assert_eq!(
            later(
                Some("2026-01-01T00:00:09.000Z".into()),
                "2026-01-01T00:00:10.000Z"
            ),
            "2026-01-01T00:00:10.000Z"
        );
        assert_eq!(
            later(
                Some("2026-01-01T00:00:10.000Z".into()),
                "2026-01-01T00:00:09.000Z"
            ),
            "2026-01-01T00:00:10.000Z"
        );
    }

    const TICK: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn refresh_if_due_waits_until_the_last_refresh_is_old_enough() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = FakeInstance::builtin();
        fake.add_document(&sha(1));
        let index = RemoteIndex::default();

        index.refresh(&pool, &fake).await.unwrap();
        assert_eq!(
            index
                .refresh_if_due(&pool, &fake, REFRESH_INTERVAL)
                .await
                .unwrap(),
            None
        );
        assert_eq!(fake.call_count(CallKind::ListDocuments), 1);
        tokio::time::sleep(TICK).await;
        assert!(index
            .refresh_if_due(&pool, &fake, TICK)
            .await
            .unwrap()
            .is_some());
        assert_eq!(fake.call_count(CallKind::ListDocuments), 2);
    }

    #[tokio::test]
    async fn the_periodic_runner_refreshes_each_interval_while_signed_in() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = Arc::new(FakeInstance::builtin());
        fake.add_document(&sha(1));
        let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let index = RemoteIndex::default();
        let runner = {
            let fake = fake.clone();
            let signed_in = signed_in.clone();
            tokio::spawn(index.clone().run_every(TICK, pool.clone(), move || {
                let fake = fake.clone();
                let signed_in = signed_in.load(std::sync::atomic::Ordering::SeqCst);
                async move { signed_in.then_some(fake as Arc<dyn PaperlessAiClient>) }
            }))
        };

        // Nothing at start (the start refreshes before its full scan).
        tokio::time::sleep(TICK / 2).await;
        assert_eq!(fake.call_count(CallKind::ListDocuments), 0);
        tokio::time::sleep(TICK * 5).await;
        let while_signed_in = fake.call_count(CallKind::ListDocuments);
        assert!((3..=6).contains(&while_signed_in), "{while_signed_in}");

        signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
        tokio::time::sleep(TICK).await;
        let after_sign_out = fake.call_count(CallKind::ListDocuments);
        tokio::time::sleep(TICK * 3).await;
        assert_eq!(fake.call_count(CallKind::ListDocuments), after_sign_out);
        runner.abort();
    }

    #[tokio::test]
    async fn a_refresh_before_a_full_scan_postpones_the_periodic_one() {
        let pool = pool_in(Some(ArchiveMode::Builtin)).await;
        let fake = Arc::new(FakeInstance::builtin());
        fake.add_document(&sha(1));
        let index = RemoteIndex::default();
        let interval = TICK * 3;
        let runner = {
            let fake = fake.clone();
            tokio::spawn(index.clone().run_every(interval, pool.clone(), move || {
                let fake = fake.clone();
                async move { Some(fake as Arc<dyn PaperlessAiClient>) }
            }))
        };

        // Shortly before the first tick, a full scan refreshes the index.
        tokio::time::sleep(interval - TICK).await;
        index.refresh(&pool, fake.as_ref()).await.unwrap();
        assert_eq!(fake.call_count(CallKind::ListDocuments), 1);
        // The tick finds the index fresh and leaves it.
        tokio::time::sleep(TICK * 2).await;
        assert_eq!(fake.call_count(CallKind::ListDocuments), 1);
        runner.abort();
    }

    #[tokio::test]
    async fn paperless_ai_instance_looks_up_checksums_in_the_index_without_a_request() {
        let pool = test_pool().await;
        remote_checksums::upsert_many(
            &pool,
            &[RemoteChecksum {
                document_id: 12,
                sha256: Some("current".into()),
                original_sha256: Some("first".into()),
                modified: "2026-01-01T00:00:00Z".into(),
            }],
        )
        .await
        .unwrap();
        let fake = Arc::new(FakeInstance::builtin());
        let instance = PaperlessAiInstance::new(fake.clone(), pool);

        assert_eq!(
            instance.find_document_by_checksum("first").await,
            Ok(Some(12))
        );
        assert_eq!(
            instance.find_document_by_checksum("current").await,
            Ok(Some(12))
        );
        assert_eq!(instance.find_document_by_checksum("other").await, Ok(None));
        assert_eq!(instance.capabilities(), Capabilities::BUILTIN_ARCHIVE);
        assert!(instance.upload_tasks().is_none());
        assert!(fake.calls().is_empty());
    }

    #[tokio::test]
    async fn paperless_ai_instance_sends_the_sha256_as_idempotency_key() {
        let fake = Arc::new(FakeInstance::builtin());
        let instance = PaperlessAiInstance::new(fake.clone(), test_pool().await);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        std::fs::write(&path, b"%PDF scan").unwrap();
        let file = UploadFile {
            path: &path,
            filename: "scan.pdf",
            sha256: "sha-of-scan",
        };

        let first = instance.upload(&file).await.unwrap();
        assert_eq!(first.status, UploadStatus::Stored);
        assert_eq!(instance.upload(&file).await.unwrap(), first);
        assert_eq!(fake.idempotent_replays(), 1);
        assert_eq!(
            fake.calls()[0],
            Call::Upload {
                filename: "scan.pdf".into(),
                idempotency_key: "sha-of-scan".into(),
            }
        );
    }

    /// Passes calls through to the fake, except that the second `list_documents` call fails.
    struct FailSecondPage<'a> {
        inner: &'a FakeInstance,
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl PaperlessAiClient for FailSecondPage<'_> {
        async fn get_session(&self) -> Result<crate::instance::SessionInfo, InstanceError> {
            self.inner.get_session().await
        }
        async fn sign_in(
            &self,
            username: &str,
            password: &str,
            device_name: &str,
            code: Option<&str>,
        ) -> Result<crate::instance::SignInResult, InstanceError> {
            self.inner
                .sign_in(username, password, device_name, code)
                .await
        }
        async fn sign_in_ticket(
            &self,
            ticket: &str,
            code: &str,
            device_name: &str,
        ) -> Result<crate::instance::SignInResult, InstanceError> {
            self.inner.sign_in_ticket(ticket, code, device_name).await
        }
        async fn sign_out(&self) -> Result<(), InstanceError> {
            self.inner.sign_out().await
        }
        async fn upload_document(
            &self,
            path: &Path,
            filename: &str,
            idempotency_key: &str,
        ) -> Result<UploadResult, InstanceError> {
            self.inner
                .upload_document(path, filename, idempotency_key)
                .await
        }
        async fn upload_document_version(
            &self,
            document_id: i64,
            path: &Path,
            filename: &str,
            comment: &str,
        ) -> Result<UploadResult, InstanceError> {
            self.inner
                .upload_document_version(document_id, path, filename, comment)
                .await
        }
        async fn list_documents(
            &self,
            cursor: Option<&str>,
            modified_from: Option<&str>,
        ) -> Result<crate::instance::DocumentPage, InstanceError> {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                return Err(InstanceError::Network("connection reset".into()));
            }
            self.inner.list_documents(cursor, modified_from).await
        }
        async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError> {
            self.inner.list_document_ids().await
        }
    }
}
