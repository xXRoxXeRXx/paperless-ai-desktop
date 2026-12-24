//! The Problems view: Failed Synchronizations, retrying them, and finding the Local File on disk.

use crate::db::{folders, local_files};
use crate::failure::FailureReason;
use crate::hashing::absolute_path;
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::PathBuf;

/// One Failed Synchronization as the Problems view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedSynchronization {
    pub id: i64,
    /// `None` for a Sent File.
    pub watched_folder_id: Option<i64>,
    /// The Watched Folder's path, or the directory a Sent File was sent from.
    pub folder_path: String,
    /// Path inside the Watched Folder, with `/`.
    pub relative_path: String,
    /// The last path segment.
    pub file_name: String,
    /// Why it failed: the Instance's message or the client's code; `None` when none was stored.
    pub reason: Option<FailureReason>,
    /// When it failed, Unix milliseconds.
    pub failed_at: i64,
}

/// Every Failed Synchronization, most recent first.
pub async fn list(pool: &SqlitePool) -> Result<Vec<FailedSynchronization>, sqlx::Error> {
    let folders: std::collections::HashMap<i64, String> = folders::get_folders(pool)
        .await?
        .into_iter()
        .map(|folder| (folder.id, folder.path))
        .collect();
    Ok(local_files::list_failed(pool)
        .await?
        .into_iter()
        .filter_map(|row| {
            let folder_path = match row.watched_folder_id {
                Some(id) => folders.get(&id)?.clone(),
                None => row.sent_from.clone()?,
            };
            Some(FailedSynchronization {
                id: row.id,
                watched_folder_id: row.watched_folder_id,
                folder_path,
                file_name: row
                    .relative_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&row.relative_path)
                    .to_owned(),
                reason: row.failure(),
                relative_path: row.relative_path,
                failed_at: row.updated_at,
            })
        })
        .collect())
}

/// Puts the given Failed Synchronizations (all when `ids` is `None`) back in the queue: state
/// `pending`, due at once. Returns how many.
pub async fn retry(pool: &SqlitePool, ids: Option<&[i64]>) -> Result<u64, sqlx::Error> {
    local_files::retry_failed(pool, ids).await
}

/// Forgets the failed Sent File `id`: it leaves the Problems view and is not tried again. The file on
/// disk stays. Returns whether there was one.
pub async fn forget_sent(pool: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    local_files::forget_failed_sent(pool, id).await
}

/// What "Show in folder" opens for a Local File.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealTarget {
    /// The file exists: select it in its folder.
    File(PathBuf),
    /// The file is gone but its folder (or the Watched Folder) is there: open that folder.
    Folder(PathBuf),
}

/// Where the Local File with `id` is on disk; `None` when the row or every folder on the way is gone.
pub async fn reveal_target(
    pool: &SqlitePool,
    id: i64,
) -> Result<Option<RevealTarget>, sqlx::Error> {
    let Some(row) = local_files::get(pool, id).await? else {
        return Ok(None);
    };
    let folders = folders::get_folders(pool)
        .await?
        .into_iter()
        .filter_map(|folder| Some((folder.id, folder.folder_path()?)))
        .collect();
    let Some(folder_path) = row.root(&folders) else {
        return Ok(None);
    };
    let file = absolute_path(&folder_path, &row.relative_path);
    if file.is_file() {
        return Ok(Some(RevealTarget::File(file)));
    }
    let root = folder_path.to_path_buf();
    let existing_parent = file
        .ancestors()
        .skip(1)
        .take_while(|ancestor| ancestor.starts_with(&root))
        .find(|ancestor| ancestor.is_dir())
        .map(PathBuf::from);
    Ok(existing_parent.map(RevealTarget::Folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{local_files::LocalFileState, test_pool};

    async fn setup() -> (tempfile::TempDir, SqlitePool, i64) {
        let dir = tempfile::tempdir().unwrap();
        let pool = test_pool().await;
        let folder = folders::add_folder(&pool, &dir.path().display().to_string(), None)
            .await
            .unwrap();
        (dir, pool, folder)
    }

    async fn failed(pool: &SqlitePool, folder: i64, relative: &str, reason: &str) -> i64 {
        let id = local_files::upsert_discovered(pool, folder, relative, 1, 1)
            .await
            .unwrap()
            .id;
        local_files::mark_failed(pool, id, &FailureReason::instance(reason))
            .await
            .unwrap();
        id
    }

    #[tokio::test]
    async fn lists_failed_files_with_folder_name_reason_and_time() {
        let (dir, pool, folder) = setup().await;
        failed(&pool, folder, "2026/locked.docx", "Encrypted Office file").await;
        local_files::upsert_discovered(&pool, folder, "fine.pdf", 1, 1)
            .await
            .unwrap();

        let list = list(&pool).await.unwrap();

        assert_eq!(list.len(), 1);
        let item = &list[0];
        assert_eq!(item.folder_path, dir.path().display().to_string());
        assert_eq!(item.relative_path, "2026/locked.docx");
        assert_eq!(item.file_name, "locked.docx");
        assert_eq!(
            item.reason,
            Some(FailureReason::instance("Encrypted Office file"))
        );
        assert!(item.failed_at > 0);
        assert_eq!(
            serde_json::to_value(item).unwrap()["fileName"],
            "locked.docx"
        );
    }

    #[tokio::test]
    async fn retry_one_or_all_puts_them_back_in_the_queue() {
        let (_dir, pool, folder) = setup().await;
        let first = failed(&pool, folder, "a.pdf", "x").await;
        let second = failed(&pool, folder, "b.pdf", "y").await;
        let third = failed(&pool, folder, "c.pdf", "z").await;

        assert_eq!(retry(&pool, Some(&[first])).await.unwrap(), 1);
        let row = local_files::get(&pool, first).await.unwrap().unwrap();
        assert_eq!(row.state, LocalFileState::Pending);
        assert_eq!(row.next_attempt_at, None);
        assert_eq!(row.failure_reason, None);
        assert_eq!(list(&pool).await.unwrap().len(), 2);

        assert_eq!(retry(&pool, None).await.unwrap(), 2);
        for id in [second, third] {
            let row = local_files::get(&pool, id).await.unwrap().unwrap();
            assert_eq!(
                (row.state, row.next_attempt_at),
                (LocalFileState::Pending, None)
            );
        }
        assert!(list(&pool).await.unwrap().is_empty());
        let due = local_files::count_due_pending(&pool, crate::db::now_ms())
            .await
            .unwrap();
        assert_eq!(due, 3);
    }

    #[tokio::test]
    async fn reveal_selects_the_file_or_opens_the_nearest_folder() {
        let (dir, pool, folder) = setup().await;
        std::fs::create_dir_all(dir.path().join("2026/11")).unwrap();
        std::fs::write(dir.path().join("2026/11/scan.pdf"), b"x").unwrap();
        let present = failed(&pool, folder, "2026/11/scan.pdf", "r").await;
        let gone = failed(&pool, folder, "2026/12/gone.pdf", "r").await;

        assert_eq!(
            reveal_target(&pool, present).await.unwrap(),
            Some(RevealTarget::File(
                dir.path().join("2026").join("11").join("scan.pdf")
            ))
        );
        assert_eq!(
            reveal_target(&pool, gone).await.unwrap(),
            Some(RevealTarget::Folder(dir.path().join("2026")))
        );
        assert_eq!(reveal_target(&pool, 999).await.unwrap(), None);
    }

    #[tokio::test]
    async fn reveal_finds_nothing_when_the_watched_folder_is_gone() {
        let (dir, pool, folder) = setup().await;
        let id = failed(&pool, folder, "scan.pdf", "r").await;
        let path = dir.path().to_owned();
        drop(dir);
        assert!(!path.exists());
        assert_eq!(reveal_target(&pool, id).await.unwrap(), None);
    }
}
