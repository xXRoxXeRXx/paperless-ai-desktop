//! The `watched_folders` table: the Watched Folders the user configured.

use super::time::now_ms;
use crate::watched_folders::paths::FolderPath;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

/// Where a Watched Folder on a removable drive lives, independent of its current mount point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovableLocation {
    pub volume_id: String,
    pub relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFolder {
    pub id: i64,
    /// The absolute path where the folder was last seen.
    pub path: String,
    /// Set for a Watched Folder on a removable drive.
    pub removable: Option<RemovableLocation>,
    pub exclusion_patterns: Vec<String>,
    /// The name of the tag every new upload from the folder carries.
    pub tag: Option<String>,
    /// The last upload went without the tag, because the Instance refused it.
    pub tag_refused: bool,
    /// Unix milliseconds.
    pub added_at: i64,
}

impl WatchedFolder {
    /// [`Self::path`] parsed. Stored paths are written from a [`FolderPath`], so this is `None`
    /// only for a row edited by hand.
    pub fn folder_path(&self) -> Option<FolderPath> {
        let parsed = FolderPath::parse(&self.path);
        if parsed.is_none() {
            log::warn!(
                "Watched Folder {} has an unusable path '{}'",
                self.id,
                self.path
            );
        }
        parsed
    }
}

#[derive(FromRow)]
struct Row {
    id: i64,
    path: String,
    volume_id: Option<String>,
    relative_path: Option<String>,
    exclusion_patterns: String,
    tag: Option<String>,
    tag_refused: bool,
    added_at: i64,
}

impl From<Row> for WatchedFolder {
    fn from(row: Row) -> Self {
        let removable = match (row.volume_id, row.relative_path) {
            (Some(volume_id), Some(relative_path)) => Some(RemovableLocation {
                volume_id,
                relative_path,
            }),
            _ => None,
        };
        WatchedFolder {
            id: row.id,
            path: row.path,
            removable,
            // The column is only written by this module; an unreadable value means no patterns.
            exclusion_patterns: serde_json::from_str(&row.exclusion_patterns).unwrap_or_default(),
            tag: row.tag,
            tag_refused: row.tag_refused,
            added_at: row.added_at,
        }
    }
}

const COLUMNS: &str =
    "id, path, volume_id, relative_path, exclusion_patterns, tag, tag_refused, added_at";

/// [`add_folder_with_tag`] without a tag.
pub async fn add_folder(
    pool: &SqlitePool,
    path: &str,
    removable: Option<&RemovableLocation>,
) -> Result<i64, sqlx::Error> {
    add_folder_with_tag(pool, path, removable, None).await
}

/// Adds a Watched Folder and returns its id. Fails if the path is already watched.
pub async fn add_folder_with_tag(
    pool: &SqlitePool,
    path: &str,
    removable: Option<&RemovableLocation>,
    tag: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO watched_folders (path, volume_id, relative_path, tag, added_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(path)
    .bind(removable.map(|location| location.volume_id.as_str()))
    .bind(removable.map(|location| location.relative_path.as_str()))
    .bind(tag)
    .bind(now_ms())
    .execute(pool)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Adds copies of `folders` with their Exclusion Patterns and tags: all of them or none. They become Watched
/// Folders of their own. Returns their ids.
pub async fn add_copies(
    pool: &SqlitePool,
    folders: &[WatchedFolder],
) -> Result<Vec<i64>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let mut ids = Vec::with_capacity(folders.len());
    for folder in folders {
        let removable = folder.removable.as_ref();
        let result = sqlx::query(
            "INSERT INTO watched_folders (path, volume_id, relative_path, exclusion_patterns, tag, added_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&folder.path)
        .bind(removable.map(|location| location.volume_id.as_str()))
        .bind(removable.map(|location| location.relative_path.as_str()))
        .bind(patterns_json(&folder.exclusion_patterns))
        .bind(&folder.tag)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
        ids.push(result.last_insert_rowid());
    }
    tx.commit().await?;
    Ok(ids)
}

fn patterns_json(patterns: &[String]) -> String {
    serde_json::to_string(patterns).expect("a list of strings serializes")
}

/// All Watched Folders, oldest first.
pub async fn get_folders(pool: &SqlitePool) -> Result<Vec<WatchedFolder>, sqlx::Error> {
    let rows = sqlx::query_as::<_, Row>(&format!(
        "SELECT {COLUMNS} FROM watched_folders ORDER BY id"
    ))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get_folder(pool: &SqlitePool, id: i64) -> Result<Option<WatchedFolder>, sqlx::Error> {
    let row = sqlx::query_as::<_, Row>(&format!(
        "SELECT {COLUMNS} FROM watched_folders WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Into::into))
}

/// The removable Watched Folders on the volume `volume_id`.
pub async fn get_folders_on_volume(
    pool: &SqlitePool,
    volume_id: &str,
) -> Result<Vec<WatchedFolder>, sqlx::Error> {
    let rows = sqlx::query_as::<_, Row>(&format!(
        "SELECT {COLUMNS} FROM watched_folders WHERE volume_id = ? ORDER BY id"
    ))
    .bind(volume_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Replaces the Exclusion Patterns of a Watched Folder. Returns whether the folder exists.
pub async fn update_exclusion_patterns(
    pool: &SqlitePool,
    id: i64,
    patterns: &[String],
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE watched_folders SET exclusion_patterns = ? WHERE id = ?")
        .bind(patterns_json(patterns))
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Changes the tag of a Watched Folder; whether the Instance takes it is open again. Returns whether
/// the folder exists.
pub async fn update_tag(
    pool: &SqlitePool,
    id: i64,
    tag: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE watched_folders SET tag = ?, tag_refused = 0 WHERE id = ?")
        .bind(tag)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Records whether the Instance refused `tag` at an upload from the Watched Folder. Changes nothing
/// when the folder has another tag by now.
pub async fn record_tag_refused(
    pool: &SqlitePool,
    id: i64,
    tag: &str,
    refused: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE watched_folders SET tag_refused = ?1 WHERE id = ?2 AND tag = ?3 AND tag_refused <> ?1",
    )
    .bind(refused)
    .bind(id)
    .bind(tag)
    .execute(pool)
    .await?;
    Ok(())
}

/// Records the path where a removable Watched Folder is mounted now. Returns whether it exists.
pub async fn update_path(pool: &SqlitePool, id: i64, path: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE watched_folders SET path = ? WHERE id = ?")
        .bind(path)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Removes a Watched Folder and, by cascade, its `local_files` rows. Touches nothing on disk or on
/// the Instance. Returns whether it existed.
pub async fn remove_folder(pool: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM watched_folders WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn usb() -> RemovableLocation {
        RemovableLocation {
            volume_id: "VOL-1234".into(),
            relative_path: "Scans".into(),
        }
    }

    #[tokio::test]
    async fn add_and_get_a_folder() {
        let pool = test_pool().await;
        let id = add_folder(&pool, "C:/Scans", None).await.unwrap();

        let folder = get_folder(&pool, id).await.unwrap().unwrap();
        assert_eq!(folder.path, "C:/Scans");
        assert_eq!(folder.removable, None);
        assert!(folder.exclusion_patterns.is_empty());
        assert!(folder.added_at > 0);
        assert_eq!(get_folders(&pool).await.unwrap(), vec![folder]);
    }

    #[tokio::test]
    async fn the_same_path_cannot_be_added_twice() {
        let pool = test_pool().await;
        add_folder(&pool, "/home/me/Scans", None).await.unwrap();
        assert!(add_folder(&pool, "/home/me/Scans", None).await.is_err());
    }

    #[tokio::test]
    async fn removable_folders_keep_their_volume_and_move() {
        let pool = test_pool().await;
        let id = add_folder(&pool, "E:/Scans", Some(&usb())).await.unwrap();
        add_folder(&pool, "C:/Other", None).await.unwrap();

        let on_volume = get_folders_on_volume(&pool, "VOL-1234").await.unwrap();
        assert_eq!(on_volume.len(), 1);
        assert_eq!(on_volume[0].removable, Some(usb()));

        assert!(update_path(&pool, id, "F:/Scans").await.unwrap());
        assert_eq!(
            get_folder(&pool, id).await.unwrap().unwrap().path,
            "F:/Scans"
        );
    }

    #[tokio::test]
    async fn exclusion_patterns_round_trip() {
        let pool = test_pool().await;
        let id = add_folder(&pool, "/scans", None).await.unwrap();
        let patterns = vec!["**/tmp/**".to_owned(), "*.draft.pdf".to_owned()];

        assert!(update_exclusion_patterns(&pool, id, &patterns)
            .await
            .unwrap());
        assert_eq!(
            get_folder(&pool, id)
                .await
                .unwrap()
                .unwrap()
                .exclusion_patterns,
            patterns
        );
        assert!(!update_exclusion_patterns(&pool, 999, &patterns)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn a_refused_tag_is_remembered_until_it_changes() {
        let pool = test_pool().await;
        let id = add_folder_with_tag(&pool, "/scans", None, Some("Scan"))
            .await
            .unwrap();
        let refused = || async { get_folder(&pool, id).await.unwrap().unwrap().tag_refused };
        assert!(!refused().await);

        record_tag_refused(&pool, id, "Older tag", true)
            .await
            .unwrap();
        assert!(!refused().await);
        record_tag_refused(&pool, id, "Scan", true).await.unwrap();
        assert!(refused().await);
        record_tag_refused(&pool, id, "Scan", false).await.unwrap();
        assert!(!refused().await);

        record_tag_refused(&pool, id, "Scan", true).await.unwrap();
        assert!(update_tag(&pool, id, Some("Letter")).await.unwrap());
        assert!(!refused().await);
    }

    #[tokio::test]
    async fn remove_deletes_the_folder() {
        let pool = test_pool().await;
        let id = add_folder(&pool, "/scans", None).await.unwrap();
        assert!(remove_folder(&pool, id).await.unwrap());
        assert_eq!(get_folder(&pool, id).await.unwrap(), None);
        assert!(!remove_folder(&pool, id).await.unwrap());
    }
}
