//! The single-row `sync_state` table: pause flag and the remote checksum index cursor.

use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    /// The user paused Synchronization; it stays paused across restarts.
    pub paused: bool,
    /// The `modifiedFrom` value for the next incremental refresh of the remote checksum index;
    /// `None` until the first full run finished.
    pub remote_index_synced_at: Option<String>,
}

pub async fn get(pool: &SqlitePool) -> Result<SyncState, sqlx::Error> {
    sqlx::query_as::<_, SyncState>(
        "SELECT paused, remote_index_synced_at FROM sync_state WHERE id = 1",
    )
    .fetch_one(pool)
    .await
}

pub async fn set_paused(pool: &SqlitePool, paused: bool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sync_state SET paused = ? WHERE id = 1")
        .bind(paused)
        .execute(pool)
        .await?;
    Ok(())
}

/// Stores the cursor for the next index refresh; `None` forces a full run next time. Takes a pool
/// or a transaction.
pub async fn set_remote_index_synced_at<'e>(
    executor: impl sqlx::SqliteExecutor<'e>,
    synced_at: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sync_state SET remote_index_synced_at = ? WHERE id = 1")
        .bind(synced_at)
        .execute(executor)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn starts_running_without_an_index_cursor() {
        let pool = test_pool().await;
        assert_eq!(
            get(&pool).await.unwrap(),
            SyncState {
                paused: false,
                remote_index_synced_at: None
            }
        );
    }

    #[tokio::test]
    async fn pause_and_cursor_are_stored() {
        let pool = test_pool().await;
        set_paused(&pool, true).await.unwrap();
        set_remote_index_synced_at(&pool, Some("2026-12-03T10:00:00.000Z"))
            .await
            .unwrap();
        let state = get(&pool).await.unwrap();
        assert!(state.paused);
        assert_eq!(
            state.remote_index_synced_at.as_deref(),
            Some("2026-12-03T10:00:00.000Z")
        );

        set_paused(&pool, false).await.unwrap();
        set_remote_index_synced_at(&pool, None).await.unwrap();
        assert_eq!(
            get(&pool).await.unwrap(),
            SyncState {
                paused: false,
                remote_index_synced_at: None
            }
        );
    }
}
