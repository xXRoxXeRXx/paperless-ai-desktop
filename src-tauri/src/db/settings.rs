//! The `settings` key/value store, which the app database and each Account database have. Values are
//! stored as JSON, so any serde type fits.

use serde::{de::DeserializeOwned, Serialize};
use sqlx::SqlitePool;

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error("setting `{key}` holds a value of another type: {source}")]
    Decode {
        key: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("setting `{key}` cannot be stored: {source}")]
    Encode {
        key: String,
        #[source]
        source: serde_json::Error,
    },
}

/// The value stored under `key`, or `None` when it is not set.
pub async fn get<T: DeserializeOwned>(
    pool: &SqlitePool,
    key: &str,
) -> Result<Option<T>, SettingsError> {
    let raw = sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    raw.map(|raw| {
        serde_json::from_str(&raw).map_err(|source| SettingsError::Decode {
            key: key.to_owned(),
            source,
        })
    })
    .transpose()
}

/// Stores `value` under `key`, replacing any earlier value. Takes a pool or a transaction.
pub async fn set<'e, T: Serialize + ?Sized>(
    executor: impl sqlx::SqliteExecutor<'e>,
    key: &str,
    value: &T,
) -> Result<(), SettingsError> {
    let raw = serde_json::to_string(value).map_err(|source| SettingsError::Encode {
        key: key.to_owned(),
        source,
    })?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(raw)
    .execute(executor)
    .await?;
    Ok(())
}

/// Tests: every later write of `key` fails, as a full disk or a locked database would.
#[cfg(test)]
pub async fn fail_writes_to(pool: &SqlitePool, key: &str) {
    for (event, name) in [("INSERT", "insert"), ("UPDATE", "update")] {
        sqlx::query(&format!(
            "CREATE TRIGGER \"fail_{name}_{key}\" BEFORE {event} ON settings \
             WHEN NEW.key = '{key}' BEGIN SELECT RAISE(ABORT, 'write refused'); END"
        ))
        .execute(pool)
        .await
        .unwrap();
    }
}

/// Removes `key`. Returns whether it was set.
pub async fn delete(pool: &SqlitePool, key: &str) -> Result<bool, SettingsError> {
    let result = sqlx::query("DELETE FROM settings WHERE key = ?")
        .bind(key)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Appearance {
        theme: String,
        accent: Option<String>,
    }

    #[tokio::test]
    async fn get_returns_none_for_a_missing_key() {
        let pool = test_pool().await;
        assert_eq!(get::<String>(&pool, "missing").await.unwrap(), None);
    }

    #[tokio::test]
    async fn set_then_get_round_trips_typed_values() {
        let pool = test_pool().await;
        set(&pool, "parallelism", &3u8).await.unwrap();
        set(&pool, "autostart", &true).await.unwrap();
        set(&pool, "language", "de").await.unwrap();
        let appearance = Appearance {
            theme: "dark".into(),
            accent: None,
        };
        set(&pool, "appearance", &appearance).await.unwrap();

        assert_eq!(get::<u8>(&pool, "parallelism").await.unwrap(), Some(3));
        assert_eq!(get::<bool>(&pool, "autostart").await.unwrap(), Some(true));
        assert_eq!(
            get::<String>(&pool, "language").await.unwrap().as_deref(),
            Some("de")
        );
        assert_eq!(
            get::<Appearance>(&pool, "appearance").await.unwrap(),
            Some(appearance)
        );
    }

    #[tokio::test]
    async fn set_replaces_an_earlier_value() {
        let pool = test_pool().await;
        set(&pool, "parallelism", &3).await.unwrap();
        set(&pool, "parallelism", &5).await.unwrap();
        assert_eq!(get::<i64>(&pool, "parallelism").await.unwrap(), Some(5));
    }

    #[tokio::test]
    async fn delete_removes_the_value() {
        let pool = test_pool().await;
        set(&pool, "language", "en").await.unwrap();
        assert!(delete(&pool, "language").await.unwrap());
        assert_eq!(get::<String>(&pool, "language").await.unwrap(), None);
        assert!(!delete(&pool, "language").await.unwrap());
    }

    #[tokio::test]
    async fn get_reports_a_value_of_another_type() {
        let pool = test_pool().await;
        set(&pool, "parallelism", "three").await.unwrap();
        let error = get::<u8>(&pool, "parallelism").await.unwrap_err();
        assert!(matches!(error, SettingsError::Decode { ref key, .. } if key == "parallelism"));
    }
}
