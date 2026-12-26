//! The reqwest client for a Paperless-ngx Instance's own REST API (ADR-0004).
//!
//! - The API Token goes in `Authorization: Token <token>`, marked sensitive so it never shows in
//!   `Debug` output. The log gets the method, path and status of each request (debug), never
//!   headers, query strings or bodies.
//! - Same reqwest setup as the Paperless-AI client: rustls with the platform verifier, no
//!   redirects, `User-Agent: Paperless-AI-Desktop/<version>`.
//! - API version: the first request reads the server's highest API version (`X-Api-Version`) and
//!   its own version (`X-Version`). Paperless-ngx sends both only to an authenticated request.
//!   Every later request asks for `Accept: application/json; version=<min(server, 10)>`. Below
//!   API 9 (Paperless-ngx 2.16) the client refuses with [`InstanceError::NgxVersionTooOld`].
//!   [`InstanceClient::refresh_capabilities`] asks again, so a server upgraded while the app runs
//!   (2.x to 3.x) is noticed at the next Synchronization run.
//! - Uploads and their outcome: [`tasks`]; the tag of an upload: [`tags`]. Checksum lookup, the Document list and Document
//!   Versions: [`documents`].
//! - [`Capabilities`] follow the API version: Document Versions and SHA-256 from API 10, MD5 on
//!   API 9; never Libraries. Before the first request they follow the version given to
//!   [`NgxInstanceClient::with_api_version`] (the one stored at the last connect), else API 9.
//! - A password sign-in fetches the API Token first: [`token`].
//! - The signed-in user comes from `GET /api/ui_settings/` → `user` (id, username, first and last
//!   name): `/api/profile/` names no user id.

pub mod detect;
mod documents;
pub mod headless;
mod tags;
mod tasks;
pub mod token;

use super::connection::ConnectionSettings;
use super::http::build_http_client;
use super::transport::{self, Refusal};
use super::{
    Capabilities, DocumentList, DocumentPage, InstanceClient, InstanceError, PaperlessNgxClient,
    UploadFile, UploadResult, UploadTasks,
};
use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::path::Path;
use std::sync::RwLock;

/// The oldest API version the client works with: Paperless-ngx 2.16.
pub const MIN_API_VERSION: u32 = 9;

/// The newest API version the client knows: Paperless-ngx 3.0. A newer server is asked for this.
pub const MAX_API_VERSION: u32 = 10;

/// The server's highest API version, as Paperless-ngx names it in every authenticated answer.
const API_VERSION_HEADER: &str = "x-api-version";

/// The Paperless-ngx version, e.g. `2.16.3`.
const SERVER_VERSION_HEADER: &str = "x-version";

/// The path of the first request, which also reads the API version.
const UI_SETTINGS_PATH: &str = "/api/ui_settings/";

/// What the client agreed on with the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NgxServer {
    /// The API version every request asks for: the server's highest, at most [`MAX_API_VERSION`].
    pub api_version: u32,
    /// The server's highest API version (`X-Api-Version`).
    pub server_api_version: u32,
    /// The Paperless-ngx version (`X-Version`), when the server sent it.
    pub version: Option<String>,
}

/// The user the API Token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NgxUser {
    pub id: i64,
    pub username: String,
    /// First and last name, when the user has either; otherwise `None`.
    pub display_name: Option<String>,
}

pub struct NgxInstanceClient {
    base_url: String,
    /// The host name of `base_url`, for the `PAPERLESS_ALLOWED_HOSTS` hint.
    host: String,
    authorization: HeaderValue,
    http: reqwest::Client,
    connection: ConnectionSettings,
    /// What the last negotiation agreed on; `None` before the first request.
    server: RwLock<Option<NgxServer>>,
    /// Lets one negotiation run at a time, so parallel first requests ask the server once.
    negotiating: tokio::sync::Mutex<()>,
    /// Lets one upload at a time create a missing tag.
    creating_tag: tokio::sync::Mutex<()>,
    /// The API version agreed on at an earlier connect, used until this client has asked.
    known_api_version: Option<u32>,
}

impl std::fmt::Debug for NgxInstanceClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NgxInstanceClient")
            .field("base_url", &self.base_url)
            .field("api_token", &"<redacted>")
            .field("server", &self.agreed())
            .finish()
    }
}

impl NgxInstanceClient {
    /// A client for the Paperless-ngx server `connection` leads to,
    /// authenticated with `api_token`. Makes no request yet.
    pub fn new(connection: &ConnectionSettings, api_token: &str) -> Result<Self, InstanceError> {
        let base_url = connection.address.trim_end_matches('/').to_owned();
        let host = url::Url::parse(&base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .ok_or_else(|| InstanceError::Other(format!("not an address: {base_url}")))?;
        let mut authorization = HeaderValue::from_str(&format!("Token {}", api_token.trim()))
            .map_err(|_| {
                InstanceError::Other("the API Token contains invalid characters".to_owned())
            })?;
        authorization.set_sensitive(true);
        Ok(NgxInstanceClient {
            http: build_http_client(connection)?,
            connection: connection.clone(),
            base_url,
            host,
            authorization,
            server: RwLock::new(None),
            negotiating: tokio::sync::Mutex::new(()),
            creating_tag: tokio::sync::Mutex::new(()),
            known_api_version: None,
        })
    }

    /// Starts from the API version agreed on at an earlier connect, so [`InstanceClient::capabilities`]
    /// is right before this client has made a request. The server's answer replaces it.
    pub fn with_api_version(mut self, api_version: u32) -> Self {
        self.known_api_version = Some(api_version);
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The API version agreed on, once a request has been made.
    pub fn api_version(&self) -> Option<u32> {
        self.agreed().map(|server| server.api_version)
    }

    /// Asks the server for its API version (once; later calls answer from memory) and checks it.
    pub async fn connect(&self) -> Result<NgxServer, InstanceError> {
        if let Some(server) = self.agreed() {
            return Ok(server);
        }
        let _negotiating = self.negotiating.lock().await;
        // Another request may have agreed while this one waited.
        if let Some(server) = self.agreed() {
            return Ok(server);
        }
        self.negotiate_and_keep().await
    }

    /// Asks the server for its API version again, even when one was agreed on: the server may have
    /// been upgraded since. Requests made after this use the new version. On failure the earlier
    /// agreement stays.
    pub async fn reconnect(&self) -> Result<NgxServer, InstanceError> {
        let _negotiating = self.negotiating.lock().await;
        self.negotiate_and_keep().await
    }

    /// Call only while holding `negotiating`.
    async fn negotiate_and_keep(&self) -> Result<NgxServer, InstanceError> {
        let server = self.negotiate().await?;
        if let Some(previous) = self.agreed().filter(|previous| *previous != server) {
            log::info!(
                "Paperless-ngx changed: API {} -> {} ({:?} -> {:?})",
                previous.api_version,
                server.api_version,
                previous.version,
                server.version
            );
        }
        *self
            .server
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(server.clone());
        Ok(server)
    }

    fn agreed(&self) -> Option<NgxServer> {
        self.server
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The user the API Token belongs to.
    pub async fn current_user(&self) -> Result<NgxUser, InstanceError> {
        let answer: UiSettingsAnswer = self
            .send_json(self.request(Method::GET, UI_SETTINGS_PATH).await?)
            .await?;
        Ok(answer.user.into())
    }

    /// A request to `path` with the API Token and the agreed API version.
    pub(crate) async fn request(
        &self,
        method: Method,
        path: &str,
    ) -> Result<RequestBuilder, InstanceError> {
        let server = self.connect().await?;
        let accept =
            HeaderValue::from_str(&format!("application/json; version={}", server.api_version))
                .expect("an API version is a number");
        Ok(self.unversioned(method, path).header(ACCEPT, accept))
    }

    fn unversioned(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base_url))
            .header(AUTHORIZATION, self.authorization.clone())
    }

    async fn negotiate(&self) -> Result<NgxServer, InstanceError> {
        // Without a version the server answers in its default one; only the headers matter here.
        let request = self
            .unversioned(Method::GET, UI_SETTINGS_PATH)
            .header(ACCEPT, "application/json");
        let response = self.send(request).await?;
        server_from_headers(response.headers())
    }

    /// Sends `request` and decodes a JSON answer, or maps the failure.
    pub(crate) async fn send_json<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, InstanceError> {
        transport::send_json(
            request,
            &self.connection,
            |refusal| self.map_refusal(refusal),
            "Paperless-ngx",
        )
        .await
    }

    /// [`Self::send_json`] for a request that changes something. A firewall may refuse just this one,
    /// which must not hold up the others, so after a 403 of a proxy a small request tells whether it
    /// lets anything through.
    pub(crate) async fn send_change<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, InstanceError> {
        match self.send_json(request).await {
            Err(InstanceError::ProxyRefused { status: 403 }) => {
                self.negotiate().await?;
                Err(InstanceError::Forbidden {
                    code: None,
                    message: None,
                })
            }
            answer => answer,
        }
    }

    /// Sends `request` and returns the response if its status is 2xx.
    pub(crate) async fn send(&self, request: RequestBuilder) -> Result<Response, InstanceError> {
        transport::send(request, &self.connection, |refusal| {
            self.map_refusal(refusal)
        })
        .await
    }

    fn map_refusal(&self, refusal: Refusal) -> InstanceError {
        map_status(
            refusal.status,
            &refusal.body,
            refusal.retry_after_secs,
            &self.host,
        )
    }
}

/// The agreed version from the headers of an authenticated answer.
fn server_from_headers(headers: &HeaderMap) -> Result<NgxServer, InstanceError> {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let version = header(SERVER_VERSION_HEADER);
    let server_api_version = header(API_VERSION_HEADER)
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| {
            InstanceError::Other("the server did not report a Paperless-ngx API version".to_owned())
        })?;
    if server_api_version < MIN_API_VERSION {
        return Err(InstanceError::NgxVersionTooOld {
            api_version: server_api_version,
            version,
        });
    }
    Ok(NgxServer {
        api_version: server_api_version.min(MAX_API_VERSION),
        server_api_version,
        version,
    })
}

/// Django REST framework's error body: `{"detail": "..."}`.
#[derive(Deserialize)]
struct DetailBody {
    detail: Option<String>,
}

fn map_status(
    status: StatusCode,
    body: &str,
    retry_after_secs: Option<u64>,
    host: &str,
) -> InstanceError {
    let detail = serde_json::from_str::<DetailBody>(body)
        .ok()
        .and_then(|body| body.detail);
    match status {
        // Django REST framework explains each refusal; a proxy answers a page or nothing.
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if detail.is_none() => {
            InstanceError::ProxyRefused {
                status: status.as_u16(),
            }
        }
        StatusCode::BAD_REQUEST if is_host_refusal(body) => InstanceError::HostNotAllowed {
            host: host.to_owned(),
        },
        StatusCode::UNAUTHORIZED => InstanceError::Unauthorized {
            code: None,
            message: detail,
        },
        StatusCode::FORBIDDEN => InstanceError::Forbidden {
            code: None,
            message: detail,
        },
        StatusCode::NOT_FOUND => InstanceError::NotFound,
        // `post_document/` refuses a file it will never consume: `{"document": ["File type … not
        // supported"]}`. Too large for the server is just as final.
        StatusCode::BAD_REQUEST if field_errors(body, "document").is_some() => {
            InstanceError::UnsupportedFile {
                reason: field_errors(body, "document").unwrap_or_default(),
            }
        }
        // `{"tags": ["Invalid pk \"7\" - object does not exist."]}`
        StatusCode::BAD_REQUEST if field_errors(body, "tags").is_some() => {
            InstanceError::UnknownTag
        }
        StatusCode::PAYLOAD_TOO_LARGE => InstanceError::UnsupportedFile {
            reason: status.to_string(),
        },
        StatusCode::TOO_MANY_REQUESTS => InstanceError::RateLimited { retry_after_secs },
        StatusCode::NOT_ACCEPTABLE => InstanceError::Other(format!(
            "Paperless-ngx does not offer the requested API version{}",
            detail
                .map(|detail| format!(": {detail}"))
                .unwrap_or_default()
        )),
        status if status.is_server_error() => InstanceError::Server {
            status: status.as_u16(),
        },
        status if status.is_redirection() => InstanceError::ProxyRefused {
            status: status.as_u16(),
        },
        status => InstanceError::Other(detail.unwrap_or_else(|| status.to_string())),
    }
}

/// The errors of `field` in a Django REST framework 400, joined.
fn field_errors(body: &str, field: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let messages: Vec<&str> = value
        .get(field)?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    (!messages.is_empty()).then(|| messages.join(" "))
}

/// Whether a 400 comes from Django's host check rather than from the API. With `DEBUG` on, Django
/// names `HTTP_HOST` and `ALLOWED_HOSTS`; in production it answers only its plain "Bad Request
/// (400)" page, while the API's own 400s are JSON.
pub(super) fn is_host_refusal(body: &str) -> bool {
    if body.contains("HTTP_HOST") || body.contains("ALLOWED_HOSTS") {
        return true;
    }
    serde_json::from_str::<serde_json::Value>(body).is_err() && body.contains("Bad Request (400)")
}

/// `GET /api/ui_settings/`, only the part the client reads.
#[derive(Deserialize)]
struct UiSettingsAnswer {
    user: UiSettingsUser,
}

#[derive(Deserialize)]
struct UiSettingsUser {
    id: i64,
    username: String,
    #[serde(default)]
    first_name: Option<String>,
    #[serde(default)]
    last_name: Option<String>,
}

impl From<UiSettingsUser> for NgxUser {
    fn from(user: UiSettingsUser) -> Self {
        let name = [user.first_name, user.last_name]
            .into_iter()
            .flatten()
            .map(|part| part.trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        NgxUser {
            id: user.id,
            username: user.username,
            display_name: (!name.is_empty()).then_some(name),
        }
    }
}

#[async_trait]
impl PaperlessNgxClient for NgxInstanceClient {
    async fn connect(&self) -> Result<NgxServer, InstanceError> {
        NgxInstanceClient::connect(self).await
    }

    async fn current_user(&self) -> Result<NgxUser, InstanceError> {
        NgxInstanceClient::current_user(self).await
    }
}

#[async_trait]
impl InstanceClient for NgxInstanceClient {
    fn capabilities(&self) -> Capabilities {
        let api_version = self
            .api_version()
            .or(self.known_api_version)
            .unwrap_or(MIN_API_VERSION);
        Capabilities::paperless_ngx(api_version)
    }

    /// Negotiates the API version again (one request), so a server upgraded since the last ask
    /// gets the checksum kind and Document Versions of its new version.
    async fn refresh_capabilities(&self) -> Result<Capabilities, InstanceError> {
        self.reconnect().await?;
        Ok(self.capabilities())
    }

    /// `post_document/`, which answers a task. Paperless-ngx has no `Idempotency-Key`: an upload
    /// whose answer was lost is found again by its checksum (see `sync::process`).
    async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError> {
        let Some(name) = file.tag else {
            return self.post_document(file.path, file.filename, None).await;
        };
        // A tag deleted between the lookup and the upload is looked up, and so created, again.
        for _ in 0..2 {
            let tag = self
                .tag_id(name)
                .await
                .map_err(|error| InstanceError::NotSent(Box::new(error)))?;
            let Some(tag) = tag else { break };
            match self
                .post_document(file.path, file.filename, Some(tag))
                .await
            {
                Err(InstanceError::UnknownTag) => {
                    log::warn!("tag {tag} was deleted before the upload");
                }
                answer => return answer,
            }
        }
        let result = self.post_document(file.path, file.filename, None).await?;
        Ok(UploadResult {
            tag_refused: true,
            ..result
        })
    }

    /// `comment` becomes the `version_label`.
    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.post_version(document_id, path, filename, comment)
            .await
    }

    fn upload_tasks(&self) -> Option<&dyn UploadTasks> {
        Some(self)
    }

    async fn find_document_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<i64>, InstanceError> {
        self.document_by_checksum(checksum).await
    }
}

#[async_trait]
impl DocumentList for NgxInstanceClient {
    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError> {
        self.document_page(cursor, modified_from).await
    }

    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError> {
        self.document_ids().await
    }
}

#[async_trait]
impl UploadTasks for NgxInstanceClient {
    async fn upload_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError> {
        self.task_outcome(task_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef01234567";

    /// A Paperless-ngx server reporting API `api` and version `version` on every authenticated
    /// answer, with `user` as the `ui_settings` user.
    async fn server(api: &str, version: &str, user: serde_json::Value) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(UI_SETTINGS_PATH))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("X-Api-Version", api)
                    .insert_header("X-Version", version)
                    .set_body_json(json!({
                        "user": user,
                        "settings": {"version": version, "app_title": null},
                        "permissions": ["view_document", "add_document"]
                    })),
            )
            .mount(&server)
            .await;
        server
    }

    fn anna() -> serde_json::Value {
        json!({"id": 3, "username": "anna", "is_staff": false, "is_superuser": false,
               "groups": [1], "first_name": "Anna", "last_name": "Schmidt"})
    }

    fn client(server: &MockServer) -> NgxInstanceClient {
        NgxInstanceClient::new(&format!("{}/", server.uri()).as_str().into(), TOKEN).unwrap()
    }

    fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
        request
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
    }

    async fn requests(server: &MockServer) -> Vec<Request> {
        server.received_requests().await.unwrap()
    }

    #[tokio::test]
    async fn api_9_server_is_asked_for_version_9() {
        let server = server("9", "2.16.3", anna()).await;
        let client = client(&server);
        assert_eq!(client.api_version(), None);

        let user = client.current_user().await.unwrap();

        assert_eq!(
            user,
            NgxUser {
                id: 3,
                username: "anna".into(),
                display_name: Some("Anna Schmidt".into())
            }
        );
        assert_eq!(
            client.connect().await.unwrap(),
            NgxServer {
                api_version: 9,
                server_api_version: 9,
                version: Some("2.16.3".into())
            }
        );
        assert_eq!(client.api_version(), Some(9));
        let requests = requests(&server).await;
        assert_eq!(requests.len(), 2, "one probe, then the versioned request");
        assert_eq!(header(&requests[0], "accept"), Some("application/json"));
        assert_eq!(
            header(&requests[1], "accept"),
            Some("application/json; version=9")
        );
    }

    #[tokio::test]
    async fn api_10_server_is_asked_for_version_10() {
        let server = server("10", "3.0.1", anna()).await;
        let client = client(&server);
        client.current_user().await.unwrap();
        client.current_user().await.unwrap();
        assert_eq!(client.api_version(), Some(10));
        let requests = requests(&server).await;
        assert_eq!(requests.len(), 3, "the version is read only once");
        assert!(requests[1..]
            .iter()
            .all(|request| header(request, "accept") == Some("application/json; version=10")));
    }

    #[tokio::test]
    async fn a_newer_server_is_asked_for_the_newest_known_version() {
        let server = server("12", "3.9.0", anna()).await;
        let client = client(&server);
        let agreed = client.connect().await.unwrap();
        assert_eq!(agreed.api_version, MAX_API_VERSION);
        assert_eq!(agreed.server_api_version, 12);
    }

    #[tokio::test]
    async fn every_request_sends_the_token_and_the_user_agent() {
        let server = server("10", "3.0.1", anna()).await;
        client(&server).current_user().await.unwrap();
        for request in requests(&server).await {
            assert_eq!(
                header(&request, "authorization"),
                Some(format!("Token {TOKEN}").as_str())
            );
            assert_eq!(
                header(&request, "user-agent"),
                Some(format!("Paperless-AI-Desktop/{}", env!("CARGO_PKG_VERSION")).as_str())
            );
        }
    }

    #[tokio::test]
    async fn below_api_9_is_too_old() {
        let server = server("8", "2.15.3", anna()).await;
        let client = client(&server);
        let error = client.current_user().await.unwrap_err();
        assert_eq!(
            error,
            InstanceError::NgxVersionTooOld {
                api_version: 8,
                version: Some("2.15.3".into())
            }
        );
        assert!(error.to_string().contains("2.16 or newer"), "{error}");
        assert_eq!(requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn an_answer_without_api_version_is_not_paperless_ngx() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"user": {}})))
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server).connect().await,
            Err(InstanceError::Other(message)) if message.contains("API version")
        ));
    }

    #[tokio::test]
    async fn user_without_a_name_has_no_display_name() {
        let server = server(
            "9",
            "2.16.0",
            json!({"id": 7, "username": "scanner", "is_staff": false, "is_superuser": false,
                   "groups": []}),
        )
        .await;
        let user = client(&server).current_user().await.unwrap();
        assert_eq!(user.id, 7);
        assert_eq!(user.display_name, None);
    }

    /// A server answering every request with `response`.
    async fn answering(response: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn statuses_map_to_errors() {
        let cases = [
            (
                ResponseTemplate::new(401).set_body_json(json!({"detail": "Invalid token."})),
                InstanceError::Unauthorized {
                    code: None,
                    message: Some("Invalid token.".into()),
                },
            ),
            (
                ResponseTemplate::new(403).set_body_json(
                    json!({"detail": "You do not have permission to perform this action."}),
                ),
                InstanceError::Forbidden {
                    code: None,
                    message: Some("You do not have permission to perform this action.".into()),
                },
            ),
            (ResponseTemplate::new(404), InstanceError::NotFound),
            (
                ResponseTemplate::new(502),
                InstanceError::Server { status: 502 },
            ),
            (
                ResponseTemplate::new(429).insert_header("Retry-After", "30"),
                InstanceError::RateLimited {
                    retry_after_secs: Some(30),
                },
            ),
        ];
        for (response, expected) in cases {
            let server = answering(response).await;
            assert_eq!(client(&server).current_user().await, Err(expected));
        }
    }

    #[tokio::test]
    async fn a_regenerated_token_is_unauthorized() {
        // A token regenerated in My Profile: Django REST framework answers 401 with
        // `WWW-Authenticate: Token` to every request, the checksum lookup included.
        let server = answering(
            ResponseTemplate::new(401)
                .insert_header("WWW-Authenticate", "Token")
                .set_body_json(json!({ "detail": "Invalid token." })),
        )
        .await;
        assert_eq!(
            client(&server).find_document_by_checksum("abc").await,
            Err(InstanceError::Unauthorized {
                code: None,
                message: Some("Invalid token.".into()),
            })
        );
    }

    #[tokio::test]
    async fn django_host_check_gives_the_allowed_hosts_hint() {
        let production = ResponseTemplate::new(400)
            .insert_header("Content-Type", "text/html")
            .set_body_string("<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>Bad Request (400)</title>\n</head>\n<body>\n  <h1>Bad Request (400)</h1><p></p>\n</body>\n</html>\n");
        let debug = ResponseTemplate::new(400).set_body_string(
            "Invalid HTTP_HOST header: 'paperless.home'. You may need to add 'paperless.home' to ALLOWED_HOSTS.",
        );
        for response in [production, debug] {
            let server = answering(response).await;
            let error = client(&server).connect().await.unwrap_err();
            assert_eq!(
                error,
                InstanceError::HostNotAllowed {
                    host: "127.0.0.1".into()
                }
            );
            assert!(error.to_string().contains("PAPERLESS_ALLOWED_HOSTS"));
        }
    }

    #[tokio::test]
    async fn an_api_400_is_not_a_host_refusal() {
        let server =
            answering(ResponseTemplate::new(400).set_body_json(json!({"detail": "Invalid page."})))
                .await;
        assert_eq!(
            client(&server).connect().await,
            Err(InstanceError::Other("Invalid page.".into()))
        );
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_network_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let client =
            NgxInstanceClient::new(&format!("http://127.0.0.1:{port}").as_str().into(), TOKEN)
                .unwrap();
        let error = client.connect().await.unwrap_err();
        assert!(matches!(error, InstanceError::Network(_)), "{error:?}");
        assert!(error.is_transient());
        // A failed probe is tried again with the next request.
        assert_eq!(client.api_version(), None);
    }

    #[tokio::test]
    async fn a_proxy_that_refuses_one_file_does_not_stop_the_others() {
        let settings = || {
            ResponseTemplate::new(200)
                .insert_header("X-Api-Version", "10")
                .set_body_json(json!({ "user": { "id": 1, "username": "anna" } }))
        };
        for (later, expected) in [
            (
                settings(),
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
            Mock::given(path(UI_SETTINGS_PATH))
                .respond_with(settings())
                .up_to_n_times(1)
                .mount(&server)
                .await;
            Mock::given(path(UI_SETTINGS_PATH))
                .respond_with(later)
                .mount(&server)
                .await;
            Mock::given(path("/api/documents/post_document/"))
                .respond_with(ResponseTemplate::new(403).set_body_string("<html>blocked</html>"))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.pdf");
            std::fs::write(&file, b"%PDF").unwrap();
            let upload = UploadFile {
                path: &file,
                filename: "a.pdf",
                sha256: "sha",
                tag: None,
            };
            assert_eq!(client(&server).upload(&upload).await, Err(expected));
        }
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let server = answering(
            ResponseTemplate::new(302).insert_header("Location", "https://elsewhere.example/"),
        )
        .await;
        assert!(matches!(
            client(&server).connect().await,
            Err(InstanceError::ProxyRefused { status: 302 })
        ));
    }

    #[test]
    fn debug_output_hides_the_token() {
        let client = NgxInstanceClient::new(&"https://paperless.example".into(), TOKEN).unwrap();
        let debug = format!("{client:?}");
        assert!(!debug.contains(TOKEN), "{debug}");
        assert!(client.authorization.is_sensitive());
    }

    #[test]
    fn an_address_without_a_host_is_refused() {
        assert!(NgxInstanceClient::new(&"not a url".into(), TOKEN).is_err());
    }
}
