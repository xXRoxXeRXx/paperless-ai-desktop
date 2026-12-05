//! The user's settings for how the app looks and behaves: language, theme, start with the system
//! and update checks. Each is one `app_settings` key; a missing or unreadable value gives the
//! default.

use crate::db::settings::{self, SettingsError};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sqlx::SqlitePool;

pub const LANGUAGE_SETTING: &str = "ui.language";
pub const THEME_SETTING: &str = "ui.theme";
/// Start with the system (login item), on unless the user turned it off.
pub const START_WITH_SYSTEM_SETTING: &str = "app.start_with_system";
/// Check for updates at start and every 24 hours, on unless the user turned it off.
pub const CHECK_FOR_UPDATES_SETTING: &str = "app.check_for_updates";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub language: Language,
    pub theme: Theme,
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
            start_with_system: true,
            check_for_updates: true,
        }
    }
}

/// The stored preferences; defaults for anything missing or unreadable.
pub async fn load(pool: &SqlitePool) -> Preferences {
    Preferences {
        language: read(pool, LANGUAGE_SETTING).await,
        theme: read(pool, THEME_SETTING).await,
        start_with_system: read_flag(pool, START_WITH_SYSTEM_SETTING).await,
        check_for_updates: read_flag(pool, CHECK_FOR_UPDATES_SETTING).await,
    }
}

/// Stores every preference.
pub async fn save(pool: &SqlitePool, preferences: &Preferences) -> Result<(), SettingsError> {
    settings::set(pool, LANGUAGE_SETTING, &preferences.language).await?;
    settings::set(pool, THEME_SETTING, &preferences.theme).await?;
    settings::set(
        pool,
        START_WITH_SYSTEM_SETTING,
        &preferences.start_with_system,
    )
    .await?;
    settings::set(
        pool,
        CHECK_FOR_UPDATES_SETTING,
        &preferences.check_for_updates,
    )
    .await?;
    Ok(())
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
    use crate::db::test_pool;

    #[tokio::test]
    async fn defaults_when_nothing_is_stored() {
        let pool = test_pool().await;
        assert_eq!(
            load(&pool).await,
            Preferences {
                language: Language::System,
                theme: Theme::System,
                start_with_system: true,
                check_for_updates: true,
            }
        );
    }

    #[tokio::test]
    async fn round_trips() {
        let pool = test_pool().await;
        let chosen = Preferences {
            language: Language::De,
            theme: Theme::Dark,
            start_with_system: false,
            check_for_updates: false,
        };
        save(&pool, &chosen).await.unwrap();
        assert_eq!(load(&pool).await, chosen);
    }

    #[tokio::test]
    async fn unreadable_values_fall_back_to_the_default() {
        let pool = test_pool().await;
        settings::set(&pool, THEME_SETTING, "purple").await.unwrap();
        settings::set(&pool, START_WITH_SYSTEM_SETTING, "yes")
            .await
            .unwrap();
        let loaded = load(&pool).await;
        assert!(loaded.start_with_system, "unreadable means on");
        assert!(loaded.check_for_updates);
        assert_eq!(loaded.theme, Theme::System);
    }

    #[test]
    fn serializes_for_the_frontend() {
        let json = serde_json::to_value(Preferences::default()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "language": "system",
                "theme": "system",
                "startWithSystem": true,
                "checkForUpdates": true
            })
        );
    }
}
