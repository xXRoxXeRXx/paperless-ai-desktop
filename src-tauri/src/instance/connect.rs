//! Checking an Instance address before signing in: can the client work with it?

use super::address::{check_url, normalise_url, UrlPolicy};
use super::{ArchiveMode, HttpInstanceClient, InstanceError, PaperlessAiClient, SessionInfo};
use serde::Serialize;

/// The outcome of checking an address, one per message on the connect screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InstanceCheck {
    /// A Paperless-AI Instance the client can work with.
    Connected {
        /// The normalised address, to sign in with.
        url: String,
        archive_mode: ArchiveMode,
        /// False for a local `http://` address ("Not encrypted").
        encrypted: bool,
        version: String,
    },
    /// Paperless-AI older than 4.9.0.
    VersionTooOld { found: String },
    /// The Instance answers, but its archive is not set up yet.
    ArchiveNotSetUp,
    /// `http://` to an address outside the user's network.
    HttpRefused,
    /// No Paperless-AI answers at this address.
    NotFound,
}

/// Normalises `input`, applies the HTTP policy and asks the Instance for its session.
pub async fn check_instance(input: &str) -> InstanceCheck {
    let url = normalise_url(input);
    let encrypted = match check_url(&url).await {
        Ok(UrlPolicy::Allowed { encrypted }) => encrypted,
        Ok(UrlPolicy::Refused) => return InstanceCheck::HttpRefused,
        Err(_) => return InstanceCheck::NotFound,
    };
    let client = match HttpInstanceClient::new(&url, None) {
        Ok(client) => client,
        Err(_) => return InstanceCheck::NotFound,
    };
    let session = client.get_session().await;
    session_outcome(url, encrypted, session)
}

/// Maps the answer of `GET /api/session` to the outcome shown to the user.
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
        }) => InstanceCheck::Connected {
            url,
            archive_mode: archive.mode,
            encrypted,
            version,
        },
        Ok(SessionInfo { archive: None, .. }) => InstanceCheck::ArchiveNotSetUp,
        Err(InstanceError::VersionTooOld { found }) => InstanceCheck::VersionTooOld { found },
        Err(_) => InstanceCheck::NotFound,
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
        for (fake, mode) in [
            (FakeInstance::builtin(), ArchiveMode::Builtin),
            (FakeInstance::companion(), ArchiveMode::Paperless),
        ] {
            let outcome = session_outcome("https://x".into(), true, fake.get_session().await);
            assert_eq!(
                outcome,
                InstanceCheck::Connected {
                    url: "https://x".into(),
                    archive_mode: mode,
                    encrypted: true,
                    version: "4.9.0".into()
                }
            );
        }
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
            archive_mode: ArchiveMode::Paperless,
            encrypted: false,
            version: "4.9.0".into(),
        };
        assert_eq!(
            serde_json::to_value(connected).unwrap(),
            json!({ "kind": "connected", "url": "https://x", "archiveMode": "paperless", "encrypted": false, "version": "4.9.0" })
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
                archive_mode: ArchiveMode::Builtin,
                encrypted: false,
                version: "4.9.3".into()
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
}
