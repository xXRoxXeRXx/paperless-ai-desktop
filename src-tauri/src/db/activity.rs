//! The Activity log: the newest [`KEEP`] things the client did, newest first.

use super::now_ms;
use crate::failure::{FailureCode, FailureReason};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

/// How many entries are kept; older ones are deleted as new ones arrive.
pub const KEEP: i64 = 500;

/// What happened to a Local File.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "camelCase")]
#[sqlx(type_name = "TEXT", rename_all = "camelCase")]
pub enum ActivityKind {
    /// Uploaded as a new Document.
    Uploaded,
    /// The Instance already had the content.
    Duplicate,
    /// Uploaded as a Document Version of its Linked Document.
    VersionUploaded,
    /// A Failed Synchronization.
    Failed,
}

/// One entry of the Activity log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntry {
    pub id: i64,
    /// Unix milliseconds.
    pub occurred_at: i64,
    pub kind: ActivityKind,
    /// The Watched Folder's path at the time.
    pub folder_path: String,
    /// Path inside the Watched Folder, with `/`.
    pub relative_path: String,
    /// The Document on the Instance; `None` for failures (and an answer that named no Document).
    pub document_id: Option<i64>,
    /// The Duplicate Copy Paperless-ngx kept of a Duplicate.
    pub duplicate_copy_document_id: Option<i64>,
    /// Why it failed.
    pub reason: Option<FailureReason>,
}

/// An `activity` row as stored: the reason in a code and a text column.
#[derive(FromRow)]
struct ActivityRow {
    id: i64,
    occurred_at: i64,
    kind: ActivityKind,
    folder_path: String,
    relative_path: String,
    document_id: Option<i64>,
    duplicate_copy_document_id: Option<i64>,
    reason_code: Option<FailureCode>,
    reason: Option<String>,
}

impl From<ActivityRow> for ActivityEntry {
    fn from(row: ActivityRow) -> Self {
        ActivityEntry {
            id: row.id,
            occurred_at: row.occurred_at,
            kind: row.kind,
            folder_path: row.folder_path,
            relative_path: row.relative_path,
            document_id: row.document_id,
            duplicate_copy_document_id: row.duplicate_copy_document_id,
            reason: FailureReason::from_columns(row.reason_code, row.reason),
        }
    }
}

/// What to record; the time is taken when it is recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewActivity<'a> {
    pub kind: ActivityKind,
    pub folder_path: &'a str,
    pub relative_path: &'a str,
    pub document_id: Option<i64>,
    pub duplicate_copy_document_id: Option<i64>,
    pub reason: Option<&'a FailureReason>,
}

/// Records an entry and drops everything beyond the newest [`KEEP`].
pub async fn record(pool: &SqlitePool, entry: NewActivity<'_>) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO activity (occurred_at, kind, folder_path, relative_path, document_id, \
         duplicate_copy_document_id, reason_code, reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(now_ms())
    .bind(entry.kind)
    .bind(entry.folder_path)
    .bind(entry.relative_path)
    .bind(entry.document_id)
    .bind(entry.duplicate_copy_document_id)
    .bind(entry.reason.and_then(|reason| reason.code))
    .bind(entry.reason.and_then(|reason| reason.detail.as_deref()))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM activity WHERE id <= \
         (SELECT id FROM activity ORDER BY id DESC LIMIT 1 OFFSET ?)",
    )
    .bind(KEEP)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Every kept entry, newest first.
pub async fn list(pool: &SqlitePool) -> Result<Vec<ActivityEntry>, sqlx::Error> {
    let rows: Vec<ActivityRow> = sqlx::query_as(
        "SELECT id, occurred_at, kind, folder_path, relative_path, document_id, \
         duplicate_copy_document_id, reason_code, reason FROM activity ORDER BY id DESC LIMIT ?",
    )
    .bind(KEEP)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(ActivityEntry::from).collect())
}

/// Forgets every entry (e.g. when the Synchronization history is reset for another Account, whose
/// Instance does not know these Documents).
pub async fn clear<'e, E>(executor: E) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query("DELETE FROM activity")
        .execute(executor)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn uploaded(relative_path: &str, document_id: Option<i64>) -> NewActivity<'_> {
        NewActivity {
            kind: ActivityKind::Uploaded,
            folder_path: "/home/anna/Scans",
            relative_path,
            document_id,
            duplicate_copy_document_id: None,
            reason: None,
        }
    }

    #[tokio::test]
    async fn lists_newest_first_with_every_field() {
        let pool = test_pool().await;
        record(&pool, uploaded("a.pdf", Some(1))).await.unwrap();
        record(
            &pool,
            NewActivity {
                kind: ActivityKind::Failed,
                folder_path: "C:\\Scans",
                relative_path: "2026/b.pdf",
                document_id: None,
                duplicate_copy_document_id: Some(9),
                reason: Some(&FailureReason::instance("too large")),
            },
        )
        .await
        .unwrap();

        let entries = list(&pool).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, ActivityKind::Failed);
        assert_eq!(entries[0].folder_path, "C:\\Scans");
        assert_eq!(entries[0].relative_path, "2026/b.pdf");
        assert_eq!(
            entries[0].reason,
            Some(FailureReason::instance("too large"))
        );
        assert_eq!(entries[0].document_id, None);
        assert_eq!(entries[0].duplicate_copy_document_id, Some(9));
        assert_eq!(entries[1].relative_path, "a.pdf");
        assert_eq!(entries[1].document_id, Some(1));
        assert!(entries[1].occurred_at > 0);
        assert!(entries[0].occurred_at >= entries[1].occurred_at);
    }

    #[tokio::test]
    async fn keeps_only_the_newest_500() {
        let pool = test_pool().await;
        for n in 0..(KEEP + 25) {
            record(&pool, uploaded(&format!("{n}.pdf"), Some(n)))
                .await
                .unwrap();
        }
        let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM activity")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, KEEP);
        let entries = list(&pool).await.unwrap();
        assert_eq!(entries.len() as i64, KEEP);
        assert_eq!(entries[0].relative_path, format!("{}.pdf", KEEP + 24));
        assert_eq!(entries.last().unwrap().relative_path, "25.pdf");
    }

    #[tokio::test]
    async fn every_kind_round_trips() {
        let pool = test_pool().await;
        for kind in [
            ActivityKind::Uploaded,
            ActivityKind::Duplicate,
            ActivityKind::VersionUploaded,
            ActivityKind::Failed,
        ] {
            record(
                &pool,
                NewActivity {
                    kind,
                    ..uploaded("x.pdf", None)
                },
            )
            .await
            .unwrap();
        }
        let kinds: Vec<_> = list(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                ActivityKind::Failed,
                ActivityKind::VersionUploaded,
                ActivityKind::Duplicate,
                ActivityKind::Uploaded
            ]
        );
        assert_eq!(
            serde_json::to_string(&ActivityKind::VersionUploaded).unwrap(),
            "\"versionUploaded\""
        );
    }

    #[tokio::test]
    async fn clear_forgets_everything() {
        let pool = test_pool().await;
        record(&pool, uploaded("a.pdf", Some(1))).await.unwrap();
        clear(&pool).await.unwrap();
        assert!(list(&pool).await.unwrap().is_empty());
    }
}
