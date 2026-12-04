//! What the app remembers about the signed-in Instance, read from `GET /api/session` at start and
//! after each sign-in: the archive mode and whether Office files can be uploaded. Also the
//! Companion Mode warning shown before a Watched Folder is added (US-009 in the PRD).

use crate::db::settings;
use crate::file_types;
use crate::instance::{ArchiveMode, InstanceClient};
use sqlx::SqlitePool;

/// `app_settings` key of the Instance's archive mode (`"builtin"`, `"paperless"` or `null`).
pub const ARCHIVE_MODE_SETTING: &str = "instance.archive_mode";

/// `app_settings` key of the Paperless-AI version the Instance reported, e.g. `"4.9.0"`.
pub const VERSION_SETTING: &str = "instance.version";

/// `app_settings` key: the user chose "Don't show again" in the Companion Mode warning.
pub const COMPANION_WARNING_DISMISSED_SETTING: &str = "ui.companion_warning_dismissed";

/// What Settings → Account and About show about the signed-in Instance, as last read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    pub archive_mode: Option<ArchiveMode>,
    /// The Paperless-AI version; `None` until the Instance was asked once.
    pub version: Option<String>,
}

/// Asks the Instance for its session and stores the archive mode, the version and the Office
/// setting. When the
/// Instance cannot be asked, the stored values stay.
pub async fn refresh(pool: &SqlitePool, client: &dyn InstanceClient) {
    let Ok(session) = client.get_session().await else {
        return;
    };
    file_types::store_office_enabled(pool, &session).await;
    let mode = session.archive.as_ref().map(|archive| archive.mode);
    // A failed write only means the value is read again next time.
    let _ = settings::set(pool, ARCHIVE_MODE_SETTING, &mode).await;
    let _ = settings::set(pool, VERSION_SETTING, &session.version).await;
}

/// The Paperless-AI version stored by the last [`refresh`].
pub async fn instance_version(pool: &SqlitePool) -> Option<String> {
    settings::get::<String>(pool, VERSION_SETTING)
        .await
        .ok()
        .flatten()
        .filter(|version| !version.is_empty())
}

/// Archive mode and version of the signed-in Instance, as stored by the last [`refresh`].
pub async fn info(pool: &SqlitePool) -> InstanceInfo {
    InstanceInfo {
        archive_mode: archive_mode(pool).await,
        version: instance_version(pool).await,
    }
}

/// The archive mode stored by the last [`refresh`]; `None` when unknown or not set up.
pub async fn archive_mode(pool: &SqlitePool) -> Option<ArchiveMode> {
    settings::get::<Option<ArchiveMode>>(pool, ARCHIVE_MODE_SETTING)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// Whether adding a Watched Folder must first warn that files already in the archive are added
/// again: only in Companion Mode, and only until the user chose "Don't show again".
pub async fn companion_warning_needed(pool: &SqlitePool) -> bool {
    if archive_mode(pool).await != Some(ArchiveMode::Paperless) {
        return false;
    }
    let dismissed = settings::get::<bool>(pool, COMPANION_WARNING_DISMISSED_SETTING)
        .await
        .ok()
        .flatten()
        .unwrap_or(false);
    !dismissed
}

/// Remembers "Don't show again" for the Companion Mode warning.
pub async fn dismiss_companion_warning(pool: &SqlitePool) -> Result<(), settings::SettingsError> {
    settings::set(pool, COMPANION_WARNING_DISMISSED_SETTING, &true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;
    use crate::instance::fake::CallKind;
    use crate::instance::{FakeInstance, InstanceError};

    #[tokio::test]
    async fn refresh_stores_archive_mode_and_office_setting() {
        let pool = test_pool().await;
        assert_eq!(archive_mode(&pool).await, None);

        refresh(
            &pool,
            &FakeInstance::companion().with_office_documents(true),
        )
        .await;
        assert_eq!(archive_mode(&pool).await, Some(ArchiveMode::Paperless));
        assert!(file_types::office_enabled(&pool).await);

        refresh(&pool, &FakeInstance::builtin()).await;
        assert_eq!(archive_mode(&pool).await, Some(ArchiveMode::Builtin));
        assert!(!file_types::office_enabled(&pool).await);
    }

    #[tokio::test]
    async fn refresh_stores_the_instance_version() {
        let pool = test_pool().await;
        assert_eq!(
            info(&pool).await,
            InstanceInfo {
                archive_mode: None,
                version: None
            }
        );

        refresh(&pool, &FakeInstance::companion().with_version("4.10.1")).await;
        assert_eq!(
            info(&pool).await,
            InstanceInfo {
                archive_mode: Some(ArchiveMode::Paperless),
                version: Some("4.10.1".into())
            }
        );
    }

    #[tokio::test]
    async fn an_unreachable_instance_keeps_the_stored_version() {
        let pool = test_pool().await;
        let fake = FakeInstance::builtin();
        refresh(&pool, &fake).await;
        fake.fail_next(CallKind::GetSession, InstanceError::Network("down".into()));
        refresh(&pool, &fake).await;
        assert_eq!(instance_version(&pool).await.as_deref(), Some("4.9.0"));
    }

    #[test]
    fn instance_info_is_camel_case() {
        let json = serde_json::to_value(InstanceInfo {
            archive_mode: Some(ArchiveMode::Builtin),
            version: Some("4.9.0".into()),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"archiveMode": "builtin", "version": "4.9.0"})
        );
    }

    #[tokio::test]
    async fn an_unreachable_instance_keeps_the_stored_mode() {
        let pool = test_pool().await;
        let fake = FakeInstance::companion();
        refresh(&pool, &fake).await;
        fake.fail_next(CallKind::GetSession, InstanceError::Network("down".into()));
        refresh(&pool, &fake).await;
        assert_eq!(archive_mode(&pool).await, Some(ArchiveMode::Paperless));
    }

    #[tokio::test]
    async fn companion_warning_only_in_companion_mode_until_dismissed() {
        let pool = test_pool().await;
        assert!(!companion_warning_needed(&pool).await, "unknown mode");

        refresh(&pool, &FakeInstance::builtin()).await;
        assert!(!companion_warning_needed(&pool).await, "Built-in Archive");

        refresh(&pool, &FakeInstance::companion()).await;
        assert!(companion_warning_needed(&pool).await);

        dismiss_companion_warning(&pool).await.unwrap();
        assert!(!companion_warning_needed(&pool).await);
    }
}
