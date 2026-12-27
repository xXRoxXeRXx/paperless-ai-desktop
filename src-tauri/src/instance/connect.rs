//! Checking an Instance address before signing in: which kind of Instance answers, and can the
//! client work with it?
//!
//! Paperless-AI's `GET /api/session` is asked first. When that does not answer like Paperless-AI,
//! an unauthenticated request checks for Paperless-ngx ([`ngx::detect`]). Paperless-ngx names its
//! version only to an authenticated request, so its version is checked at sign-in.
//!
//! Paperless-ngx itself redirects `/api/session` to its login page, so only when it is not found
//! either does a redirect mean that a proxy answers.

use super::address::{check_url, is_in_local_network, normalise_url, UrlPolicy};
use super::client_certificate::{CertificateProblem, ClientCertificate};
use super::connection::ConnectionSettings;
use super::ngx::detect::{self, NgxProbe};
use super::ngx::headless::{self, SsoProvider};
use super::options::{EnteredOptions, InvalidOptions};
use super::proxy_headers::{HeaderProblem, InvalidProxyHeader};
use super::{
    ArchiveMode, HttpInstanceClient, InstanceError, InstanceKind, PaperlessAiClient, SessionInfo,
    SingleSignOnOffer,
};
use crate::single_sign_on;
use serde::Serialize;

/// An identity provider the user can sign in with, as the window gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignInProvider {
    pub id: String,
    pub name: String,
}

impl From<SsoProvider> for SignInProvider {
    fn from(SsoProvider { id, name, .. }: SsoProvider) -> Self {
        SignInProvider { id, name }
    }
}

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
        /// Users can sign in with username and password.
        password_sign_in: bool,
        /// Whether the app offers single sign-on.
        single_sign_on: SingleSignOnOffer,
        /// The identity providers of a Paperless-ngx Instance, one button each. Paperless-AI has one,
        /// which it does not name.
        providers: Vec<SignInProvider>,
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
    /// A redirect, or a 401 or 403 that comes from neither kind of Instance: a reverse proxy or its
    /// sign-in page answers.
    ProxyAnswers,
    /// The Proxy Header in row `index` (from 0) cannot be used; nothing was sent.
    InvalidProxyHeader {
        index: usize,
        problem: HeaderProblem,
    },
    /// The server lets in only clients with a Client Certificate it accepts.
    ClientCertificate { problem: CertificateProblem },
    /// The app does not have the chosen Client Certificate (any more); nothing was sent.
    CertificateGone,
    /// The options stored for the Account cannot be read right now; nothing was sent.
    StoredOptionsUnavailable,
    /// The app cannot connect to the address.
    Unreachable {
        /// macOS may be the one that blocks it: the user has to allow each app the local network.
        local_network_permission: bool,
    },
    /// Something answers at this address, but neither Paperless-AI nor Paperless-ngx; or the address
    /// is not valid.
    NotFound,
}

/// Normalises `input`, checks the options in `entered`, applies the HTTP policy and finds out which
/// kind of Instance answers. `stored` and `checked` fill in what `entered` leaves out
/// ([`EnteredOptions::resolve`]).
pub async fn check_instance(
    input: &str,
    entered: &EnteredOptions,
    stored: Option<&ConnectionSettings>,
    checked: Option<ClientCertificate>,
) -> InstanceCheck {
    let url = normalise_url(input);
    let connection = match entered.resolve(&url, stored, checked) {
        Ok(connection) => connection,
        Err(InvalidOptions::ProxyHeader(InvalidProxyHeader { index, problem })) => {
            return InstanceCheck::InvalidProxyHeader { index, problem }
        }
        Err(InvalidOptions::CertificateGone) => return InstanceCheck::CertificateGone,
    };
    let encrypted = match check_url(&url).await {
        Ok(UrlPolicy::Allowed { encrypted }) => encrypted,
        Ok(UrlPolicy::Refused) => return InstanceCheck::HttpRefused,
        Err(_) => return InstanceCheck::NotFound,
    };
    let client = match HttpInstanceClient::new(&connection, None) {
        Ok(client) => client,
        Err(_) => return InstanceCheck::NotFound,
    };
    let outcome = match session_outcome(url.clone(), encrypted, client.get_session().await) {
        blocked @ (InstanceCheck::NotFound
        | InstanceCheck::ProxyAnswers
        | InstanceCheck::Unreachable { .. }) => {
            let probe = detect::probe(&connection).await;
            let providers = if probe == NgxProbe::PaperlessNgx {
                headless::providers(&connection).await.unwrap_or_default()
            } else {
                Vec::new()
            };
            let providers = providers.into_iter().map(SignInProvider::from).collect();
            match (
                ngx_outcome(url.clone(), encrypted, probe, providers),
                blocked,
            ) {
                // One of the two requests got an answer.
                (InstanceCheck::NotFound, InstanceCheck::Unreachable { .. }) => {
                    InstanceCheck::NotFound
                }
                (InstanceCheck::NotFound | InstanceCheck::Unreachable { .. }, blocked) => blocked,
                (outcome, _) => outcome,
            }
        }
        outcome => outcome,
    };
    match outcome {
        InstanceCheck::Unreachable { .. } => InstanceCheck::Unreachable {
            local_network_permission: cfg!(target_os = "macos") && is_in_local_network(&url).await,
        },
        outcome => outcome,
    }
}

/// Maps the answer of `GET /api/session` to the outcome shown to the user. [`InstanceCheck::NotFound`]
/// and [`InstanceCheck::ProxyAnswers`] mean "not Paperless-AI". An [`InstanceCheck::Unreachable`]
/// does not know about the permission yet.
pub fn session_outcome(
    url: String,
    encrypted: bool,
    session: Result<SessionInfo, InstanceError>,
) -> InstanceCheck {
    match session {
        Ok(SessionInfo {
            archive: Some(archive),
            version,
            login,
            ..
        }) => match archive.mode {
            ArchiveMode::Builtin => InstanceCheck::Connected {
                single_sign_on: if login.app_sso {
                    single_sign_on::offer(&url, encrypted)
                } else {
                    SingleSignOnOffer::NotOffered
                },
                providers: Vec::new(),
                url,
                instance_kind: InstanceKind::PaperlessAi,
                encrypted,
                version: Some(version),
                password_sign_in: login.password,
            },
            ArchiveMode::Paperless => InstanceCheck::CompanionMode,
        },
        Ok(SessionInfo { archive: None, .. }) => InstanceCheck::ArchiveNotSetUp,
        Err(InstanceError::VersionTooOld { found }) => InstanceCheck::VersionTooOld { found },
        Err(InstanceError::ProxyRefused { .. }) => InstanceCheck::ProxyAnswers,
        Err(InstanceError::ClientCertificate(problem)) => {
            InstanceCheck::ClientCertificate { problem }
        }
        Err(InstanceError::Network(_)) => InstanceCheck::Unreachable {
            local_network_permission: false,
        },
        Err(_) => InstanceCheck::NotFound,
    }
}

/// Maps the Paperless-ngx probe to the outcome shown to the user.
/// `providers`: the ones it offers apps for single sign-on. The browser opens only their `https://`
/// addresses, so it works at a local `http://` Instance as well.
pub fn ngx_outcome(
    url: String,
    encrypted: bool,
    probe: NgxProbe,
    providers: Vec<SignInProvider>,
) -> InstanceCheck {
    match probe {
        NgxProbe::PaperlessNgx => InstanceCheck::Connected {
            url,
            instance_kind: InstanceKind::PaperlessNgx,
            encrypted,
            version: None,
            password_sign_in: true,
            single_sign_on: if providers.is_empty() {
                SingleSignOnOffer::NotOffered
            } else {
                SingleSignOnOffer::Offered
            },
            providers,
        },
        NgxProbe::HostNotAllowed { host } => InstanceCheck::HostNotAllowed { host },
        NgxProbe::ProxyAnswers => InstanceCheck::ProxyAnswers,
        NgxProbe::ClientCertificate(problem) => InstanceCheck::ClientCertificate { problem },
        NgxProbe::Unreachable => InstanceCheck::Unreachable {
            local_network_permission: false,
        },
        NgxProbe::NotPaperlessNgx => InstanceCheck::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::proxy_headers::EnteredHeader;
    use crate::instance::{FakeInstance, LoginInfo};
    use serde_json::json;
    use wiremock::matchers::{any, header, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Without Proxy Headers.
    async fn check_instance(input: &str) -> InstanceCheck {
        super::check_instance(input, &EnteredOptions::default(), None, None).await
    }

    fn headers(rows: &[EnteredHeader]) -> EnteredOptions {
        EnteredOptions {
            proxy_headers: rows.to_vec(),
            ..EnteredOptions::default()
        }
    }

    fn row(name: &str, value: Option<&str>) -> EnteredHeader {
        EnteredHeader {
            name: name.into(),
            value: value.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn check_gets_through_a_proxy_with_its_header_for_both_kinds() {
        let paperless_ai = ResponseTemplate::new(200).set_body_json(json!({
            "version": "4.9.3", "archive": { "mode": "builtin", "officeDocuments": true }
        }));
        let paperless_ngx = ResponseTemplate::new(401)
            .insert_header("www-authenticate", "Token")
            .set_body_json(json!({ "detail": "Authentication credentials were not provided." }));
        for (instance_path, answer, kind) in [
            ("/api/session", paperless_ai, InstanceKind::PaperlessAi),
            (
                "/api/ui_settings/",
                paperless_ngx,
                InstanceKind::PaperlessNgx,
            ),
        ] {
            for refusal in [
                ResponseTemplate::new(302).insert_header("location", "https://auth.example/"),
                ResponseTemplate::new(401).set_body_string("401 Unauthorized"),
                ResponseTemplate::new(403).set_body_string("<html>Forbidden</html>"),
            ] {
                let server = MockServer::start().await;
                Mock::given(path(instance_path))
                    .and(header("x-proxy-auth", "secret"))
                    .respond_with(answer.clone())
                    .mount(&server)
                    .await;
                Mock::given(any())
                    .respond_with(refusal)
                    .mount(&server)
                    .await;

                let url = server.uri();
                assert_eq!(check_instance(&url).await, InstanceCheck::ProxyAnswers);
                let entered = [row("X-Proxy-Auth", Some("secret"))];
                let outcome = super::check_instance(&url, &headers(&entered), None, None).await;
                assert!(
                    matches!(outcome, InstanceCheck::Connected { instance_kind, .. } if instance_kind == kind),
                    "{outcome:?}"
                );

                // The stored value, for the address it belongs to.
                let mut stored = ConnectionSettings::new(url.clone());
                stored.secrets.proxy_headers = vec![crate::instance::ProxyHeader {
                    name: "X-Proxy-Auth".into(),
                    value: "secret".into(),
                }];
                let kept = [row("X-Proxy-Auth", None)];
                let outcome =
                    super::check_instance(&url, &headers(&kept), Some(&stored), None).await;
                assert!(
                    matches!(outcome, InstanceCheck::Connected { .. }),
                    "{outcome:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_unusable_header_is_refused_before_anything_is_sent() {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let entered = [row("X-Proxy", Some("a")), row("Host", Some("b"))];
        assert_eq!(
            super::check_instance(&server.uri(), &headers(&entered), None, None).await,
            InstanceCheck::InvalidProxyHeader {
                index: 1,
                problem: HeaderProblem::ReservedName
            }
        );
    }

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
                version: Some("4.9.0".into()),
                password_sign_in: true,
                single_sign_on: SingleSignOnOffer::NotOffered,
                providers: Vec::new(),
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
    fn the_session_says_how_users_sign_in() {
        let outcome = |url: &str, login: serde_json::Value| {
            let mut answer = json!({ "version": "4.12.0", "archive": { "mode": "builtin" } });
            if !login.is_null() {
                answer["login"] = login;
            }
            let session = serde_json::from_value(answer).unwrap();
            match session_outcome(url.into(), url.starts_with("https"), Ok(session)) {
                InstanceCheck::Connected {
                    password_sign_in,
                    single_sign_on,
                    ..
                } => (password_sign_in, single_sign_on),
                other => panic!("{other:?}"),
            }
        };
        use SingleSignOnOffer::{NeedsHttps, NotOffered, Offered};
        let (https, name) = ("https://docs.example", "http://nas.local:3000");
        assert_eq!(outcome(https, json!(null)), (true, NotOffered));
        // 4.9 does not know `appSso`.
        let old = json!({ "password": false, "sso": "Company" });
        assert_eq!(outcome(https, old), (false, NotOffered));
        let both = json!({ "password": true, "sso": "Company", "appSso": true });
        assert_eq!(outcome(https, both.clone()), (true, Offered));
        assert_eq!(outcome(name, both.clone()), (true, NeedsHttps));
        assert_eq!(outcome("http://192.168.1.5:3000", both), (true, Offered));
        let only = json!({ "password": false, "sso": "Company", "appSso": true });
        assert_eq!(outcome(https, only), (false, Offered));
    }

    #[test]
    fn outcome_for_every_probe() {
        assert_eq!(
            ngx_outcome(
                "http://nas".into(),
                false,
                NgxProbe::PaperlessNgx,
                Vec::new()
            ),
            InstanceCheck::Connected {
                url: "http://nas".into(),
                instance_kind: InstanceKind::PaperlessNgx,
                encrypted: false,
                version: None,
                password_sign_in: true,
                single_sign_on: SingleSignOnOffer::NotOffered,
                providers: Vec::new(),
            }
        );
        assert_eq!(
            ngx_outcome(
                "u".into(),
                true,
                NgxProbe::HostNotAllowed { host: "nas".into() },
                Vec::new()
            ),
            InstanceCheck::HostNotAllowed { host: "nas".into() }
        );
        assert_eq!(
            ngx_outcome("u".into(), true, NgxProbe::NotPaperlessNgx, Vec::new()),
            InstanceCheck::NotFound
        );
    }

    #[test]
    fn outcome_for_every_answer() {
        let not_set_up = SessionInfo {
            version: "4.9.0".into(),
            user: None,
            archive: None,
            login: LoginInfo::default(),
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
        assert_eq!(
            session_outcome(
                "u".into(),
                true,
                Err(InstanceError::Network("refused".into()))
            ),
            InstanceCheck::Unreachable {
                local_network_permission: false
            }
        );
        for error in [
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
            password_sign_in: true,
            single_sign_on: SingleSignOnOffer::NotOffered,
            providers: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(connected).unwrap(),
            json!({ "kind": "connected", "url": "https://x", "instanceKind": "paperlessAi", "encrypted": false, "version": "4.9.0", "passwordSignIn": true, "singleSignOn": "notOffered", "providers": [] })
        );
        let ngx = InstanceCheck::Connected {
            url: "https://x".into(),
            instance_kind: InstanceKind::PaperlessNgx,
            encrypted: true,
            version: None,
            password_sign_in: true,
            single_sign_on: SingleSignOnOffer::NotOffered,
            providers: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(ngx).unwrap(),
            json!({ "kind": "connected", "url": "https://x", "instanceKind": "paperlessNgx", "encrypted": true, "version": null, "passwordSignIn": true, "singleSignOn": "notOffered", "providers": [] })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::CompanionMode).unwrap(),
            json!({ "kind": "companionMode" })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::Unreachable {
                local_network_permission: true
            })
            .unwrap(),
            json!({ "kind": "unreachable", "localNetworkPermission": true })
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
            serde_json::to_value(InstanceCheck::ProxyAnswers).unwrap(),
            json!({ "kind": "proxyAnswers" })
        );
        assert_eq!(
            serde_json::to_value(InstanceCheck::InvalidProxyHeader {
                index: 1,
                problem: HeaderProblem::InvalidValue
            })
            .unwrap(),
            json!({ "kind": "invalidProxyHeader", "index": 1, "problem": "invalidValue" })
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
                version: Some("4.9.3".into()),
                password_sign_in: true,
                single_sign_on: SingleSignOnOffer::NotOffered,
                providers: Vec::new(),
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
                version: None,
                password_sign_in: true,
                single_sign_on: SingleSignOnOffer::NotOffered,
                providers: Vec::new(),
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

    #[tokio::test]
    async fn check_reports_an_address_nothing_listens_at() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(
            check_instance(&format!("http://{address}")).await,
            InstanceCheck::Unreachable {
                local_network_permission: false
            }
        );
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
