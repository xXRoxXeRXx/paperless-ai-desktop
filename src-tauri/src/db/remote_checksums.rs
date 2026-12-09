//! The `remote_checksums` table: the remote checksum index of a Built-in Archive Instance.
//!
//! It holds the checksums of every Document the API Key can read, so a Local File the Instance
//! already holds is recognised as a Duplicate without uploading it (ADR-0003).

use sqlx::SqlitePool;

/// The checksums of one Document on the Instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteChecksum {
    pub document_id: i64,
    /// SHA-256 of the Document's current file.
    pub sha256: Option<String>,
    /// SHA-256 of the file as it was first uploaded.
    pub original_sha256: Option<String>,
    /// The Document's `modified` value as the API returns it.
    pub modified: String,
}

/// Inserts or replaces the given Documents' checksums in one transaction.
pub async fn upsert_many(pool: &SqlitePool, entries: &[RemoteChecksum]) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    for entry in entries {
        sqlx::query(
            "INSERT INTO remote_checksums (document_id, sha256, original_sha256, modified) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT (document_id) DO UPDATE SET \
                 sha256 = excluded.sha256, \
                 original_sha256 = excluded.original_sha256, \
                 modified = excluded.modified",
        )
        .bind(entry.document_id)
        .bind(entry.sha256.as_deref())
        .bind(entry.original_sha256.as_deref())
        .bind(&entry.modified)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Deletes every row whose Document id is not in `ids` (the Documents that still exist on the
/// Instance). Returns how many rows were deleted.
pub async fn delete_not_in(pool: &SqlitePool, ids: &[i64]) -> Result<u64, sqlx::Error> {
    // One JSON parameter instead of one bind per id: an Instance can hold more Documents than
    // SQLite allows bound parameters.
    let json = serde_json::to_string(ids).expect("a list of integers serializes");
    let result = sqlx::query(
        "DELETE FROM remote_checksums \
         WHERE document_id NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(json)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// The id of a Document whose `sha256` or `original_sha256` equals `sha256`; the lowest id when
/// several match.
pub async fn find_document_by_sha256(
    pool: &SqlitePool,
    sha256: &str,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT MIN(document_id) FROM ( \
             SELECT document_id FROM remote_checksums WHERE sha256 = ?1 \
             UNION ALL \
             SELECT document_id FROM remote_checksums WHERE original_sha256 = ?1 \
         )",
    )
    .bind(sha256)
    .fetch_one(pool)
    .await
}

/// Empties the index, e.g. after a change of Account or Instance. Takes a pool or a transaction.
pub async fn clear<'e>(executor: impl sqlx::SqliteExecutor<'e>) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM remote_checksums")
        .execute(executor)
        .await?;
    Ok(())
}

/// Tests: the Document ids in the index, ascending.
#[cfg(test)]
pub async fn document_ids(pool: &SqlitePool) -> Vec<i64> {
    sqlx::query_scalar("SELECT document_id FROM remote_checksums ORDER BY document_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn entry(id: i64, sha256: Option<&str>, original: Option<&str>) -> RemoteChecksum {
        RemoteChecksum {
            document_id: id,
            sha256: sha256.map(str::to_owned),
            original_sha256: original.map(str::to_owned),
            modified: "2026-12-01T10:00:00Z".to_owned(),
        }
    }

    async fn all(pool: &SqlitePool) -> Vec<RemoteChecksum> {
        sqlx::query_as::<_, (i64, Option<String>, Option<String>, String)>(
            "SELECT document_id, sha256, original_sha256, modified FROM remote_checksums \
             ORDER BY document_id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .map(
            |(document_id, sha256, original_sha256, modified)| RemoteChecksum {
                document_id,
                sha256,
                original_sha256,
                modified,
            },
        )
        .collect()
    }

    #[tokio::test]
    async fn upsert_inserts_and_replaces() {
        let pool = test_pool().await;
        upsert_many(
            &pool,
            &[entry(1, Some("a"), Some("a")), entry(2, None, None)],
        )
        .await
        .unwrap();

        let mut changed = entry(1, Some("b"), Some("a"));
        changed.modified = "2026-12-02T08:00:00Z".to_owned();
        upsert_many(&pool, &[changed.clone(), entry(3, Some("c"), None)])
            .await
            .unwrap();

        assert_eq!(
            all(&pool).await,
            vec![changed, entry(2, None, None), entry(3, Some("c"), None)]
        );
    }

    #[tokio::test]
    async fn upsert_of_nothing_is_a_no_op() {
        let pool = test_pool().await;
        upsert_many(&pool, &[]).await.unwrap();
        assert!(all(&pool).await.is_empty());
    }

    #[tokio::test]
    async fn delete_not_in_keeps_only_the_given_ids() {
        let pool = test_pool().await;
        let entries: Vec<_> = (1..=5).map(|id| entry(id, None, None)).collect();
        upsert_many(&pool, &entries).await.unwrap();

        assert_eq!(delete_not_in(&pool, &[2, 4, 99]).await.unwrap(), 3);
        let ids: Vec<i64> = all(&pool).await.iter().map(|e| e.document_id).collect();
        assert_eq!(ids, vec![2, 4]);

        assert_eq!(delete_not_in(&pool, &[]).await.unwrap(), 2);
        assert!(all(&pool).await.is_empty());
    }

    #[tokio::test]
    async fn delete_not_in_handles_more_ids_than_sqlite_parameters() {
        let pool = test_pool().await;
        upsert_many(&pool, &[entry(7, None, None), entry(50_000, None, None)])
            .await
            .unwrap();
        let ids: Vec<i64> = (1..=40_000).collect();

        assert_eq!(delete_not_in(&pool, &ids).await.unwrap(), 1);
        let left: Vec<i64> = all(&pool).await.iter().map(|e| e.document_id).collect();
        assert_eq!(left, vec![7]);
    }

    #[tokio::test]
    async fn finds_a_document_by_either_checksum() {
        let pool = test_pool().await;
        upsert_many(
            &pool,
            &[
                entry(10, Some("current"), Some("first-upload")),
                entry(20, None, None),
            ],
        )
        .await
        .unwrap();

        assert_eq!(
            find_document_by_sha256(&pool, "current").await.unwrap(),
            Some(10)
        );
        assert_eq!(
            find_document_by_sha256(&pool, "first-upload")
                .await
                .unwrap(),
            Some(10)
        );
        assert_eq!(
            find_document_by_sha256(&pool, "unknown").await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn lookup_prefers_the_lowest_id_when_several_match() {
        let pool = test_pool().await;
        upsert_many(
            &pool,
            &[entry(30, Some("x"), None), entry(12, None, Some("x"))],
        )
        .await
        .unwrap();
        assert_eq!(find_document_by_sha256(&pool, "x").await.unwrap(), Some(12));
    }

    #[tokio::test]
    async fn clear_empties_the_index() {
        let pool = test_pool().await;
        upsert_many(&pool, &[entry(1, Some("a"), None)])
            .await
            .unwrap();
        clear(&pool).await.unwrap();
        assert!(all(&pool).await.is_empty());
        assert_eq!(find_document_by_sha256(&pool, "a").await.unwrap(), None);
    }

    #[tokio::test]
    async fn lookups_use_the_checksum_indexes() {
        let pool = test_pool().await;
        for column in ["sha256", "original_sha256"] {
            let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(&format!(
                "EXPLAIN QUERY PLAN SELECT document_id FROM remote_checksums WHERE {column} = 'x'"
            ))
            .fetch_all(&pool)
            .await
            .unwrap();
            let detail = plan.iter().map(|row| row.3.as_str()).collect::<String>();
            assert!(
                detail.contains(&format!("idx_remote_checksums_{column}")),
                "{column}: {detail}"
            );
        }
    }
}
