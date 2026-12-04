//! The user's settings for how the app looks and behaves: language, theme, accent and upload
//! parallelism. Each is one `app_settings` key; a missing or unreadable value gives the default.

use crate::db::settings::{self, SettingsError};
use crate::sync::queue_runner::{
    upload_parallelism, validate_upload_parallelism, UPLOAD_PARALLELISM_SETTING,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sqlx::SqlitePool;

pub const LANGUAGE_SETTING: &str = "ui.language";
pub const THEME_SETTING: &str = "ui.theme";
pub const ACCENT_SETTING: &str = "ui.accent";

/// UI language: the system's, or a fixed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    De,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The accent colours of the Paperless-AI web UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Accent {
    #[default]
    Iris,
    Blue,
    Green,
    Orange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub language: Language,
    pub theme: Theme,
    pub accent: Accent,
    /// Uploads at the same time, 1 to 8.
    pub upload_parallelism: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            accent: Accent::default(),
            upload_parallelism: crate::sync::queue_runner::DEFAULT_UPLOAD_PARALLELISM as u8,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PreferencesError {
    #[error("upload parallelism must be between 1 and 8, not {0}")]
    InvalidParallelism(u8),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// The stored preferences; defaults for anything missing or unreadable.
pub async fn load(pool: &SqlitePool) -> Preferences {
    Preferences {
        language: read(pool, LANGUAGE_SETTING).await,
        theme: read(pool, THEME_SETTING).await,
        accent: read(pool, ACCENT_SETTING).await,
        upload_parallelism: upload_parallelism(pool).await as u8,
    }
}

/// Stores every preference. A parallelism outside 1..=8 is refused and nothing is stored.
pub async fn save(pool: &SqlitePool, preferences: &Preferences) -> Result<(), PreferencesError> {
    if validate_upload_parallelism(i64::from(preferences.upload_parallelism)).is_none() {
        return Err(PreferencesError::InvalidParallelism(
            preferences.upload_parallelism,
        ));
    }
    settings::set(pool, LANGUAGE_SETTING, &preferences.language).await?;
    settings::set(pool, THEME_SETTING, &preferences.theme).await?;
    settings::set(pool, ACCENT_SETTING, &preferences.accent).await?;
    settings::set(
        pool,
        UPLOAD_PARALLELISM_SETTING,
        &i64::from(preferences.upload_parallelism),
    )
    .await?;
    Ok(())
}

async fn read<T: DeserializeOwned + Default>(pool: &SqlitePool, key: &str) -> T {
    settings::get(pool, key)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn defaults_when_nothing_is_stored() {
        let pool = test_pool().await;
        assert_eq!(
            load(&pool).await,
            Preferences {
                language: Language::System,
                theme: Theme::System,
                accent: Accent::Iris,
                upload_parallelism: 3,
            }
        );
    }

    #[tokio::test]
    async fn round_trips_and_feeds_the_queue_runner() {
        let pool = test_pool().await;
        let chosen = Preferences {
            language: Language::De,
            theme: Theme::Dark,
            accent: Accent::Orange,
            upload_parallelism: 8,
        };
        save(&pool, &chosen).await.unwrap();
        assert_eq!(load(&pool).await, chosen);
        assert_eq!(upload_parallelism(&pool).await, 8);
    }

    #[tokio::test]
    async fn refuses_parallelism_outside_1_to_8() {
        let pool = test_pool().await;
        for value in [0, 9] {
            let error = save(
                &pool,
                &Preferences {
                    upload_parallelism: value,
                    theme: Theme::Dark,
                    ..Preferences::default()
                },
            )
            .await
            .unwrap_err();
            assert!(matches!(error, PreferencesError::InvalidParallelism(v) if v == value));
        }
        // Nothing was stored.
        assert_eq!(load(&pool).await, Preferences::default());
    }

    #[tokio::test]
    async fn unreadable_values_fall_back_to_the_default() {
        let pool = test_pool().await;
        settings::set(&pool, THEME_SETTING, "purple").await.unwrap();
        settings::set(&pool, ACCENT_SETTING, &42).await.unwrap();
        let loaded = load(&pool).await;
        assert_eq!(loaded.theme, Theme::System);
        assert_eq!(loaded.accent, Accent::Iris);
    }

    #[test]
    fn serializes_for_the_frontend() {
        let json = serde_json::to_value(Preferences::default()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "language": "system",
                "theme": "system",
                "accent": "iris",
                "uploadParallelism": 3
            })
        );
    }
}
