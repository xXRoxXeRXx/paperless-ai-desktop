//! The reqwest implementation of [`PaperlessAiClient`] for a Paperless-AI Instance with the
//! Built-in Archive. The sync engine uses it through
//! [`crate::remote_index::PaperlessAiInstance`].
//!
//! - The API Key goes in the `x-api-key` header, marked sensitive so it never shows in `Debug`
//!   output. The log gets the method, path and status of each request (debug), never headers,
//!   query strings or bodies.
//! - The Proxy Headers of the connection go with every request, marked sensitive as well.
//! - The Client Certificate of the connection is presented in every TLS handshake.
//! - Redirects are not followed: an HTTPS address must not be able to send the API Key elsewhere.
//!   They and a 401 or 403 without the Instance's error body are [`InstanceError::ProxyRefused`].
//! - TLS is rustls with the platform verifier, so certificates trusted by the OS (including a
//!   private CA at home) are accepted.

use super::address::{http_allowed, via_vpn, ViaVpn};
use super::client_certificate::is_refusal;
use super::local_only::{LocalOnlyResolver, SystemResolver, VpnOnly};
use super::sent_bytes;
use super::transport::{self, Refusal};
use super::{
    ConnectionSettings, DocumentList, DocumentPage, InstanceError, PaperlessAiClient, SessionInfo,
    SessionUser, SignInResult, UploadResult, EXPIRED_SSO_CODE,
};
use async_trait::async_trait;
use futures_util::TryStreamExt;
use reqwest::dns::Resolve;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::multipart::{Form, Part};
use reqwest::{Body, Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::net::IpAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio_util::io::ReaderStream;
use tower::filter::FilterLayer;
use tower::{Layer, Service};
use url::{Host, Url};

/// The oldest Paperless-AI version the client works with.
pub const MIN_INSTANCE_VERSION: semver::Version = semver::Version::new(4, 9, 0);

/// The API Key scopes the client asks for (FR-4).
pub const APP_SCOPES: [&str; 3] = ["read", "write", "upload"];

const API_KEY_HEADER: &str = "x-api-key";

pub struct HttpInstanceClient {
    base_url: String,
    api_key: RwLock<Option<String>>,
    http: reqwest::Client,
    connection: ConnectionSettings,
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
    /// A client for the Instance `connection` leads to, using `api_key`
    /// when one is given.
    pub fn new(
        connection: &ConnectionSettings,
        api_key: Option<String>,
    ) -> Result<Self, InstanceError> {
        let http = build_http_client(connection)?;
        Ok(HttpInstanceClient {
            base_url: connection.address.trim_end_matches('/').to_owned(),
            api_key: RwLock::new(api_key),
            http,
            connection: connection.clone(),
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

    /// Sends the upload `request`. A firewall may refuse just this file, which must not hold up the
    /// others, so after a 403 of a proxy a small request tells whether it lets anything through.
    async fn upload(&self, request: RequestBuilder) -> Result<UploadResult, InstanceError> {
        match self.send_json(request).await {
            Err(InstanceError::ProxyRefused { status: 403 }) => {
                self.get_session().await?;
                Err(InstanceError::Forbidden {
                    code: None,
                    message: None,
                })
            }
            answer => first_result(answer?),
        }
    }

    async fn token(&self, body: &TokenRequest<'_>) -> Result<SignInResult, InstanceError> {
        let answer: TokenAnswer = self
            .send_json(self.request(Method::POST, "/api/auth/token")?.json(body))
            .await?;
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

    /// Sends `request` and decodes a JSON answer, or maps the failure.
    async fn send_json<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, InstanceError> {
        transport::send_json(request, &self.connection, map_refusal, "the Instance").await
    }

    /// Sends `request` and returns the response if its status is 2xx.
    async fn send(&self, request: RequestBuilder) -> Result<Response, InstanceError> {
        transport::send(request, &self.connection, map_refusal).await
    }
}

pub(crate) fn user_agent() -> String {
    format!("Paperless-AI-Desktop/{}", env!("CARGO_PKG_VERSION"))
}

/// The reqwest client both kinds of Instance use: rustls with the platform verifier, no
/// redirects (a credential must not follow them elsewhere), the app's User-Agent, and the Proxy
/// Headers and Client Certificate of `connection`. A header the request sets itself wins over a Proxy Header.
///
/// For an `http://` address the client connects only within the user's network, checked at each
/// new connection ([`LocalOnlyResolver`], [`VpnOnly`]), and never through a proxy: the proxy would resolve the
/// name itself.
pub(super) fn build_http_client(
    connection: &ConnectionSettings,
) -> Result<reqwest::Client, InstanceError> {
    build_http_client_with(connection, Arc::new(SystemResolver), via_vpn)
}

fn build_http_client_with(
    connection: &ConnectionSettings,
    resolver: Arc<dyn Resolve>,
    via_vpn: ViaVpn,
) -> Result<reqwest::Client, InstanceError> {
    http_client_builder(connection, resolver, via_vpn)?
        .build()
        .map_err(|error| InstanceError::Other(format!("HTTP client: {error}")))
}

/// Whether the server at the `https://` address of `connection` asks for a Client Certificate or
/// refuses the one presented, after a connection to it broke without a reason.
///
/// A TLS 1.3 server looks at the certificate only after the handshake, when the request is already
/// on its way. Closing the connection then resets it, and the alert with the reason can be lost. A
/// connection that waits before it sends anything receives the alert.
pub(super) async fn refused_without_a_word(connection: &ConnectionSettings) -> bool {
    if !connection.address.starts_with("https://") {
        return false;
    }
    let client =
        http_client_builder(connection, Arc::new(SystemResolver), via_vpn).and_then(|builder| {
            builder
                .http1_only()
                .timeout(Duration::from_secs(20))
                .connector_layer(PauseLayer)
                .build()
                .map_err(|error| InstanceError::Other(error.to_string()))
        });
    match client {
        Ok(client) => match client.get(&connection.address).send().await {
            Ok(_) => false,
            Err(error) => is_refusal(&error),
        },
        Err(_) => false,
    }
}

/// How long [`Pause`] waits: longer than the way to a server and back.
const PAUSE: Duration = Duration::from_secs(1);

/// Holds each new connection back for [`PAUSE`] before it is used.
#[derive(Clone)]
struct PauseLayer;

#[derive(Clone)]
struct Pause<S>(S);

impl<S> Layer<S> for PauseLayer {
    type Service = Pause<S>;

    fn layer(&self, connector: S) -> Self::Service {
        Pause(connector)
    }
}

impl<S, R> Service<R> for Pause<S>
where
    S: Service<R>,
    S::Response: Send,
    S::Error: Send,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.0.poll_ready(context)
    }

    fn call(&mut self, request: R) -> Self::Future {
        let connecting = self.0.call(request);
        Box::pin(async move {
            let connected = connecting.await?;
            tokio::time::sleep(PAUSE).await;
            Ok(connected)
        })
    }
}

fn http_client_builder(
    connection: &ConnectionSettings,
    resolver: Arc<dyn Resolve>,
    via_vpn: ViaVpn,
) -> Result<reqwest::ClientBuilder, InstanceError> {
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent())
        .default_headers(proxy_headers(connection)?)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(120));
    if let Some(certificate) = &connection.secrets.client_certificate {
        let identity = certificate.identity().map_err(|_| {
            InstanceError::Other("the Client Certificate cannot be used".to_owned())
        })?;
        builder = builder.identity(identity);
    }
    #[cfg(test)]
    {
        // Besides what the system trusts, as with a private CA the user installed.
        builder = builder.tls_certs_merge([super::mutual_tls::authority().root()]);
    }
    if let Some(url) = Url::parse(&connection.address)
        .ok()
        .filter(|url| url.scheme() == "http")
    {
        // An IP address is never resolved, so it is checked here, and whether a VPN reaches it
        // before each connection: the VPN may be off now and on later.
        let ip: Option<IpAddr> = match url.host() {
            Some(Host::Ipv4(ip)) => Some(ip.into()),
            Some(Host::Ipv6(ip)) => Some(ip.into()),
            _ => None,
        };
        if let Some(ip) = ip {
            let host = url.host_str().unwrap_or_default();
            if !http_allowed(host, &[]) {
                return Err(InstanceError::HttpRefused {
                    host: host.to_owned(),
                });
            }
            builder = builder.connector_layer(FilterLayer::new(VpnOnly { ip, via_vpn }));
        }
        builder = builder
            .no_proxy()
            .dns_resolver(LocalOnlyResolver::new(resolver, via_vpn));
    }
    Ok(builder)
}

fn proxy_headers(connection: &ConnectionSettings) -> Result<HeaderMap, InstanceError> {
    let mut headers = HeaderMap::new();
    for header in &connection.secrets.proxy_headers {
        let (Ok(name), Ok(mut value)) = (
            HeaderName::from_bytes(header.name.as_bytes()),
            HeaderValue::from_str(&header.value),
        ) else {
            return Err(InstanceError::Other(
                "a Proxy Header contains invalid characters".to_owned(),
            ));
        };
        value.set_sensitive(true);
        headers.insert(name, value);
    }
    Ok(headers)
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
    #[serde(skip_serializing_if = "Option::is_none")]
    code_verifier: Option<&'a str>,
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

/// Maps a non-2xx answer with the Instance's error body `{ error, code? }`.
fn map_refusal(refusal: Refusal) -> InstanceError {
    let body: ErrorBody = serde_json::from_str(&refusal.body).unwrap_or_default();
    map_status(refusal.status, body, refusal.retry_after_secs)
}

fn map_status(status: StatusCode, body: ErrorBody, retry_after_secs: Option<u64>) -> InstanceError {
    let ErrorBody { error, code } = body;
    match status {
        // The Instance explains each refusal; a proxy in front of it answers a page or nothing.
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if error.is_none() && code.is_none() => {
            InstanceError::ProxyRefused {
                status: status.as_u16(),
            }
        }
        StatusCode::UNAUTHORIZED => InstanceError::Unauthorized {
            code,
            message: error,
        },
        StatusCode::FORBIDDEN => InstanceError::Forbidden {
            code,
            message: error,
        },
        // The Instance answers this with a 400, but it means what a 401 does.
        StatusCode::BAD_REQUEST if code.as_deref() == Some(EXPIRED_SSO_CODE) => {
            InstanceError::Unauthorized {
                code,
                message: error,
            }
        }
        StatusCode::NOT_FOUND => InstanceError::NotFound,
        StatusCode::CONFLICT if code.as_deref() == Some("not_supported_by_backend") => {
            InstanceError::NotSupported(error.unwrap_or_default())
        }
        // A file the Instance will never take: unsupported type, or larger than its upload limit.
        StatusCode::UNSUPPORTED_MEDIA_TYPE | StatusCode::PAYLOAD_TOO_LARGE => {
            InstanceError::UnsupportedFile {
                reason: error.unwrap_or_else(|| status.to_string()),
            }
        }
        StatusCode::TOO_MANY_REQUESTS => InstanceError::RateLimited { retry_after_secs },
        status if status.is_server_error() => InstanceError::Server {
            status: status.as_u16(),
        },
        status if status.is_redirection() => InstanceError::ProxyRefused {
            status: status.as_u16(),
        },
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

/// Documents per page of `GET /api/documents`, the most the Instance allows.
const PAGE_SIZE: &str = "250";

/// The answer of `GET /api/documents/ids`.
#[derive(Deserialize)]
struct IdsAnswer {
    ids: Vec<i64>,
}

/// The answer of the upload endpoints.
#[derive(Deserialize)]
struct UploadAnswer {
    results: Vec<UploadResult>,
}

fn first_result(answer: UploadAnswer) -> Result<UploadResult, InstanceError> {
    answer.results.into_iter().next().ok_or_else(|| {
        InstanceError::Other("the Instance answered the upload without a result".into())
    })
}

/// How much of a file is read, sent and reported at once.
const UPLOAD_CHUNK: usize = 64 * 1024;

/// The file at `path` as a multipart part named `filename`, streamed from disk with its length.
/// A non-ASCII name is sent as raw UTF-8 in `filename="…"`, which @fastify/busboy (the Instance's
/// multipart parser) decodes as UTF-8. Reports the bytes handed to the connection
/// ([`super::report_sent_bytes`]).
pub(super) async fn file_part(path: &Path, filename: &str) -> Result<Part, InstanceError> {
    let cannot_read = |error: &dyn std::fmt::Display| {
        InstanceError::Other(format!("cannot read {}: {error}", path.display()))
    };
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|error| cannot_read(&error))?;
    let length = file
        .metadata()
        .await
        .map_err(|error| cannot_read(&error))?
        .len();
    let receiver = sent_bytes::receiver();
    let mut sent = 0;
    let content = ReaderStream::with_capacity(file, UPLOAD_CHUNK).inspect_ok(move |chunk| {
        sent += chunk.len() as u64;
        if let Some(receiver) = &receiver {
            receiver(sent);
        }
    });
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    Part::stream_with_length(Body::wrap_stream(content), length)
        .file_name(filename.to_owned())
        .mime_str(mime.essence_str())
        .map_err(|error| cannot_read(&error))
}

#[async_trait]
impl PaperlessAiClient for HttpInstanceClient {
    async fn get_session(&self) -> Result<SessionInfo, InstanceError> {
        let session: SessionInfo = self
            .send_json(self.request(Method::GET, "/api/session")?)
            .await?;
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
            code_verifier: None,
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
            code_verifier: None,
            device_name,
            scopes: APP_SCOPES,
        })
        .await
    }

    async fn sign_in_sso(
        &self,
        code: &str,
        verifier: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError> {
        self.token(&TokenRequest {
            username: None,
            password: None,
            ticket: None,
            code: Some(code),
            code_verifier: Some(verifier),
            device_name,
            scopes: APP_SCOPES,
        })
        .await
    }

    async fn upload_document(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError> {
        // Only the file and the tag of its Watched Folder: the Instance picks the default Library
        // and its AI fills in the metadata.
        let mut form = Form::new();
        if let Some(tag) = tag {
            // Names separated by commas; the Instance creates a missing one.
            form = form.text("tags", tag.to_owned());
        }
        let form = form.part("file", file_part(path, filename).await?);
        let request = self
            .request(Method::POST, "/api/documents/upload")?
            .header("Idempotency-Key", idempotency_key)
            .multipart(form);
        self.upload(request).await
    }

    async fn upload_document_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        // The comment goes first so the Instance has it before the file streams in.
        let form = Form::new()
            .text("comment", comment.to_owned())
            .part("file", file_part(path, filename).await?);
        let request = self
            .request(
                Method::POST,
                &format!("/api/documents/{document_id}/versions"),
            )?
            .multipart(form);
        self.upload(request).await
    }

    async fn sign_out(&self) -> Result<(), InstanceError> {
        self.send(self.request(Method::DELETE, "/api/auth/token")?)
            .await?;
        self.set_api_key(None);
        Ok(())
    }
}

#[async_trait]
impl DocumentList for HttpInstanceClient {
    /// `GET /api/documents?limit=250&count=false`, keyset-paged.
    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError> {
        let mut query: Vec<(&str, &str)> = vec![("limit", PAGE_SIZE), ("count", "false")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        if let Some(modified_from) = modified_from {
            query.push(("modifiedFrom", modified_from));
        }
        self.send_json(self.request(Method::GET, "/api/documents")?.query(&query))
            .await
    }

    /// `GET /api/documents/ids`.
    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError> {
        let answer: IdsAnswer = self
            .send_json(self.request(Method::GET, "/api/documents/ids")?)
            .await?;
        Ok(answer.ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{ArchiveMode, DocumentRow, UploadStatus};
    use serde_json::json;
    use wiremock::matchers::{
        body_json, header, method, path, query_param, query_param_is_missing,
    };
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
        HttpInstanceClient::new(
            &format!("{}/", server.uri()).as_str().into(),
            key.map(str::to_owned),
        )
        .unwrap()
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
        let client =
            HttpInstanceClient::new(&"https://x.example".into(), Some(KEY.into())).unwrap();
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
            Err(InstanceError::ProxyRefused { status: 302 })
        ));
    }

    /// Settings with a Proxy Header, and the server a proxy guards: a request without the header is
    /// answered by the proxy.
    async fn behind_a_proxy() -> (ConnectionSettings, MockServer) {
        let server = MockServer::start().await;
        Mock::given(|request: &wiremock::Request| {
            request
                .headers
                .get("x-proxy-auth")
                .is_none_or(|value| value != PROXY_SECRET)
        })
        .respond_with(ResponseTemplate::new(302).insert_header("location", "https://auth.example"))
        .expect(0)
        .mount(&server)
        .await;
        let mut connection = ConnectionSettings::new(server.uri());
        connection.secrets.proxy_headers = vec![crate::instance::ProxyHeader {
            name: "X-Proxy-Auth".into(),
            value: PROXY_SECRET.into(),
        }];
        (connection, server)
    }

    const PROXY_SECRET: &str = "Basic proxy-secret";

    #[tokio::test]
    async fn every_paperless_ai_request_carries_the_proxy_headers() {
        let (connection, server) = behind_a_proxy().await;
        let answer = |body: serde_json::Value| ResponseTemplate::new(200).set_body_json(body);
        let uploaded = json!({ "results": [
            { "filename": "a.pdf", "status": "stored", "documentId": 7, "documentIds": [7] }
        ] });
        for (verb, route, response) in [
            ("GET", "/api/session", answer(session_body("4.9.0"))),
            (
                "POST",
                "/api/auth/token",
                answer(json!({ "token": KEY, "keyId": 1, "scopes": [],
                    "user": { "id": 3, "username": "anna", "displayName": null, "role": "member", "avatarUrl": null } })),
            ),
            ("DELETE", "/api/auth/token", ResponseTemplate::new(204)),
            ("GET", "/api/documents/ids", answer(json!({ "ids": [] }))),
            ("POST", "/api/documents/upload", answer(uploaded.clone())),
            ("POST", "/api/documents/7/versions", answer(uploaded)),
        ] {
            Mock::given(method(verb))
                .and(path(route))
                .respond_with(response)
                .expect(1)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        std::fs::write(&file, b"%PDF").unwrap();

        let client = HttpInstanceClient::new(&connection, None).unwrap();
        client.get_session().await.unwrap();
        client.sign_in("anna", "pw", "pc", None).await.unwrap();
        client.list_document_ids().await.unwrap();
        client
            .upload_document(&file, "a.pdf", "sha", None)
            .await
            .unwrap();
        client
            .upload_document_version(7, &file, "a.pdf", "c")
            .await
            .unwrap();
        client.sign_out().await.unwrap();
        assert!(!format!("{client:?} {connection:?}").contains(PROXY_SECRET));
        assert!(!format!("{:?}", client.http).contains(PROXY_SECRET));
    }

    #[tokio::test]
    async fn every_paperless_ngx_request_carries_the_proxy_headers() {
        use crate::instance::{ngx::token, InstanceClient, NgxInstanceClient, UploadFile};
        let (connection, server) = behind_a_proxy().await;
        let answer = |body: serde_json::Value| ResponseTemplate::new(200).set_body_json(body);
        for (verb, route, response) in [
            ("POST", "/api/token/", answer(json!({ "token": "tok" }))),
            (
                "GET",
                "/api/ui_settings/",
                answer(json!({ "user": { "id": 1, "username": "anna" } }))
                    .insert_header("X-Api-Version", "10"),
            ),
            ("GET", "/api/documents/", answer(json!({ "results": [] }))),
            (
                "POST",
                "/api/documents/post_document/",
                answer(json!("task-1")),
            ),
            (
                "GET",
                "/api/tasks/",
                answer(json!({ "count": 0, "results": [] })),
            ),
        ] {
            Mock::given(method(verb))
                .and(path(route))
                .respond_with(response)
                .expect(1..)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        std::fs::write(&file, b"%PDF").unwrap();

        let api_token = token::fetch_api_token(&connection, "anna", "pw", None)
            .await
            .unwrap();
        let client = NgxInstanceClient::new(&connection, &api_token).unwrap();
        client.current_user().await.unwrap();
        client.find_document_by_checksum("abc").await.unwrap();
        let upload = UploadFile {
            path: &file,
            filename: "a.pdf",
            sha256: "sha",
            tag: None,
        };
        client.upload(&upload).await.unwrap();
        let tasks = client.upload_tasks().unwrap();
        tasks.upload_outcome("task-1").await.unwrap();
    }

    #[tokio::test]
    async fn a_401_or_403_is_the_instances_only_with_its_error_body() {
        for status in [401, 403] {
            for answer in [
                ResponseTemplate::new(status),
                ResponseTemplate::new(status).set_body_string("<html>Sign in</html>"),
                ResponseTemplate::new(status).set_body_json(json!({ "detail": "no" })),
            ] {
                assert_eq!(
                    token_error(answer).await,
                    InstanceError::ProxyRefused { status }
                );
            }
        }
    }

    #[tokio::test]
    async fn a_proxy_that_refuses_one_file_does_not_stop_the_others() {
        for (session, expected) in [
            (
                ResponseTemplate::new(200).set_body_json(session_body("4.9.0")),
                InstanceError::Forbidden {
                    code: None,
                    message: None,
                },
            ),
            (
                ResponseTemplate::new(403),
                InstanceError::ProxyRefused { status: 403 },
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(path("/api/session"))
                .respond_with(session)
                .mount(&server)
                .await;
            Mock::given(path("/api/documents/upload"))
                .respond_with(ResponseTemplate::new(403).set_body_string("<html>blocked</html>"))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.pdf");
            std::fs::write(&file, b"%PDF").unwrap();
            let result = client(&server, Some(KEY))
                .await
                .upload_document(&file, "a.pdf", "sha", None)
                .await;
            assert_eq!(result, Err(expected));
        }
    }

    #[tokio::test]
    async fn unreachable_instance_is_a_network_error() {
        // A port nothing listens on (wiremock keeps dropped servers running in a pool).
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client =
            HttpInstanceClient::new(&format!("http://127.0.0.1:{port}").as_str().into(), None)
                .unwrap();
        assert!(matches!(
            client.get_session().await,
            Err(InstanceError::Network(_))
        ));
    }

    #[tokio::test]
    async fn plain_http_is_sent_only_while_the_name_is_local() {
        use crate::instance::local_only::test_resolver::FixedResolver;
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.9.0")))
            .mount(&server)
            .await;
        let base_url = format!("http://paperless.example.com:{}", server.address().port());
        let resolver = FixedResolver::new(&["203.0.113.7"]);
        let client = HttpInstanceClient {
            base_url: base_url.clone(),
            api_key: RwLock::new(Some(KEY.to_owned())),
            http: build_http_client_with(&base_url.as_str().into(), resolver.clone(), |_| true)
                .unwrap(),
            connection: "".into(),
        };

        // Away: refused, and nothing is sent.
        assert_eq!(
            client.get_session().await.unwrap_err(),
            InstanceError::HttpRefused {
                host: "paperless.example.com".into()
            }
        );
        // The name does not resolve at all: offline.
        resolver.set(&[]);
        assert!(matches!(
            client.get_session().await,
            Err(InstanceError::Network(_))
        ));
        assert!(server.received_requests().await.unwrap().is_empty());

        // At home again: the same client goes on.
        resolver.set(&["127.0.0.1"]);
        assert!(client.get_session().await.is_ok());
    }

    #[tokio::test]
    async fn plain_http_goes_to_the_local_address_of_a_name_that_is_public_too() {
        use crate::instance::local_only::test_resolver::FixedResolver;
        let server = MockServer::start().await;
        Mock::given(path("/api/session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(session_body("4.9.0")))
            .mount(&server)
            .await;
        let base_url = format!("http://paperless.example.com:{}", server.address().port());
        let client = HttpInstanceClient {
            base_url: base_url.clone(),
            api_key: RwLock::new(Some(KEY.to_owned())),
            http: build_http_client_with(
                &base_url.as_str().into(),
                FixedResolver::new(&["203.0.113.7", "127.0.0.1"]),
                |_| true,
            )
            .unwrap(),
            connection: "".into(),
        };
        assert!(client.get_session().await.is_ok());
    }

    #[tokio::test]
    async fn a_shared_ip_address_is_checked_for_the_vpn_at_each_connection() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CHECKS: AtomicUsize = AtomicUsize::new(0);
        let base_url = "http://100.101.102.103:3000";
        let client = HttpInstanceClient {
            base_url: base_url.to_owned(),
            api_key: RwLock::new(Some(KEY.to_owned())),
            http: build_http_client_with(&base_url.into(), Arc::new(SystemResolver), |_| {
                CHECKS.fetch_add(1, Ordering::SeqCst);
                false
            })
            .unwrap(),
            connection: "".into(),
        };
        for checks in 1..=2 {
            assert_eq!(
                client.get_session().await.unwrap_err(),
                InstanceError::HttpRefused {
                    host: "100.101.102.103".into()
                }
            );
            assert_eq!(CHECKS.load(Ordering::SeqCst), checks);
        }
    }

    #[test]
    fn plain_http_to_a_public_ip_address_gets_no_client() {
        for (url, allowed) in [
            ("http://203.0.113.7:8000", false),
            ("HTTP://[2001:db8::1]", false),
            ("http://192.168.1.5", true),
            ("http://100.101.102.103:3000", true),
            ("http://100.128.0.0", false),
            ("http://[fd00::2]:8000", true),
            ("https://203.0.113.7", true),
        ] {
            assert_eq!(build_http_client(&url.into()).is_ok(), allowed, "{url}");
        }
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

    #[tokio::test]
    async fn sso_sends_the_code_with_its_verifier() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .and(body_json(json!({
                "code": "c-1", "codeVerifier": "v-1", "deviceName": "pc",
                "scopes": ["read", "write", "upload"]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server, None).await;
        let answer = client.sign_in_sso("c-1", "v-1", "pc").await.unwrap();
        assert!(matches!(answer, SignInResult::Token { .. }));
        assert_eq!(client.api_key().as_deref(), Some("pai_new"));
    }

    #[tokio::test]
    async fn an_expired_sso_code_is_told_apart_from_a_bad_request() {
        let error = token_error(ResponseTemplate::new(400).set_body_json(json!({
            "error": "The sign-in has expired or was already used - sign in again",
            "code": "invalid_code"
        })))
        .await;
        assert_eq!(error.code(), Some(EXPIRED_SSO_CODE));
        let error = token_error(
            ResponseTemplate::new(400).set_body_json(json!({ "error": "Invalid input" })),
        )
        .await;
        assert_eq!(error, InstanceError::Other("Invalid input".into()));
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

    /// A file with `content` in a fresh temporary directory, removed on drop.
    struct TempFile {
        dir: std::path::PathBuf,
        path: std::path::PathBuf,
    }

    impl TempFile {
        fn new(name: &str, content: &[u8]) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "paperless-ai-desktop-http-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            TempFile { dir, path }
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    /// Answers `POST path` with `body`, and returns the server and the request it received.
    async fn upload_with(
        answer: ResponseTemplate,
        name: &str,
        content: &[u8],
    ) -> (Result<UploadResult, InstanceError>, Request) {
        upload_tagged(answer, name, content, None).await
    }

    async fn upload_tagged(
        answer: ResponseTemplate,
        name: &str,
        content: &[u8],
        tag: Option<&str>,
    ) -> (Result<UploadResult, InstanceError>, Request) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/documents/upload"))
            .respond_with(answer)
            .expect(1)
            .mount(&server)
            .await;
        let file = TempFile::new(name, content);
        let result = client(&server, Some(KEY))
            .await
            .upload_document(&file.path, name, "sha-of-file", tag)
            .await;
        let request = server.received_requests().await.unwrap().remove(0);
        (result, request)
    }

    fn results(result: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "results": [result] }))
    }

    fn body_text(request: &Request) -> String {
        String::from_utf8_lossy(&request.body).into_owned()
    }

    #[tokio::test]
    async fn upload_sends_only_the_file_with_idempotency_key() {
        let content = b"%PDF-1.7 scanned letter";
        let (result, request) = upload_with(
            results(json!({ "filename": "letter.pdf", "status": "stored", "documentId": 41, "documentIds": [41] })),
            "letter.pdf",
            content,
        )
        .await;

        assert_eq!(
            result.unwrap(),
            UploadResult {
                status: UploadStatus::Stored,
                document_id: Some(41),
                document_ids: vec![41],
                duplicate_copy: None,
                reason: None,
                failure_code: None,
                tag_refused: false,
            }
        );
        assert_eq!(request.headers["idempotency-key"], "sha-of-file");
        assert_eq!(request.headers[API_KEY_HEADER], KEY);
        assert!(request.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("multipart/form-data; boundary="));
        let body = body_text(&request);
        assert_eq!(body.matches("Content-Disposition").count(), 1, "{body}");
        assert!(
            body.contains(r#"name="file"; filename="letter.pdf""#),
            "{body}"
        );
        assert!(body.contains("Content-Type: application/pdf"), "{body}");
        assert!(body.contains("%PDF-1.7 scanned letter"));
    }

    #[tokio::test]
    async fn upload_sends_the_tag_by_its_name() {
        let (result, request) = upload_tagged(
            results(json!({ "filename": "a.pdf", "status": "stored", "documentId": 1 })),
            "a.pdf",
            b"%PDF",
            Some("Paperless Desktop"),
        )
        .await;
        assert!(!result.unwrap().tag_refused);
        let body = body_text(&request);
        assert!(
            body.contains("name=\"tags\"\r\n\r\nPaperless Desktop\r\n"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn upload_streams_a_large_file_unchanged() {
        let content: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
        let (result, request) = upload_with(
            results(json!({ "filename": "big.pdf", "status": "stored", "documentId": 1 })),
            "big.pdf",
            &content,
        )
        .await;
        result.unwrap();
        let start = request
            .body
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap()
            + 4;
        assert_eq!(&request.body[start..start + content.len()], &content[..]);
    }

    #[tokio::test]
    async fn upload_reports_the_bytes_of_the_file_while_they_are_sent() {
        let reports = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let receiver = reports.clone();
        let content = vec![7; 300_000];
        let (result, request) = crate::instance::report_sent_bytes(
            std::sync::Arc::new(move |sent| receiver.lock().unwrap().push(sent)),
            upload_with(
                results(json!({ "filename": "big.pdf", "status": "stored", "documentId": 1 })),
                "big.pdf",
                &content,
            ),
        )
        .await;
        result.unwrap();
        assert!(body_text(&request).contains("Content-Type: application/pdf"));
        let reports = reports.lock().unwrap();
        assert!(reports.len() > 1, "{reports:?}");
        assert!(reports.is_sorted(), "{reports:?}");
        assert_eq!(reports.last(), Some(&300_000));
    }

    #[tokio::test]
    async fn upload_keeps_a_non_ascii_file_name() {
        let (result, request) = upload_with(
            results(json!({ "filename": "Kündigung.pdf", "status": "stored", "documentId": 2 })),
            "Kündigung.pdf",
            b"x",
        )
        .await;
        result.unwrap();
        let body = body_text(&request);
        assert!(body.contains(r#"filename="Kündigung.pdf""#), "{body}");
    }

    #[tokio::test]
    async fn upload_answers_duplicate() {
        let (result, _) = upload_with(
            results(json!({ "filename": "a.pdf", "status": "duplicate", "documentId": 7 })),
            "a.pdf",
            b"x",
        )
        .await;
        let result = result.unwrap();
        assert_eq!(result.status, UploadStatus::Duplicate);
        assert_eq!(result.document_id, Some(7));
    }

    #[tokio::test]
    async fn upload_refuses_a_forwarded_answer() {
        // Only a Paperless-AI that hands uploads to Paperless-ngx answers `forwarded`; never counted.
        let (result, _) = upload_with(
            results(json!({ "filename": "a.pdf", "status": "forwarded", "taskId": "9f1c-task" })),
            "a.pdf",
            b"x",
        )
        .await;
        assert!(result.is_err(), "{result:?}");
    }

    #[tokio::test]
    async fn upload_answers_failed_with_reason() {
        let (result, _) = upload_with(
            results(
                json!({ "filename": "a.pdf", "status": "failed", "reason": "The PDF is damaged" }),
            ),
            "a.pdf",
            b"x",
        )
        .await;
        let result = result.unwrap();
        assert_eq!(result.status, UploadStatus::Failed);
        assert_eq!(result.reason.as_deref(), Some("The PDF is damaged"));
    }

    #[tokio::test]
    async fn unsupported_or_too_large_file_carries_the_server_text() {
        let (result, _) = upload_with(
            ResponseTemplate::new(415)
                .set_body_json(json!({ "error": "This file type is not supported: .exe" })),
            "tool.exe",
            b"MZ",
        )
        .await;
        assert_eq!(
            result,
            Err(InstanceError::UnsupportedFile {
                reason: "This file type is not supported: .exe".into()
            })
        );

        let (result, _) = upload_with(
            ResponseTemplate::new(413)
                .set_body_json(json!({ "error": "The file \"a.pdf\" is larger than 100 MB" })),
            "a.pdf",
            b"x",
        )
        .await;
        assert_eq!(
            result,
            Err(InstanceError::UnsupportedFile {
                reason: "The file \"a.pdf\" is larger than 100 MB".into()
            })
        );
    }

    #[tokio::test]
    async fn upload_without_results_is_other() {
        let (result, _) = upload_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [] })),
            "a.pdf",
            b"x",
        )
        .await;
        assert!(matches!(result, Err(InstanceError::Other(_))));
    }

    #[tokio::test]
    async fn missing_local_file_sends_nothing() {
        let server = MockServer::start().await;
        let result = client(&server, Some(KEY))
            .await
            .upload_document(Path::new("does/not/exist.pdf"), "exist.pdf", "k", None)
            .await;
        assert!(matches!(result, Err(InstanceError::Other(_))));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn upload_version_sends_comment_and_file() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/documents/41/versions"))
            .and(header("x-api-key", KEY))
            .respond_with(results(
                json!({ "filename": "letter.pdf", "status": "stored", "documentId": 41 }),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let file = TempFile::new("letter.pdf", b"version two");

        let result = client(&server, Some(KEY))
            .await
            .upload_document_version(
                41,
                &file.path,
                "letter.pdf",
                "Updated by Paperless-AI Desktop",
            )
            .await
            .unwrap();
        assert_eq!(result.status, UploadStatus::Stored);
        assert_eq!(result.document_id, Some(41));

        let request = server.received_requests().await.unwrap().remove(0);
        assert!(!request.headers.contains_key("idempotency-key"));
        let body = body_text(&request);
        assert_eq!(body.matches("Content-Disposition").count(), 2, "{body}");
        assert!(
            body.contains("name=\"comment\"\r\n\r\nUpdated by Paperless-AI Desktop\r\n"),
            "{body}"
        );
        assert!(
            body.contains(r#"name="file"; filename="letter.pdf""#),
            "{body}"
        );
        assert!(body.contains("version two"));
    }

    #[tokio::test]
    async fn upload_version_of_a_deleted_document_is_not_found() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/documents/41/versions"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "error": "Not found" })))
            .mount(&server)
            .await;
        let file = TempFile::new("letter.pdf", b"v2");

        let result = client(&server, Some(KEY))
            .await
            .upload_document_version(41, &file.path, "letter.pdf", "c")
            .await;
        assert_eq!(result, Err(InstanceError::NotFound));
    }

    fn page(ids: std::ops::RangeInclusive<i64>, next: Option<&str>) -> ResponseTemplate {
        let results: Vec<_> = ids
            .map(|id| {
                json!({
                    "id": id, "title": format!("Document {id}"), "sha256": format!("sha-{id}"),
                    "original_sha256": format!("orig-{id}"), "archive_sha256": null,
                    "modified": "2026-12-01T10:00:00.000Z"
                })
            })
            .collect();
        ResponseTemplate::new(200)
            .set_body_json(json!({ "count": null, "results": results, "nextCursor": next }))
    }

    #[tokio::test]
    async fn list_documents_pages_through_three_pages() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/documents"))
            .and(query_param("limit", "250"))
            .and(query_param("count", "false"))
            .and(query_param_is_missing("cursor"))
            .and(query_param_is_missing("modifiedFrom"))
            .and(header("x-api-key", KEY))
            .respond_with(page(1..=250, Some("c-250")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/documents"))
            .and(query_param("cursor", "c-250"))
            .respond_with(page(251..=500, Some("c-500")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/documents"))
            .and(query_param("cursor", "c-500"))
            .respond_with(page(501..=620, None))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server, Some(KEY)).await;
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = client
                .list_documents(cursor.as_deref(), None)
                .await
                .unwrap();
            rows.extend(page.results);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(rows.len(), 620);
        assert_eq!(
            rows[0],
            DocumentRow {
                id: 1,
                sha256: Some("sha-1".into()),
                original_sha256: Some("orig-1".into()),
                modified: "2026-12-01T10:00:00.000Z".into()
            }
        );
        assert_eq!(rows.last().unwrap().id, 620);
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn list_documents_sends_modified_from() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/documents"))
            .and(query_param("modifiedFrom", "2026-12-01T10:00:00.000+01:00"))
            .and(query_param("cursor", "c-1"))
            .respond_with(page(7..=7, None))
            .expect(1)
            .mount(&server)
            .await;

        let page = client(&server, Some(KEY))
            .await
            .list_documents(Some("c-1"), Some("2026-12-01T10:00:00.000+01:00"))
            .await
            .unwrap();
        assert_eq!(page.results.len(), 1);
        assert_eq!(page.next_cursor, None);
        // `+` must be percent-encoded, or the server would read it as a space.
        let request = server.received_requests().await.unwrap().remove(0);
        assert!(
            request.url.query().unwrap().contains("%2B01%3A00"),
            "{}",
            request.url
        );
    }

    #[tokio::test]
    async fn list_documents_reads_null_checksums() {
        let server = MockServer::start().await;
        Mock::given(path("/api/documents"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "results": [{ "id": 3, "sha256": null, "original_sha256": null, "modified": "2026-12-01T10:00:00.000Z" }],
                "nextCursor": null
            })))
            .mount(&server)
            .await;
        let page = client(&server, Some(KEY))
            .await
            .list_documents(None, None)
            .await
            .unwrap();
        assert_eq!(page.results[0].sha256, None);
        assert_eq!(page.results[0].original_sha256, None);
    }

    #[tokio::test]
    async fn list_document_ids_reads_the_ids() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/documents/ids"))
            .and(header("x-api-key", KEY))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ids": [1, 2, 5, 9] })))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            client(&server, Some(KEY))
                .await
                .list_document_ids()
                .await
                .unwrap(),
            vec![1, 2, 5, 9]
        );
    }

    #[tokio::test]
    async fn list_document_ids_with_a_revoked_key_is_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(path("/api/documents/ids"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({ "error": "Invalid API key" })),
            )
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server, Some(KEY)).await.list_document_ids().await,
            Err(InstanceError::Unauthorized { .. })
        ));
    }
}
