//! The user's settings for how the app looks and behaves: language, theme, accent and upload
//! parallelism. Each is one `settings` key of the app database; a missing or unreadable value gives
//! the default.

use crate::db::settings::{self, SettingsError};
use crate::sync::queue_runner::{
    upload_parallelism, validate_upload_parallelism, UPLOAD_PARALLELISM_SETTING,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sqlx::SqlitePool;

pub const LANGUAGE_SETTING: &str = "ui.language";
pub const THEME_SETTING: &str = "ui.theme";
pub const ACCENT_SETTING: &str = "ui.accent";
/// Start with the system (login item), on unless the user turned it off.
pub const START_WITH_SYSTEM_SETTING: &str = "app.start_with_system";
/// Check for updates at start and every 24 hours, on unless the user turned it off.
pub const CHECK_FOR_UPDATES_SETTING: &str = "app.check_for_updates";

/// UI language: the system's, or a fixed one. The names are stored and are those of the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    De,
    En,
    Es,
    Fr,
    It,
    Nl,
    Pl,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    Ja,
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
    /// Start hidden in the tray when the user signs in to the computer.
    pub start_with_system: bool,
    /// Check for updates at start and every 24 hours.
    pub check_for_updates: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            accent: Accent::default(),
            upload_parallelism: crate::sync::queue_runner::DEFAULT_UPLOAD_PARALLELISM as u8,
            start_with_system: true,
            check_for_updates: true,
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
        start_with_system: read_flag(pool, START_WITH_SYSTEM_SETTING).await,
        check_for_updates: read_flag(pool, CHECK_FOR_UPDATES_SETTING).await,
    }
}

/// Stores every preference. A parallelism outside 1..=8 is refused and nothing is stored.
pub async fn save(pool: &SqlitePool, preferences: &Preferences) -> Result<(), PreferencesError> {
    if validate_upload_parallelism(i64::from(preferences.upload_parallelism)).is_none() {
        return Err(PreferencesError::InvalidParallelism(
            preferences.upload_parallelism,
        ));
    }
    // All or nothing: a failed write leaves the previous preferences stored, as the window shows.
    let mut tx = pool.begin().await.map_err(SettingsError::from)?;
    settings::set(&mut *tx, LANGUAGE_SETTING, &preferences.language).await?;
    settings::set(&mut *tx, THEME_SETTING, &preferences.theme).await?;
    settings::set(&mut *tx, ACCENT_SETTING, &preferences.accent).await?;
    settings::set(
        &mut *tx,
        UPLOAD_PARALLELISM_SETTING,
        &i64::from(preferences.upload_parallelism),
    )
    .await?;
    settings::set(
        &mut *tx,
        START_WITH_SYSTEM_SETTING,
        &preferences.start_with_system,
    )
    .await?;
    settings::set(
        &mut *tx,
        CHECK_FOR_UPDATES_SETTING,
        &preferences.check_for_updates,
    )
    .await?;
    tx.commit().await.map_err(SettingsError::from)?;
    Ok(())
}

/// Stores only whether the app starts with the system, after it was changed outside the app.
pub async fn save_start_with_system(pool: &SqlitePool, enabled: bool) -> Result<(), SettingsError> {
    settings::set(pool, START_WITH_SYSTEM_SETTING, &enabled).await
}

/// A switch that is on unless stored as off.
async fn read_flag(pool: &SqlitePool, key: &str) -> bool {
    settings::get(pool, key)
        .await
        .ok()
        .flatten()
        .unwrap_or(true)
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
    use crate::db::test_app_pool;

    #[tokio::test]
    async fn defaults_when_nothing_is_stored() {
        let pool = test_app_pool().await;
        assert_eq!(
            load(&pool).await,
            Preferences {
                language: Language::System,
                theme: Theme::System,
                accent: Accent::Iris,
                upload_parallelism: 3,
                start_with_system: true,
                check_for_updates: true,
            }
        );
    }

    #[tokio::test]
    async fn round_trips_and_feeds_the_queue_runner() {
        let pool = test_app_pool().await;
        let chosen = Preferences {
            language: Language::De,
            theme: Theme::Dark,
            accent: Accent::Orange,
            upload_parallelism: 8,
            start_with_system: false,
            check_for_updates: false,
        };
        save(&pool, &chosen).await.unwrap();
        assert_eq!(load(&pool).await, chosen);
        assert_eq!(upload_parallelism(&pool).await, 8);
    }

    #[tokio::test]
    async fn stores_start_with_system_alone() {
        let pool = test_app_pool().await;
        save_start_with_system(&pool, false).await.unwrap();
        assert_eq!(
            load(&pool).await,
            Preferences {
                start_with_system: false,
                ..Preferences::default()
            }
        );
    }

    #[tokio::test]
    async fn stores_every_language_under_the_name_the_frontend_uses() {
        let pool = test_app_pool().await;
        for (language, name) in [
            (Language::System, "system"),
            (Language::De, "de"),
            (Language::En, "en"),
            (Language::Es, "es"),
            (Language::Fr, "fr"),
            (Language::It, "it"),
            (Language::Nl, "nl"),
            (Language::Pl, "pl"),
            (Language::PtBr, "pt-BR"),
            (Language::ZhHans, "zh-Hans"),
            (Language::Ja, "ja"),
        ] {
            let chosen = Preferences {
                language,
                ..Preferences::default()
            };
            save(&pool, &chosen).await.unwrap();
            let stored: Option<String> = settings::get(&pool, LANGUAGE_SETTING).await.unwrap();
            assert_eq!(stored.as_deref(), Some(name));
            assert_eq!(load(&pool).await.language, language);
        }
    }

    #[tokio::test]
    async fn a_failing_write_leaves_the_previous_preferences_stored() {
        let pool = test_app_pool().await;
        let previous = Preferences {
            language: Language::De,
            theme: Theme::Dark,
            accent: Accent::Orange,
            upload_parallelism: 2,
            start_with_system: true,
            check_for_updates: true,
        };
        save(&pool, &previous).await.unwrap();
        // The last of the six writes fails, after the first five went through.
        settings::fail_writes_to(&pool, CHECK_FOR_UPDATES_SETTING).await;

        let error = save(
            &pool,
            &Preferences {
                language: Language::En,
                theme: Theme::Light,
                accent: Accent::Iris,
                upload_parallelism: 8,
                start_with_system: false,
                check_for_updates: false,
            },
        )
        .await
        .unwrap_err();

        assert!(matches!(error, PreferencesError::Settings(_)), "{error:?}");
        assert_eq!(load(&pool).await, previous);
    }

    #[tokio::test]
    async fn refuses_parallelism_outside_1_to_8() {
        let pool = test_app_pool().await;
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
        let pool = test_app_pool().await;
        settings::set(&pool, THEME_SETTING, "purple").await.unwrap();
        settings::set(&pool, ACCENT_SETTING, &42).await.unwrap();
        settings::set(&pool, START_WITH_SYSTEM_SETTING, "yes")
            .await
            .unwrap();
        let loaded = load(&pool).await;
        assert!(loaded.start_with_system, "unreadable means on");
        assert!(loaded.check_for_updates);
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
                "uploadParallelism": 3,
                "startWithSystem": true,
                "checkForUpdates": true
            })
        );
    }
}
