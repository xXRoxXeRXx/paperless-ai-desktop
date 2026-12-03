//! The reqwest implementation of [`InstanceClient`].
//!
//! - The API Key goes in the `x-api-key` header, marked sensitive so it never shows in `Debug`
//!   output. This module logs nothing.
//! - Redirects are not followed: an HTTPS address must not be able to send the API Key elsewhere.
//! - TLS is rustls with the platform verifier, so certificates trusted by the OS (including a
//!   private CA at home) are accepted.

use super::{
    DocumentPage, InstanceClient, InstanceError, SessionInfo, SessionUser, SignInResult,
    UploadResult,
};
use async_trait::async_trait;
use reqwest::header::{HeaderValue, RETRY_AFTER};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

/// The oldest Paperless-AI version the client works with.
pub const MIN_INSTANCE_VERSION: semver::Version = semver::Version::new(4, 9, 0);

/// The API Key scopes the client asks for (FR-4).
pub const APP_SCOPES: [&str; 3] = ["read", "write", "upload"];

const API_KEY_HEADER: &str = "x-api-key";

pub struct HttpInstanceClient {
    base_url: String,
    api_key: RwLock<Option<String>>,
    http: reqwest::Client,
}

impl std::fmt::Debug for HttpInstanceClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpInstanceClient")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key().map(|_| "<redacted>"))
            .finish()
    }
}

impl HttpInstanceClient {
    /// A client for the Instance at `base_url` (e.g. `https://paperless.example`), using `api_key`
    /// when one is given.
    pub fn new(base_url: &str, api_key: Option<String>) -> Result<Self, InstanceError> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent())
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| InstanceError::Other(format!("HTTP client: {error}")))?;
        Ok(HttpInstanceClient {
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key: RwLock::new(api_key),
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The API Key in use: the one given to [`Self::new`], or the one issued by the last sign-in.
    pub fn api_key(&self) -> Option<String> {
        self.api_key
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn set_api_key(&self, api_key: Option<String>) {
        *self
            .api_key
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = api_key;
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, InstanceError> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base_url));
        if let Some(key) = self.api_key() {
            let mut value = HeaderValue::from_str(&key).map_err(|_| {
                InstanceError::Other("the API Key contains invalid characters".to_owned())
            })?;
            value.set_sensitive(true);
            request = request.header(API_KEY_HEADER, value);
        }
        Ok(request)
    }

    async fn token(&self, body: &TokenRequest<'_>) -> Result<SignInResult, InstanceError> {
        let answer: TokenAnswer =
            send_json(self.request(Method::POST, "/api/auth/token")?.json(body)).await?;
        let result = match answer {
            TokenAnswer::Token {
                token,
                key_id,
                user,
            } => {
                self.set_api_key(Some(token.clone()));
                SignInResult::Token {
                    token,
                    key_id,
                    user,
                }
            }
            TokenAnswer::TwoFactor { ticket, .. } => SignInResult::TwoFactor { ticket },
        };
        Ok(result)
    }
}

fn user_agent() -> String {
    format!("Paperless-AI-Desktop/{}", env!("CARGO_PKG_VERSION"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ticket: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
    device_name: &'a str,
    scopes: [&'static str; 3],
}

/// `POST /api/auth/token` answers either a new key or a two-factor ticket.
#[derive(Deserialize)]
#[serde(untagged)]
enum TokenAnswer {
    #[serde(rename_all = "camelCase")]
    Token {
        token: String,
        key_id: i64,
        user: SessionUser,
    },
    #[serde(rename_all = "camelCase")]
    TwoFactor {
        #[allow(dead_code)]
        two_factor: bool,
        ticket: String,
    },
}

/// The error body of the Instance: `{ error, code? }`.
#[derive(Deserialize, Default)]
struct ErrorBody {
    error: Option<String>,
    code: Option<String>,
}

/// Sends `request` and decodes a JSON answer, or maps the failure.
async fn send_json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, InstanceError> {
    let response = send(request).await?;
    response
        .json::<T>()
        .await
        .map_err(|_| InstanceError::Other("the Instance sent an answer the app cannot read".into()))
}

/// Sends `request` and returns the response if its status is 2xx.
async fn send(request: RequestBuilder) -> Result<Response, InstanceError> {
    let response = request.send().await.map_err(network_error)?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(status_error(response).await)
    }
}

fn network_error(error: reqwest::Error) -> InstanceError {
    // reqwest errors name the URL but never headers, so the API Key cannot leak through them.
    InstanceError::Network(error.without_url().to_string())
}

async fn status_error(response: Response) -> InstanceError {
    let status = response.status();
    let retry_after_secs = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let body: ErrorBody = response.json().await.unwrap_or_default();
    map_status(status, body, retry_after_secs)
}

fn map_status(status: StatusCode, body: ErrorBody, retry_after_secs: Option<u64>) -> InstanceError {
    let ErrorBody { error, code } = body;
    match status {
        StatusCode::UNAUTHORIZED => InstanceError::Unauthorized {
            code,
            message: error,
        },
        StatusCode::FORBIDDEN => InstanceError::Forbidden {
            code,
            message: error,
        },
        StatusCode::NOT_FOUND => InstanceError::NotFound,
        StatusCode::CONFLICT if code.as_deref() == Some("not_supported_by_backend") => {
            InstanceError::NotSupported(error.unwrap_or_default())
        }
        StatusCode::UNSUPPORTED_MEDIA_TYPE => InstanceError::UnsupportedFile {
            reason: error.unwrap_or_else(|| status.to_string()),
        },
        StatusCode::TOO_MANY_REQUESTS => InstanceError::RateLimited { retry_after_secs },
        status if status.is_server_error() => InstanceError::Server {
            status: status.as_u16(),
        },
        status if status.is_redirection() => {
            InstanceError::Other(format!("the Instance redirected the request ({status})"))
        }
        status => InstanceError::Other(error.unwrap_or_else(|| status.to_string())),
    }
}

/// Parses a Paperless-AI version leniently: `v4.9`, `4.9.0`, `4.10.1-beta.2`.
fn parse_version(version: &str) -> Option<semver::Version> {
    let trimmed = version.trim().trim_start_matches('v');
    if let Ok(parsed) = semver::Version::parse(trimmed) {
        return Some(parsed);
    }
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    if parts.next().is_some() {
        return None;
    }
    Some(semver::Version::new(major, minor, patch))
}

/// `VersionTooOld` unless `version` is at least [`MIN_INSTANCE_VERSION`].
pub fn check_version(version: &str) -> Result<(), InstanceError> {
    match parse_version(version) {
        Some(parsed) if parsed >= MIN_INSTANCE_VERSION => Ok(()),
        _ => Err(InstanceError::VersionTooOld {
            found: version.to_owned(),
        }),
    }
}

fn not_yet(what: &str) -> InstanceError {
    InstanceError::Other(format!("{what} is not implemented in the HTTP client yet"))
}

#[async_trait]
impl InstanceClient for HttpInstanceClient {
    async fn get_session(&self) -> Result<SessionInfo, InstanceError> {
        let session: SessionInfo = send_json(self.request(Method::GET, "/api/session")?).await?;
        check_version(&session.version)?;
        Ok(session)
    }

    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
        code: Option<&str>,
    ) -> Result<SignInResult, InstanceError> {
        self.token(&TokenRequest {
            username: Some(username),
            password: Some(password),
            ticket: None,
            code,
            device_name,
            scopes: APP_SCOPES,
        })
        .await
    }

    async fn sign_in_ticket(
        &self,
        ticket: &str,
        code: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError> {
        self.token(&TokenRequest {
            username: None,
            password: None,
            ticket: Some(ticket),
            code: Some(code),
            device_name,
            scopes: APP_SCOPES,
        })
        .await
    }

    async fn sign_out(&self) -> Result<(), InstanceError> {
        send(self.request(Method::DELETE, "/api/auth/token")?).await?;
        self.set_api_key(None);
        Ok(())
    }

    async fn upload(
        &self,
        _path: &Path,
        _filename: &str,
        _idempotency_key: &str,
    ) -> Result<UploadResult, InstanceError> {
        Err(not_yet("upload"))
    }

    async fn upload_version(
        &self,
        _document_id: i64,
        _path: &Path,
        _filename: &str,
        _comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        Err(not_yet("upload_version"))
    }

    async fn list_documents(
        &self,
        _cursor: Option<&str>,
        _modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError> {
        Err(not_yet("list_documents"))
    }

    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError> {
        Err(not_yet("list_document_ids"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::ArchiveMode;
    use serde_json::json;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    const KEY: &str = "pai_secret_key";

    fn session_body(version: &str) -> serde_json::Value {
        json!({
            "authenticated": true, "setupRequired": false, "needsUser": false, "setupCode": false,
            "user": { "id": 3, "username": "anna", "role": "member", "displayName": "Anna", "avatarUrl": null },
            "version": version,
            "features": { "rag": true, "calendar": false },
            "archive": { "mode": "builtin", "label": "Built-in", "capabilities": {}, "officeDocuments": false },
            "login": { "password": true, "sso": null }
        })
    }

    fn token_body() -> serde_json::Value {
        json!({
            "token": "pai_new", "keyId": 12, "scopes": ["read", "write", "upload"],
            "user": { "id": 3, "username": "anna", "displayName": null, "role": "member", "avatarUrl": null }
        })
    }

    async fn client(server: &MockServer, key: Option<&str>) -> HttpInstanceClient {
        HttpInstanceClient::new(&format!("{}/", server.uri()), key.map(str::to_owned)).unwrap()
    }

    #[test]
    fn versions_are_compared_as_semver() {
        assert!(check_version("4.9.0").is_ok());
        assert!(check_version("4.10.0").is_ok());
        assert!(check_version("v5.0").is_ok());
        assert!(check_version("4.9.1-beta.1").is_ok());
        assert_eq!(
            check_version("4.8.12"),
            Err(InstanceError::VersionTooOld {
                found: "4.8.12".into()
            })
        );
        assert!(check_version("4.9.0-rc.1").is_err());
        assert!(check_version("dev").is_err());
    }

    #[test]
    fn debug_output_hides_the_api_key() {
        let client = HttpInstanceClient::new("https://x.example", Some(KEY.into())).unwrap();
        let debug = format!("{client:?}");
        assert!(!debug.contains(KEY), "{debug}");
        assert!(debug.contains("redacted"));
    }

    #[tokio::test]
    async fn session_sends_key_and_user_agent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/session"))
            .and(header("x-api-key", KEY))
            .and(header("user-agent", user_agent().as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.9.0")))
            .expect(1)
            .mount(&server)
            .await;

        let session = client(&server, Some(KEY))
            .await
            .get_session()
            .await
            .unwrap();
        assert_eq!(session.version, "4.9.0");
        assert_eq!(session.user.unwrap().display_name.as_deref(), Some("Anna"));
        assert_eq!(session.archive.unwrap().mode, ArchiveMode::Builtin);
        assert!(user_agent().starts_with("Paperless-AI-Desktop/"));
    }

    #[tokio::test]
    async fn no_key_header_without_a_key() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.9.0")))
            .mount(&server)
            .await;

        client(&server, None).await.get_session().await.unwrap();
        let requests = server.received_requests().await.unwrap();
        assert!(!requests[0].headers.contains_key(API_KEY_HEADER));
    }

    #[tokio::test]
    async fn old_instance_is_too_old() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.8.3")))
            .mount(&server)
            .await;

        assert_eq!(
            client(&server, None).await.get_session().await,
            Err(InstanceError::VersionTooOld {
                found: "4.8.3".into()
            })
        );
    }

    #[tokio::test]
    async fn non_json_answer_is_other() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>router login</html>"))
            .mount(&server)
            .await;

        assert!(matches!(
            client(&server, None).await.get_session().await,
            Err(InstanceError::Other(_))
        ));
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "/elsewhere/api/session"),
            )
            .mount(&server)
            .await;
        Mock::given(path("/elsewhere/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.9.0")))
            .expect(0)
            .mount(&server)
            .await;

        assert!(matches!(
            client(&server, Some(KEY)).await.get_session().await,
            Err(InstanceError::Other(_))
        ));
    }

    #[tokio::test]
    async fn unreachable_instance_is_a_network_error() {
        // A port nothing listens on (wiremock keeps dropped servers running in a pool).
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client = HttpInstanceClient::new(&format!("http://127.0.0.1:{port}"), None).unwrap();
        assert!(matches!(
            client.get_session().await,
            Err(InstanceError::Network(_))
        ));
    }

    #[tokio::test]
    async fn sign_in_sends_credentials_and_keeps_the_new_key() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .and(body_json(json!({
                "username": "anna", "password": "pw", "deviceName": "Paperless-AI Desktop (pc)",
                "scopes": ["read", "write", "upload"]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server, None).await;
        let result = client
            .sign_in("anna", "pw", "Paperless-AI Desktop (pc)", None)
            .await
            .unwrap();
        assert_eq!(
            result,
            SignInResult::Token {
                token: "pai_new".into(),
                key_id: 12,
                user: SessionUser {
                    id: 3,
                    username: "anna".into(),
                    display_name: None
                }
            }
        );
        assert_eq!(client.api_key().as_deref(), Some("pai_new"));
    }

    #[tokio::test]
    async fn sign_in_with_code_sends_it_along() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .and(body_json(json!({
                "username": "anna", "password": "pw", "code": "123456", "deviceName": "pc",
                "scopes": ["read", "write", "upload"]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
            .expect(1)
            .mount(&server)
            .await;

        let result = client(&server, None)
            .await
            .sign_in("anna", "pw", "pc", Some("123456"))
            .await
            .unwrap();
        assert!(matches!(result, SignInResult::Token { .. }));
    }

    #[tokio::test]
    async fn two_factor_answer_and_ticket_step() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .and(body_json(json!({
                "username": "anna", "password": "pw", "deviceName": "pc",
                "scopes": ["read", "write", "upload"]
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "twoFactor": true, "ticket": "t-1" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .and(body_json(json!({
                "ticket": "t-1", "code": "123456", "deviceName": "pc",
                "scopes": ["read", "write", "upload"]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server, None).await;
        let first = client.sign_in("anna", "pw", "pc", None).await.unwrap();
        assert_eq!(
            first,
            SignInResult::TwoFactor {
                ticket: "t-1".into()
            }
        );
        assert_eq!(client.api_key(), None);

        let second = client.sign_in_ticket("t-1", "123456", "pc").await.unwrap();
        assert!(matches!(second, SignInResult::Token { .. }));
        assert_eq!(client.api_key().as_deref(), Some("pai_new"));
    }

    async fn token_error(template: ResponseTemplate) -> InstanceError {
        let server = MockServer::start().await;
        Mock::given(path("/api/auth/token"))
            .respond_with(template)
            .mount(&server)
            .await;
        client(&server, None)
            .await
            .sign_in_ticket("t-1", "123456", "pc")
            .await
            .unwrap_err()
    }

    #[tokio::test]
    async fn expired_ticket_keeps_its_code() {
        let error = token_error(ResponseTemplate::new(401).set_body_json(json!({
            "error": "The sign-in has expired – enter your password again", "code": "ticket_expired"
        })))
        .await;
        assert_eq!(
            error,
            InstanceError::Unauthorized {
                code: Some("ticket_expired".into()),
                message: Some("The sign-in has expired – enter your password again".into())
            }
        );
    }

    #[tokio::test]
    async fn password_login_disabled_keeps_code_and_message() {
        let error = token_error(ResponseTemplate::new(403).set_body_json(json!({
            "error": "Signing in with a password is switched off", "code": "password_login_disabled"
        })))
        .await;
        assert_eq!(
            error,
            InstanceError::Forbidden {
                code: Some("password_login_disabled".into()),
                message: Some("Signing in with a password is switched off".into())
            }
        );
    }

    #[tokio::test]
    async fn wrong_password_is_unauthorized_without_code() {
        let error = token_error(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "Invalid username or password" })),
        )
        .await;
        assert_eq!(
            error,
            InstanceError::Unauthorized {
                code: None,
                message: Some("Invalid username or password".into())
            }
        );
    }

    #[tokio::test]
    async fn rate_limit_reads_retry_after() {
        let error = token_error(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "42")
                .set_body_json(json!({ "error": "Rate limit exceeded" })),
        )
        .await;
        assert_eq!(
            error,
            InstanceError::RateLimited {
                retry_after_secs: Some(42)
            }
        );

        let without = token_error(ResponseTemplate::new(429)).await;
        assert_eq!(
            without,
            InstanceError::RateLimited {
                retry_after_secs: None
            }
        );
    }

    #[tokio::test]
    async fn other_statuses_are_mapped() {
        assert_eq!(
            token_error(ResponseTemplate::new(503)).await,
            InstanceError::Server { status: 503 }
        );
        assert_eq!(
            token_error(ResponseTemplate::new(404)).await,
            InstanceError::NotFound
        );
        assert_eq!(
            token_error(ResponseTemplate::new(409).set_body_json(json!({
                "error": "File versions is not supported by this archive backend",
                "code": "not_supported_by_backend"
            })))
            .await,
            InstanceError::NotSupported(
                "File versions is not supported by this archive backend".into()
            )
        );
        assert_eq!(
            token_error(
                ResponseTemplate::new(400).set_body_json(json!({ "error": "Invalid input" }))
            )
            .await,
            InstanceError::Other("Invalid input".into())
        );
    }

    #[tokio::test]
    async fn sign_out_revokes_and_forgets_the_key() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .and(header("x-api-key", KEY))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ok": true })))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server, Some(KEY)).await;
        client.sign_out().await.unwrap();
        assert_eq!(client.api_key(), None);
    }

    #[tokio::test]
    async fn failed_sign_out_keeps_the_key() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let client = client(&server, Some(KEY)).await;
        assert_eq!(
            client.sign_out().await,
            Err(InstanceError::Server { status: 500 })
        );
        assert_eq!(client.api_key().as_deref(), Some(KEY));
    }

    #[tokio::test]
    async fn the_key_is_not_in_any_error_text() {
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(|request: &Request| {
                // Echoing the request back must not be how the key ends up in an error either.
                ResponseTemplate::new(500).set_body_string(format!("{:?}", request.headers))
            })
            .mount(&server)
            .await;
        let error = client(&server, Some(KEY))
            .await
            .get_session()
            .await
            .unwrap_err();
        assert!(!format!("{error:?} {error}").contains(KEY));
    }
}
