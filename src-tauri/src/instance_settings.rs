//! What the app remembers about the signed-in Instance, read from `GET /api/session` at start and
//! after each sign-in: the kind of Instance, the archive mode and whether Office files can be
//! uploaded; for a Paperless-ngx Instance also the negotiated API version. Also the
//! Companion Mode warning shown before a Watched Folder is added (US-009 in the PRD).

use crate::db::settings;
use crate::file_types;
use crate::instance::ngx::NgxServer;
use crate::instance::{ArchiveMode, InstanceKind, PaperlessAiClient};
use sqlx::SqlitePool;

/// `app_settings` key of the Instance's archive mode (`"builtin"`, `"paperless"` or `null`).
pub const ARCHIVE_MODE_SETTING: &str = "instance.archive_mode";

/// `app_settings` key of the version the Instance reported: Paperless-AI's (e.g. `"4.9.0"`) or
/// Paperless-ngx's (e.g. `"2.16.3"`).
pub const VERSION_SETTING: &str = "instance.version";

/// `app_settings` key of the kind of Instance (`"paperlessAi"` or `"paperlessNgx"`).
pub const KIND_SETTING: &str = "instance.kind";

/// `app_settings` key of the API version negotiated with a Paperless-ngx Instance (`9` or `10`);
/// `null` for a Paperless-AI Instance.
pub const API_VERSION_SETTING: &str = "instance.api_version";

/// `app_settings` key: the user chose "Don't show again" in the Companion Mode warning.
pub const COMPANION_WARNING_DISMISSED_SETTING: &str = "ui.companion_warning_dismissed";

/// What Settings → Account and About show about the signed-in Instance, as last read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    /// The kind of Instance; `None` until the Instance was asked once.
    pub kind: Option<InstanceKind>,
    /// Paperless-AI only; `None` for a Paperless-ngx Instance.
    pub archive_mode: Option<ArchiveMode>,
    /// The Paperless-AI or Paperless-ngx version; `None` until the Instance was asked once.
    pub version: Option<String>,
    /// Paperless-ngx: the Account setting "Tika is enabled in Paperless-ngx".
    pub tika_enabled: bool,
}

/// Asks the Instance for its session and stores the archive mode, the version and the Office
/// setting. When the
/// Instance cannot be asked, the stored values stay.
pub async fn refresh(pool: &SqlitePool, client: &dyn PaperlessAiClient) {
    let Ok(session) = client.get_session().await else {
        return;
    };
    file_types::store_office_enabled(pool, &session).await;
    store_kind(pool, InstanceKind::PaperlessAi, None).await;
    let mode = session.archive.as_ref().map(|archive| archive.mode);
    // A failed write only means the value is read again next time.
    let _ = settings::set(pool, ARCHIVE_MODE_SETTING, &mode).await;
    let _ = settings::set(pool, VERSION_SETTING, &session.version).await;
}

/// Stores what the client agreed on with a Paperless-ngx Instance: its kind, the API version and
/// the Paperless-ngx version (cleared when the server named none). A Paperless-ngx Instance has no
/// archive mode, so the stored one is cleared.
pub async fn store_ngx(pool: &SqlitePool, server: &NgxServer) {
    store_kind(pool, InstanceKind::PaperlessNgx, Some(server.api_version)).await;
    let _ = settings::set(pool, ARCHIVE_MODE_SETTING, &None::<ArchiveMode>).await;
    let _ = settings::set(pool, VERSION_SETTING, &server.version).await;
}

/// Stores the kind of Instance and, for a Paperless-ngx Instance, the negotiated API version
/// (`None` clears it). A failed write only means the values are stored again at the next refresh.
pub async fn store_kind(pool: &SqlitePool, kind: InstanceKind, api_version: Option<u32>) {
    let api_version = api_version.filter(|_| kind == InstanceKind::PaperlessNgx);
    let _ = settings::set(pool, KIND_SETTING, &kind).await;
    let _ = settings::set(pool, API_VERSION_SETTING, &api_version).await;
}

/// The kind of Instance stored by the last refresh; `None` before the first one.
pub async fn kind(pool: &SqlitePool) -> Option<InstanceKind> {
    settings::get::<InstanceKind>(pool, KIND_SETTING)
        .await
        .ok()
        .flatten()
}

/// The API version negotiated with the Paperless-ngx Instance; `None` for a Paperless-AI Instance
/// or before the first refresh.
pub async fn api_version(pool: &SqlitePool) -> Option<u32> {
    settings::get::<Option<u32>>(pool, API_VERSION_SETTING)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// The Paperless-AI or Paperless-ngx version stored by the last [`refresh`] or [`store_ngx`].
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
        kind: kind(pool).await,
        archive_mode: archive_mode(pool).await,
        version: instance_version(pool).await,
        tika_enabled: file_types::tika_enabled(pool).await,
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
    async fn stores_the_kind_and_the_api_version() {
        let pool = test_pool().await;
        assert_eq!(kind(&pool).await, None);
        assert_eq!(api_version(&pool).await, None);

        store_kind(&pool, InstanceKind::PaperlessNgx, Some(10)).await;
        assert_eq!(kind(&pool).await, Some(InstanceKind::PaperlessNgx));
        assert_eq!(api_version(&pool).await, Some(10));

        store_kind(&pool, InstanceKind::PaperlessAi, Some(9)).await;
        assert_eq!(kind(&pool).await, Some(InstanceKind::PaperlessAi));
        assert_eq!(
            api_version(&pool).await,
            None,
            "Paperless-AI has no API version"
        );
    }

    #[tokio::test]
    async fn refresh_of_a_paperless_ai_instance_stores_its_kind() {
        let pool = test_pool().await;
        store_kind(&pool, InstanceKind::PaperlessNgx, Some(9)).await;
        refresh(&pool, &FakeInstance::builtin()).await;
        assert_eq!(kind(&pool).await, Some(InstanceKind::PaperlessAi));
        assert_eq!(api_version(&pool).await, None);
    }

    #[tokio::test]
    async fn refresh_stores_the_instance_version() {
        let pool = test_pool().await;
        assert_eq!(
            info(&pool).await,
            InstanceInfo {
                kind: None,
                archive_mode: None,
                version: None,
                tika_enabled: false,
            }
        );

        refresh(&pool, &FakeInstance::companion().with_version("4.10.1")).await;
        assert_eq!(
            info(&pool).await,
            InstanceInfo {
                kind: Some(InstanceKind::PaperlessAi),
                archive_mode: Some(ArchiveMode::Paperless),
                version: Some("4.10.1".into()),
                tika_enabled: false,
            }
        );
    }

    #[tokio::test]
    async fn store_ngx_replaces_what_a_paperless_ai_instance_left() {
        let pool = test_pool().await;
        refresh(&pool, &FakeInstance::builtin()).await;

        store_ngx(
            &pool,
            &NgxServer {
                api_version: 10,
                server_api_version: 10,
                version: Some("3.5.1".into()),
            },
        )
        .await;
        assert_eq!(
            info(&pool).await,
            InstanceInfo {
                kind: Some(InstanceKind::PaperlessNgx),
                archive_mode: None,
                version: Some("3.5.1".into()),
                tika_enabled: false,
            }
        );
        assert_eq!(api_version(&pool).await, Some(10));

        // A server that names no version leaves none, not an older Instance's.
        store_ngx(
            &pool,
            &NgxServer {
                api_version: 9,
                server_api_version: 9,
                version: None,
            },
        )
        .await;
        assert_eq!(instance_version(&pool).await, None);
        assert_eq!(api_version(&pool).await, Some(9));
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
            kind: Some(InstanceKind::PaperlessNgx),
            archive_mode: None,
            version: Some("2.16.3".into()),
            tika_enabled: true,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "kind": "paperlessNgx",
                "archiveMode": null,
                "version": "2.16.3",
                "tikaEnabled": true
            })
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
