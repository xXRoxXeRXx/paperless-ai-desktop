//! Looking up Documents by checksum and uploading Document Versions on Paperless-ngx.
//!
//! - `GET /api/documents/?checksum__iexact=<hash>&fields=id&ordering=id&page_size=1`: the list holds
//!   only root Documents, and `checksum` is the checksum of a Document's first upload (MD5 on 2.x,
//!   SHA-256 on 3.x). A newer Document Version is not found this way.
//! - `POST /api/documents/<id>/update_version/` (3.0+, API 10): multipart `document` and
//!   `version_label` (at most 64 characters). It answers a task id like `post_document/`, so the
//!   outcome comes from [`super::tasks`].

use super::tasks::pending;
use super::NgxInstanceClient;
use crate::instance::http::file_part;
use crate::instance::{InstanceError, UploadResult};
use reqwest::multipart::Form;
use reqwest::Method;
use serde::Deserialize;
use std::path::Path;

/// Paperless-ngx's limit for `version_label`.
const VERSION_LABEL_MAX_CHARS: usize = 64;

impl NgxInstanceClient {
    /// The lowest id of a root Document whose first upload has `checksum`, or `None`.
    pub(super) async fn document_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<i64>, InstanceError> {
        let request = self.request(Method::GET, "/api/documents/").await?.query(&[
            ("checksum__iexact", checksum),
            ("fields", "id"),
            ("ordering", "id"),
            ("page_size", "1"),
        ]);
        let page: DocumentIds = self.send_json(request).await?;
        Ok(page.results.first().map(|document| document.id))
    }

    /// Uploads the file at `path` as a new Document Version of `document_id`, labelled `label`.
    /// Answers `Pending` with the task id. Paperless-ngx 2.x (API 9) has no versions:
    /// [`InstanceError::NotSupported`] without a request; a deleted Document gives
    /// [`InstanceError::NotFound`].
    pub(super) async fn post_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        label: &str,
    ) -> Result<UploadResult, InstanceError> {
        if self.connect().await?.api_version < 10 {
            return Err(InstanceError::NotSupported(
                "Document Versions need Paperless-ngx 3.0 or newer".to_owned(),
            ));
        }
        let label: String = label.trim().chars().take(VERSION_LABEL_MAX_CHARS).collect();
        let form = Form::new()
            .text("version_label", label)
            .part("document", file_part(path, filename).await?);
        let request = self
            .request(
                Method::POST,
                &format!("/api/documents/{document_id}/update_version/"),
            )
            .await?
            .multipart(form);
        let task_id: String = self.send_json(request).await?;
        Ok(pending(&task_id))
    }
}

/// A page of `GET /api/documents/?fields=id`.
#[derive(Deserialize)]
struct DocumentIds {
    results: Vec<DocumentId>,
}

#[derive(Deserialize)]
struct DocumentId {
    id: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::VERSION_COMMENT;
    use crate::instance::{Capabilities, ChecksumKind, InstanceClient, UploadStatus};
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A server speaking `api`.
    async fn server(api: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-api-version", api)
                    .set_body_json(json!({"user": {"id": 1, "username": "admin"}})),
            )
            .mount(&server)
            .await;
        server
    }

    fn client(server: &MockServer) -> NgxInstanceClient {
        NgxInstanceClient::new(&server.uri(), "token").unwrap()
    }

    #[tokio::test]
    async fn checksum_lookup_asks_for_the_lowest_id_on_both_api_versions() {
        for (api, checksum) in [
            ("9", "7d793037a0760186574b0282f2f435e7"),
            (
                "10",
                "48d2def6c9b5c2618273f2e48d8bf742f1f7137c6242d758f6bfa500ce4bfb6f",
            ),
        ] {
            let server = server(api).await;
            Mock::given(method("GET"))
                .and(path("/api/documents/"))
                .and(query_param("checksum__iexact", checksum))
                .and(query_param("fields", "id"))
                .and(query_param("ordering", "id"))
                .and(query_param("page_size", "1"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "count": 2, "next": "http://x/api/documents/?page=2", "previous": null,
                    "all": [4, 9], "results": [{"id": 4}]
                })))
                .mount(&server)
                .await;
            assert_eq!(
                client(&server).find_document_by_checksum(checksum).await,
                Ok(Some(4)),
                "API {api}"
            );
            let accept = format!("application/json; version={api}");
            let lookup = server.received_requests().await.unwrap().pop().unwrap();
            assert_eq!(lookup.headers.get("accept").unwrap(), accept.as_str());
        }
    }

    #[tokio::test]
    async fn checksum_lookup_without_a_match_is_none() {
        let server = server("10").await;
        Mock::given(method("GET"))
            .and(path("/api/documents/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"count": 0, "next": null, "previous": null, "all": [], "results": []}),
            ))
            .mount(&server)
            .await;
        assert_eq!(
            client(&server).find_document_by_checksum("abc").await,
            Ok(None)
        );
    }

    #[tokio::test]
    async fn capabilities_follow_the_api_version() {
        let api9 = server("9").await;
        let api10 = server("10").await;
        let (client9, client10) = (client(&api9), client(&api10));
        client9.connect().await.unwrap();
        client10.connect().await.unwrap();
        assert_eq!(
            client9.capabilities(),
            Capabilities {
                document_versions: false,
                checksum: ChecksumKind::Md5,
                libraries: false
            }
        );
        assert_eq!(
            client10.capabilities(),
            Capabilities {
                document_versions: true,
                checksum: ChecksumKind::Sha256,
                libraries: false
            }
        );
    }

    #[tokio::test]
    async fn capabilities_before_the_first_request_use_the_known_version() {
        let unused = NgxInstanceClient::new("https://paperless.example", "token").unwrap();
        assert_eq!(unused.capabilities(), Capabilities::paperless_ngx(9));
        let known = NgxInstanceClient::new("https://paperless.example", "token")
            .unwrap()
            .with_api_version(10);
        assert_eq!(known.capabilities(), Capabilities::paperless_ngx(10));

        // The server's answer wins over the stored version.
        let server = server("9").await;
        let upgraded = client(&server).with_api_version(10);
        upgraded.connect().await.unwrap();
        assert_eq!(upgraded.capabilities(), Capabilities::paperless_ngx(9));
    }

    #[tokio::test]
    async fn refreshed_capabilities_follow_a_server_upgraded_since_the_first_request() {
        let server = server("9").await;
        let client = client(&server).with_api_version(9);
        client.connect().await.unwrap();
        assert_eq!(client.capabilities(), Capabilities::paperless_ngx(9));

        // Upgraded to 3.x while the client is kept.
        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-api-version", "10")
                    .set_body_json(json!({"user": {"id": 1, "username": "admin"}})),
            )
            .mount(&server)
            .await;
        assert_eq!(client.connect().await.unwrap().api_version, 9, "kept");
        assert_eq!(
            client.refresh_capabilities().await,
            Ok(Capabilities::paperless_ngx(10))
        );
        assert_eq!(client.api_version(), Some(10));

        // A refresh that fails keeps the agreed version.
        server.reset().await;
        assert!(client.refresh_capabilities().await.is_err());
        assert_eq!(client.capabilities(), Capabilities::paperless_ngx(10));
    }

    #[tokio::test]
    async fn upload_version_sends_the_label_and_the_file_and_answers_pending() {
        let server = server("10").await;
        Mock::given(method("POST"))
            .and(path("/api/documents/12/update_version/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!("task-7")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"%PDF-1.4 v2").unwrap();

        let answer = client(&server)
            .upload_version(12, &file, "scan.pdf", VERSION_COMMENT)
            .await
            .unwrap();

        assert_eq!(
            answer.status,
            UploadStatus::Pending {
                task_id: "task-7".into()
            }
        );
        let request = server.received_requests().await.unwrap().pop().unwrap();
        let body = String::from_utf8_lossy(&request.body);
        assert!(
            body.contains("name=\"version_label\"\r\n\r\nUpdated by Paperless-AI Desktop\r\n"),
            "{body}"
        );
        assert!(
            body.contains("name=\"document\"; filename=\"scan.pdf\""),
            "{body}"
        );
        assert!(body.contains("%PDF-1.4 v2"));
        assert_eq!(body.matches("Content-Disposition").count(), 2);
        assert_eq!(
            request.headers.get("accept").unwrap(),
            "application/json; version=10"
        );
    }

    #[tokio::test]
    async fn upload_version_of_a_deleted_document_is_not_found() {
        let server = server("10").await;
        Mock::given(method("POST"))
            .and(path("/api/documents/99/update_version/"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"detail": "No Document matches the given query."})),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"v2").unwrap();
        assert_eq!(
            client(&server)
                .upload_version(99, &file, "scan.pdf", VERSION_COMMENT)
                .await,
            Err(InstanceError::NotFound)
        );
    }

    #[tokio::test]
    async fn upload_version_on_api_9_is_not_supported_and_sends_nothing() {
        let server = server("9").await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"v2").unwrap();
        let answer = client(&server)
            .upload_version(12, &file, "scan.pdf", VERSION_COMMENT)
            .await;
        assert!(
            matches!(answer, Err(InstanceError::NotSupported(_))),
            "{answer:?}"
        );
        let requests = server.received_requests().await.unwrap();
        assert!(requests
            .iter()
            .all(|request| request.method.as_str() == "GET"));
    }

    #[tokio::test]
    async fn a_long_label_is_cut_to_64_characters() {
        let server = server("10").await;
        Mock::given(method("POST"))
            .and(path("/api/documents/1/update_version/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!("t")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"v2").unwrap();
        client(&server)
            .upload_version(1, &file, "scan.pdf", &"ä".repeat(80))
            .await
            .unwrap();
        let request = server.received_requests().await.unwrap().pop().unwrap();
        let body = String::from_utf8_lossy(&request.body);
        assert!(
            body.contains(&format!("\r\n\r\n{}\r\n", "ä".repeat(64))),
            "{body}"
        );
        assert!(!body.contains(&"ä".repeat(65)));
    }

    #[derive(Deserialize)]
    struct Exchange {
        request: String,
        status: u16,
        body: serde_json::Value,
    }

    #[derive(Deserialize)]
    struct Fixture {
        x_api_version: String,
        exchanges: Vec<Exchange>,
    }

    /// The recorded Document Version on Paperless-ngx 3.5.1: Document 5, a version of it, the
    /// checksum lookup of the first upload, and `update_version/` of a missing Document.
    #[tokio::test]
    async fn recorded_document_version_replays() {
        let fixture: Fixture = serde_json::from_str(include_str!(
            "../../../tests/fixtures/ngx/ngx-3.5.1-api10-version.json"
        ))
        .unwrap();
        let find = |prefix: &str| {
            fixture
                .exchanges
                .iter()
                .find(|exchange| exchange.request.starts_with(prefix))
                .unwrap()
        };
        let respond = |exchange: &Exchange| {
            ResponseTemplate::new(exchange.status).set_body_json(&exchange.body)
        };
        let server = server(&fixture.x_api_version).await;
        let lookup = find("GET /api/documents/?checksum__iexact=");
        let checksum = lookup.request.split("checksum__iexact=").nth(1).unwrap();
        let checksum = checksum.split('&').next().unwrap();
        Mock::given(method("GET"))
            .and(path("/api/documents/"))
            .and(query_param("checksum__iexact", checksum))
            .respond_with(respond(lookup))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/documents/5/update_version/"))
            .respond_with(respond(find("POST /api/documents/5/update_version/")))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/documents/999999/update_version/"))
            .respond_with(respond(find("POST /api/documents/999999/update_version/")))
            .mount(&server)
            .await;
        let version_task = fixture
            .exchanges
            .iter()
            .filter(|exchange| exchange.request.starts_with("GET /api/tasks/"))
            .nth(1)
            .unwrap();
        Mock::given(method("GET"))
            .and(path("/api/tasks/"))
            .respond_with(respond(version_task))
            .mount(&server)
            .await;
        // A version is no Document of its own: its detail answers 404 (checked on 3.5.1).
        Mock::given(method("GET"))
            .and(path("/api/documents/6/"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"detail": "No Document matches the given query."})),
            )
            .mount(&server)
            .await;
        let client = client(&server);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("contract.pdf");
        std::fs::write(&file, b"%PDF-1.4 v2").unwrap();

        assert_eq!(
            client.find_document_by_checksum(checksum).await,
            Ok(Some(5))
        );
        let answer = client
            .upload_version(5, &file, "contract.pdf", VERSION_COMMENT)
            .await
            .unwrap();
        let UploadStatus::Pending { task_id } = answer.status else {
            panic!("{answer:?}");
        };
        let outcome = client.task_outcome(&task_id).await.unwrap();
        // The task names the new version (6), not the Document it belongs to (5).
        assert_eq!(outcome.status, UploadStatus::Stored);
        assert_eq!(outcome.document_id, Some(6));
        assert_eq!(
            client
                .upload_version(999_999, &file, "contract.pdf", VERSION_COMMENT)
                .await,
            Err(InstanceError::NotFound)
        );
    }
}
