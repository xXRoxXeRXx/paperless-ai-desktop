//! Checking an Instance address before signing in: which kind of Instance answers, and can the
//! client work with it?
//!
//! Paperless-AI's `GET /api/session` is asked first. When that does not answer like Paperless-AI,
//! an unauthenticated request checks for Paperless-ngx ([`ngx::detect`]). Paperless-ngx names its
//! version only to an authenticated request, so its version is checked at sign-in.

use super::address::{check_url, normalise_url, UrlPolicy};
use super::connection::ConnectionSettings;
use super::ngx::detect::{self, NgxProbe};
use super::{
    ArchiveMode, HttpInstanceClient, InstanceError, InstanceKind, PaperlessAiClient, SessionInfo,
};
use serde::Serialize;

/// The outcome of checking an address, one per message on the connect screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InstanceCheck {
    /// An Instance the client can sign in to: a Paperless-AI Instance with the Built-in Archive,
    /// or a Paperless-ngx Instance.
    Connected {
        /// The normalised address, to sign in with.
        url: String,
        instance_kind: InstanceKind,
        /// False for a local `http://` address ("Not encrypted").
        encrypted: bool,
        /// The Paperless-AI version; `None` for Paperless-ngx, which names it only after sign-in.
        version: Option<String>,
    },
    /// Paperless-AI in Companion Mode: the user connects to its Paperless-ngx instead.
    CompanionMode,
    /// Paperless-AI older than 4.9.0.
    VersionTooOld { found: String },
    /// The Paperless-AI Instance answers, but its archive is not set up yet.
    ArchiveNotSetUp,
    /// Paperless-ngx refused the host name (`PAPERLESS_ALLOWED_HOSTS`).
    HostNotAllowed { host: String },
    /// `http://` to an address outside the user's network.
    HttpRefused,
    /// Neither Paperless-AI nor Paperless-ngx answers at this address.
    NotFound,
}

/// Normalises `input`, applies the HTTP policy and finds out which kind of Instance answers.
pub async fn check_instance(input: &str) -> InstanceCheck {
    let url = normalise_url(input);
    let encrypted = match check_url(&url).await {
        Ok(UrlPolicy::Allowed { encrypted }) => encrypted,
        Ok(UrlPolicy::Refused) => return InstanceCheck::HttpRefused,
        Err(_) => return InstanceCheck::NotFound,
    };
    let connection = ConnectionSettings::new(url.clone());
    let client = match HttpInstanceClient::new(&connection, None) {
        Ok(client) => client,
        Err(_) => return InstanceCheck::NotFound,
    };
    match session_outcome(url.clone(), encrypted, client.get_session().await) {
        InstanceCheck::NotFound => {
            let probe = detect::probe(&connection).await;
            ngx_outcome(url, encrypted, probe)
        }
        outcome => outcome,
    }
}

/// Maps the answer of `GET /api/session` to the outcome shown to the user. [`InstanceCheck::NotFound`]
/// means "not Paperless-AI".
pub fn session_outcome(
    url: String,
    encrypted: bool,
    session: Result<SessionInfo, InstanceError>,
) -> InstanceCheck {
    match session {
        Ok(SessionInfo {
            archive: Some(archive),
            version,
            ..
        }) => match archive.mode {
            ArchiveMode::Builtin => InstanceCheck::Connected {
                url,
                instance_kind: InstanceKind::PaperlessAi,
                encrypted,
                version: Some(version),
            },
            ArchiveMode::Paperless => InstanceCheck::CompanionMode,
        },
        Ok(SessionInfo { archive: None, .. }) => InstanceCheck::ArchiveNotSetUp,
        Err(InstanceError::VersionTooOld { found }) => InstanceCheck::VersionTooOld { found },
        Err(_) => InstanceCheck::NotFound,
    }
}

/// Maps the Paperless-ngx probe to the outcome shown to the user.
pub fn ngx_outcome(url: String, encrypted: bool, probe: NgxProbe) -> InstanceCheck {
    match probe {
        NgxProbe::PaperlessNgx => InstanceCheck::Connected {
            url,
            instance_kind: InstanceKind::PaperlessNgx,
            encrypted,
            version: None,
        },
        NgxProbe::HostNotAllowed { host } => InstanceCheck::HostNotAllowed { host },
        NgxProbe::NotPaperlessNgx => InstanceCheck::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::FakeInstance;
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn outcome_from_the_fake_in_both_modes() {
        assert_eq!(
            session_outcome(
                "https://x".into(),
                true,
                FakeInstance::builtin().get_session().await
            ),
            InstanceCheck::Connected {
                url: "https://x".into(),
                instance_kind: InstanceKind::PaperlessAi,
                encrypted: true,
                version: Some("4.9.0".into())
            }
        );
        assert_eq!(
            session_outcome(
                "https://x".into(),
                true,
                FakeInstance::builtin()
                    .with_session_archive_mode(ArchiveMode::Paperless)
                    .get_session()
                    .await
            ),
            InstanceCheck::CompanionMode
        );
    }

    #[test]
    fn outcome_for_every_probe() {
        assert_eq!(
            ngx_outcome("http://nas".into(), false, NgxProbe::PaperlessNgx),
            InstanceCheck::Connected {
                url: "http://nas".into(),
                instance_kind: InstanceKind::PaperlessNgx,
                encrypted: false,
                version: None
            }
        );
        assert_eq!(
            ngx_outcome(
                "u".into(),
                true,
                NgxProbe::HostNotAllowed { host: "nas".into() }
            ),
            InstanceCheck::HostNotAllowed { host: "nas".into() }
        );
        assert_eq!(
            ngx_outcome("u".into(), true, NgxProbe::NotPaperlessNgx),
            InstanceCheck::NotFound
        );
    }

    #[test]
    fn outcome_for_every_answer() {
        let not_set_up = SessionInfo {
            version: "4.9.0".into(),
            user: None,
            archive: None,
        };
        assert_eq!(
            session_outcome("u".into(), true, Ok(not_set_up)),
            InstanceCheck::ArchiveNotSetUp
        );
        assert_eq!(
            session_outcome(
                "u".into(),
                true,
                Err(InstanceError::VersionTooOld {
                    found: "4.8.1".into()
                })
            ),
            InstanceCheck::VersionTooOld {
                found: "4.8.1".into()
            }
        );
        for error in [
            InstanceError::Network("refused".into()),
            InstanceError::NotFound,
            InstanceError::Server { status: 502 },
            InstanceError::Other("not json".into()),
        ] {
            assert_eq!(
                session_outcome("u".into(), true, Err(error)),
                InstanceCheck::NotFound
            );
        }
    }

    #[test]
    fn serializes_for_the_frontend() {
        let connected = InstanceCheck::Connected {
            url: "https://x".into(),
            instance_kind: InstanceKind::PaperlessAi,
            encrypted: false,
            version: Some("4.9.0".into()),
        };
        assert_eq!(
            serde_json::to_value(connected).unwrap(),
            json!({ "kind": "connected", "url": "https://x", "instanceKind": "paperlessAi", "encrypted": false, "version": "4.9.0" })
        );
        let ngx = InstanceCheck::Connected {
            url: "https://x".into(),
            instance_kind: InstanceKind::PaperlessNgx,
            encrypted: true,
            version: None,
        };
        assert_eq!(
            serde_json::to_value(ngx).unwrap(),
            json!({ "kind": "connected", "url": "https://x", "instanceKind": "paperlessNgx", "encrypted": true, "version": null })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::CompanionMode).unwrap(),
            json!({ "kind": "companionMode" })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::HostNotAllowed { host: "nas".into() }).unwrap(),
            json!({ "kind": "hostNotAllowed", "host": "nas" })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::VersionTooOld {
                found: "4.8".into()
            })
            .unwrap(),
            json!({ "kind": "versionTooOld", "found": "4.8" })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::ArchiveNotSetUp).unwrap(),
            json!({ "kind": "archiveNotSetUp" })
        );
    }

    #[tokio::test]
    async fn check_against_a_local_http_instance() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "version": "4.9.3", "archive": { "mode": "builtin", "officeDocuments": true }
            })))
            .mount(&server)
            .await;

        // The mock server listens on 127.0.0.1 over http: allowed, not encrypted.
        let input = format!("  {}/ ", server.uri());
        assert_eq!(
            check_instance(&input).await,
            InstanceCheck::Connected {
                url: server.uri(),
                instance_kind: InstanceKind::PaperlessAi,
                encrypted: false,
                version: Some("4.9.3".into())
            }
        );
    }

    #[tokio::test]
    async fn check_reports_companion_mode_without_asking_for_paperless_ngx() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "version": "4.9.0", "archive": { "mode": "paperless" }
            })))
            .mount(&server)
            .await;
        Mock::given(path("/api/ui_settings/"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        assert_eq!(
            check_instance(&server.uri()).await,
            InstanceCheck::CompanionMode
        );
    }

    #[tokio::test]
    async fn check_finds_paperless_ngx_behind_its_login_redirect() {
        // As Paperless-ngx 2.16.3 and 3.5.1 answer without credentials.
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", "/accounts/login/?next=/api/session"),
            )
            .mount(&server)
            .await;
        Mock::given(path("/api/ui_settings/"))
            .respond_with(
                ResponseTemplate::new(401)
                    .insert_header("www-authenticate", "Token")
                    .set_body_json(
                        json!({ "detail": "Authentication credentials were not provided." }),
                    ),
            )
            .mount(&server)
            .await;
        assert_eq!(
            check_instance(&format!("{}/", server.uri())).await,
            InstanceCheck::Connected {
                url: server.uri(),
                instance_kind: InstanceKind::PaperlessNgx,
                encrypted: false,
                version: None
            }
        );
    }

    #[tokio::test]
    async fn check_reports_a_host_paperless_ngx_refuses() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(400).set_body_string(
                "<html><head><title>Bad Request (400)</title></head><body><h1>Bad Request (400)</h1></body></html>",
            ))
            .mount(&server)
            .await;
        assert_eq!(
            check_instance(&server.uri()).await,
            InstanceCheck::HostNotAllowed {
                host: "127.0.0.1".into()
            }
        );
    }

    #[tokio::test]
    async fn check_reports_old_versions_and_missing_archives() {
        let server = MockServer::start().await;
        Mock::given(path("/old/api/session"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "version": "4.8.0", "archive": null })),
            )
            .mount(&server)
            .await;
        Mock::given(path("/new/api/session"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "version": "4.9.0", "archive": null })),
            )
            .mount(&server)
            .await;

        assert_eq!(
            check_instance(&format!("{}/old", server.uri())).await,
            InstanceCheck::VersionTooOld {
                found: "4.8.0".into()
            }
        );
        assert_eq!(
            check_instance(&format!("{}/new", server.uri())).await,
            InstanceCheck::ArchiveNotSetUp
        );
    }

    #[tokio::test]
    async fn check_refuses_public_http_and_reports_nothing_found() {
        assert_eq!(
            check_instance("http://8.8.8.8").await,
            InstanceCheck::HttpRefused
        );
        assert_eq!(
            check_instance("ftp://nas.local").await,
            InstanceCheck::NotFound
        );

        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>a router</html>"))
            .mount(&server)
            .await;
        assert_eq!(check_instance(&server.uri()).await, InstanceCheck::NotFound);
    }

    /// `PAD_NGX_URL=http://127.0.0.1:18351 cargo test real_server_check -- --ignored`, against the
    /// throwaway servers of `scripts/ngx-fixtures`; `PAD_AI_URL` adds a Paperless-AI Instance.
    #[tokio::test]
    #[ignore = "needs a real Paperless-ngx server"]
    async fn real_server_check() {
        let url = std::env::var("PAD_NGX_URL").expect("PAD_NGX_URL");
        assert!(matches!(
            check_instance(&url).await,
            InstanceCheck::Connected {
                instance_kind: InstanceKind::PaperlessNgx,
                ..
            }
        ));
        if let Ok(url) = std::env::var("PAD_AI_URL") {
            assert!(matches!(
                check_instance(&url).await,
                InstanceCheck::Connected {
                    instance_kind: InstanceKind::PaperlessAi,
                    ..
                }
            ));
        }
    }
}
