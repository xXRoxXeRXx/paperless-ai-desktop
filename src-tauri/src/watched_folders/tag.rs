//! The tag of a Watched Folder: every Document uploaded from the folder gets it (#58).
//!
//! The app stores the name, not an id, so it is valid on every Instance. Changing it affects only
//! later uploads; Documents already on the Instance keep their tags.

use crate::db::folders;
use serde::Serialize;
use sqlx::SqlitePool;

/// The longest tag name Paperless-ngx stores, in characters.
pub const MAX_TAG_LENGTH: usize = 128;

/// Why a tag was refused. Serialized as `{kind, …}` for the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TagError {
    /// Paperless-AI separates the tags of an upload by commas.
    #[error("a tag cannot contain a comma")]
    TagHasComma,
    #[error("a tag can have at most {max} characters")]
    TagTooLong { max: usize },
    #[error("the watched folder does not exist")]
    FolderNotFound,
    #[error("database error: {message}")]
    Database { message: String },
}

impl From<sqlx::Error> for TagError {
    fn from(error: sqlx::Error) -> Self {
        TagError::Database {
            message: error.to_string(),
        }
    }
}

/// The tag as it is stored: trimmed, and `None` for an empty one.
pub fn normalize(tag: Option<&str>) -> Result<Option<String>, TagError> {
    let Some(tag) = tag.map(str::trim).filter(|tag| !tag.is_empty()) else {
        return Ok(None);
    };
    if tag.contains(',') {
        return Err(TagError::TagHasComma);
    }
    if tag.chars().count() > MAX_TAG_LENGTH {
        return Err(TagError::TagTooLong {
            max: MAX_TAG_LENGTH,
        });
    }
    Ok(Some(tag.to_owned()))
}

/// Changes or removes the tag of a Watched Folder and returns it as stored.
pub async fn set(
    pool: &SqlitePool,
    folder_id: i64,
    tag: Option<&str>,
) -> Result<Option<String>, TagError> {
    let tag = normalize(tag)?;
    if !folders::update_tag(pool, folder_id, tag.as_deref()).await? {
        return Err(TagError::FolderNotFound);
    }
    Ok(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[test]
    fn tags_are_trimmed_and_checked() {
        assert_eq!(normalize(None), Ok(None));
        assert_eq!(normalize(Some("  ")), Ok(None));
        assert_eq!(
            normalize(Some(" Paperless Desktop ")),
            Ok(Some("Paperless Desktop".into()))
        );
        assert_eq!(normalize(Some("a,b")), Err(TagError::TagHasComma));
        assert_eq!(
            normalize(Some(&"ä".repeat(MAX_TAG_LENGTH))),
            Ok(Some("ä".repeat(MAX_TAG_LENGTH)))
        );
        assert_eq!(
            normalize(Some(&"ä".repeat(MAX_TAG_LENGTH + 1))),
            Err(TagError::TagTooLong { max: 128 })
        );
    }

    #[test]
    fn errors_serialize_with_their_kind() {
        assert_eq!(
            serde_json::to_value(TagError::TagTooLong { max: 128 }).unwrap(),
            serde_json::json!({"kind": "tagTooLong", "max": 128})
        );
    }

    #[tokio::test]
    async fn a_tag_can_be_changed_and_removed() {
        let pool = test_pool().await;
        let id = folders::add_folder(&pool, "/scans", None).await.unwrap();
        let stored = || async { folders::get_folder(&pool, id).await.unwrap().unwrap().tag };
        assert_eq!(stored().await, None);

        assert_eq!(
            set(&pool, id, Some(" Invoice ")).await,
            Ok(Some("Invoice".into()))
        );
        assert_eq!(stored().await.as_deref(), Some("Invoice"));
        assert_eq!(
            set(&pool, id, Some("a,b")).await,
            Err(TagError::TagHasComma)
        );
        assert_eq!(stored().await.as_deref(), Some("Invoice"));
        assert_eq!(set(&pool, id, Some("")).await, Ok(None));
        assert_eq!(stored().await, None);
        assert_eq!(set(&pool, 99, None).await, Err(TagError::FolderNotFound));
    }
}
