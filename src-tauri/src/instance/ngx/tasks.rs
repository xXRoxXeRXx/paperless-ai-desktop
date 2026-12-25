//! Uploading to Paperless-ngx and learning the outcome.
//!
//! `POST /api/documents/post_document/` answers only a task id: Paperless-ngx consumes the file
//! later. `GET /api/tasks/?task_id=` then tells what became of it, in two formats (recorded in
//! `tests/fixtures/ngx/`):
//!
//! | | API 9 (2.x) | API 10 (3.x) |
//! |---|---|---|
//! | answer | a JSON list | paginated: `{count, results: [...]}` |
//! | `status` | `PENDING`, `STARTED`, `SUCCESS`, `FAILURE` | the same, lowercase |
//! | success | `related_document: "12"` (text), `result: "Success. New document id 12 created"` | `result_data: {document_id: 12}` |
//! | Duplicate | `FAILURE`, `result: "… It is a duplicate of <title> (#7)."`, `related_document: "7"` | kept by default: `success`, and the new Document's `duplicate_documents` names the existing ones; with `PAPERLESS_CONSUMER_DELETE_DUPLICATES`: `failure`, `result_data: {duplicate_of: 7}` |
//! | failure | `result: "<message>"` | `result_data: {error_message, error_type, traceback}` |
//!
//! These differences broke clusterzx/paperless-ai#1087; every mapping here is tested against the
//! recorded answers.

use super::NgxInstanceClient;
use crate::failure::FailureCode;
use crate::instance::http::file_part;
use crate::instance::{InstanceError, UploadResult, UploadStatus};
use reqwest::multipart::Form;
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

impl NgxInstanceClient {
    /// Streams the file at `path` as the multipart field `document` named `filename` and, when
    /// given, the id `tag`; nothing else: no title, correspondent, document type or owner. Answers
    /// [`UploadStatus::Pending`] with Paperless-ngx's task id.
    pub(super) async fn post_document(
        &self,
        path: &Path,
        filename: &str,
        tag: Option<i64>,
    ) -> Result<UploadResult, InstanceError> {
        let mut form = Form::new();
        if let Some(tag) = tag {
            form = form.text("tags", tag.to_string());
        }
        let form = form.part("document", file_part(path, filename).await?);
        let request = self
            .request(Method::POST, "/api/documents/post_document/")
            .await?
            .multipart(form);
        let task_id: String = self.send_change(request).await?;
        Ok(result(UploadStatus::Pending { task_id }, None))
    }

    /// What became of the upload with `task_id`: still `Pending`, `Stored`, `Duplicate` (with the
    /// Duplicate Copy Paperless-ngx ≥ 3.0 kept, if any) or `Failed` with Paperless-ngx's message.
    pub(super) async fn task_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError> {
        let request = self
            .request(Method::GET, "/api/tasks/")
            .await?
            .query(&[("task_id", task_id)]);
        let answer: TasksAnswer = self.send_json(request).await?;
        let Some(task) = answer.into_tasks().into_iter().next() else {
            // Paperless-ngx records the task when it is queued, so a missing one is only a
            // moment's gap; waiting is safe, uploading again is not.
            return Ok(pending(task_id));
        };
        Ok(match task.state() {
            TaskState::Pending => pending(task_id),
            TaskState::Failed(reason) => failed(reason),
            TaskState::Duplicate(existing) => duplicate(existing, None),
            TaskState::Stored(None) => result(UploadStatus::Stored, None),
            TaskState::Stored(Some(id)) => match self.duplicates_of(id).await? {
                Some(existing) => duplicate(existing, Some(id)),
                None => result(UploadStatus::Stored, Some(id)),
            },
        })
    }

    /// Paperless-ngx ≥ 3.0 keeps a Duplicate by default and only flags it: the lowest id in the new
    /// Document's `duplicate_documents`, or `None`. API 9 refuses Duplicates instead, so it is not
    /// asked.
    async fn duplicates_of(&self, document_id: i64) -> Result<Option<i64>, InstanceError> {
        if self.connect().await?.api_version < 10 {
            return Ok(None);
        }
        let request = self
            .request(Method::GET, &format!("/api/documents/{document_id}/"))
            .await?
            .query(&[("fields", "id,duplicate_documents")]);
        match self.send_json::<DocumentDuplicates>(request).await {
            Ok(document) => Ok(document
                .duplicate_documents
                .iter()
                .filter_map(DuplicateRef::id)
                .filter(|&id| id != document_id)
                .min()),
            // Deleted in the meantime: it was stored all the same.
            Err(InstanceError::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn result(status: UploadStatus, document_id: Option<i64>) -> UploadResult {
    UploadResult {
        status,
        document_id,
        document_ids: document_id.into_iter().collect(),
        duplicate_copy: None,
        reason: None,
        failure_code: None,
        tag_refused: false,
    }
}

pub(super) fn pending(task_id: &str) -> UploadResult {
    result(
        UploadStatus::Pending {
            task_id: task_id.to_owned(),
        },
        None,
    )
}

fn failed(reason: Result<String, FailureCode>) -> UploadResult {
    let (reason, failure_code) = match reason {
        Ok(message) => (Some(message), None),
        Err(code) => (None, Some(code)),
    };
    UploadResult {
        reason,
        failure_code,
        ..result(UploadStatus::Failed, None)
    }
}

fn duplicate(existing: i64, duplicate_copy: Option<i64>) -> UploadResult {
    UploadResult {
        duplicate_copy,
        ..result(UploadStatus::Duplicate, Some(existing))
    }
}

/// `GET /api/tasks/?task_id=`: a list on API 9, a page on API 10.
#[derive(Deserialize)]
#[serde(untagged)]
enum TasksAnswer {
    List(Vec<Task>),
    Page { results: Vec<Task> },
}

impl TasksAnswer {
    fn into_tasks(self) -> Vec<Task> {
        match self {
            TasksAnswer::List(tasks) | TasksAnswer::Page { results: tasks } => tasks,
        }
    }
}

/// One task, with the fields of both API versions.
#[derive(Deserialize)]
struct Task {
    status: String,
    /// API 9: the outcome as text.
    #[serde(default)]
    result: Option<String>,
    /// API 9: the Document made (or duplicated), as text or number.
    #[serde(default)]
    related_document: Option<Value>,
    /// API 10: `{document_id}`, `{duplicate_of, duplicate_in_trash}` or `{error_message, …}`.
    #[serde(default)]
    result_data: Option<Value>,
    /// API 10.
    #[serde(default)]
    related_document_ids: Vec<i64>,
}

#[derive(Debug, PartialEq, Eq)]
enum TaskState {
    Pending,
    Stored(Option<i64>),
    Duplicate(i64),
    /// Paperless-ngx's message, or the code when it sent none.
    Failed(Result<String, FailureCode>),
}

/// Paperless-ngx 2.x's message for a refused Duplicate.
const DUPLICATE_MARKER: &str = "It is a duplicate of";

impl Task {
    fn state(&self) -> TaskState {
        match self.status.to_ascii_lowercase().as_str() {
            "success" => TaskState::Stored(self.document_id()),
            "failure" => match self.duplicate_of() {
                Some(existing) => TaskState::Duplicate(existing),
                None => TaskState::Failed(self.failure_reason()),
            },
            "revoked" => TaskState::Failed(Err(FailureCode::TaskRevoked)),
            // pending, started, received, retry: not done yet.
            _ => TaskState::Pending,
        }
    }

    fn data(&self, key: &str) -> Option<&Value> {
        self.result_data.as_ref()?.get(key)
    }

    fn document_id(&self) -> Option<i64> {
        self.data("document_id")
            .and_then(Value::as_i64)
            .or_else(|| self.related_document_ids.first().copied())
            .or_else(|| self.related_document.as_ref().and_then(as_id))
            .or_else(|| {
                // "Success. New document id 12 created"
                let text = self.result.as_deref()?;
                let rest = &text[text.find("document id ")? + "document id ".len()..];
                rest.split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse()
                    .ok()
            })
    }

    fn duplicate_of(&self) -> Option<i64> {
        if let Some(existing) = self.data("duplicate_of").and_then(as_id) {
            return Some(existing);
        }
        let text = self.result.as_deref()?;
        let marker = text.find(DUPLICATE_MARKER)?;
        self.related_document.as_ref().and_then(as_id).or_else(|| {
            // "… It is a duplicate of invoice (#7)."
            let after = &text[marker..];
            let start = after.rfind("(#")? + 2;
            after[start..]
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
    }

    /// Paperless-ngx's message, or [`FailureCode::ConsumeFailed`] when it sent none.
    fn failure_reason(&self) -> Result<String, FailureCode> {
        self.data("error_message")
            .and_then(Value::as_str)
            .or(self.result.as_deref())
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
            .map(str::to_owned)
            .ok_or(FailureCode::ConsumeFailed)
    }
}

/// An id sent as a number or as text (API 9's `related_document`).
fn as_id(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

#[derive(Deserialize)]
struct DocumentDuplicates {
    #[serde(default)]
    duplicate_documents: Vec<DuplicateRef>,
}

/// An entry of `duplicate_documents`: `{id, title, deleted_at}`, or a bare id.
#[derive(Deserialize)]
#[serde(untagged)]
enum DuplicateRef {
    Id(i64),
    Object { id: i64 },
}

impl DuplicateRef {
    fn id(&self) -> Option<i64> {
        match self {
            DuplicateRef::Id(id) | DuplicateRef::Object { id } => Some(*id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// One recorded answer of a real server.
    #[derive(Deserialize)]
    struct Exchange {
        request: String,
        status: u16,
        headers: std::collections::BTreeMap<String, String>,
        body: Value,
    }

    #[derive(Deserialize)]
    struct Fixture {
        paperless_ngx_version: String,
        x_api_version: String,
        exchanges: Vec<Exchange>,
    }

    /// Every recorded fixture with the outcome its upload must map to.
    fn fixtures() -> Vec<(&'static str, &'static str, Expected)> {
        use Expected::*;
        vec![
            (
                "ngx-2.16.3-api9-stored.json",
                include_str!("../../../tests/fixtures/ngx/ngx-2.16.3-api9-stored.json"),
                Stored(2),
            ),
            (
                "ngx-2.16.3-api9-duplicate.json",
                include_str!("../../../tests/fixtures/ngx/ngx-2.16.3-api9-duplicate.json"),
                Duplicate(2, None),
            ),
            (
                "ngx-2.16.3-api9-failed.json",
                include_str!("../../../tests/fixtures/ngx/ngx-2.16.3-api9-failed.json"),
                Failed("broken.pdf: Error occurred while consuming document broken.pdf: InputFileError:"),
            ),
            (
                "ngx-2.16.3-api9-unsupported.json",
                include_str!("../../../tests/fixtures/ngx/ngx-2.16.3-api9-unsupported.json"),
                Refused("File type application/octet-stream not supported"),
            ),
            (
                "ngx-3.5.1-api10-stored.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-stored.json"),
                Stored(2),
            ),
            (
                "ngx-3.5.1-api10-duplicate.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-duplicate.json"),
                Duplicate(2, Some(3)),
            ),
            (
                "ngx-3.5.1-api10-failed.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-failed.json"),
                Failed("broken.pdf: Error occurred while consuming document broken.pdf: InputFileError:"),
            ),
            (
                "ngx-3.5.1-api10-unsupported.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-unsupported.json"),
                Refused("File type application/x-dosexec not supported"),
            ),
            (
                "ngx-3.5.1-api10-delete-duplicates-stored.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-delete-duplicates-stored.json"),
                Stored(2),
            ),
            (
                "ngx-3.5.1-api10-delete-duplicates-duplicate.json",
                include_str!("../../../tests/fixtures/ngx/ngx-3.5.1-api10-delete-duplicates-duplicate.json"),
                Duplicate(2, None),
            ),
        ]
    }

    #[derive(Debug, Clone)]
    enum Expected {
        Stored(i64),
        /// Existing Document, Duplicate Copy.
        Duplicate(i64, Option<i64>),
        Failed(&'static str),
        /// `post_document/` refuses the file.
        Refused(&'static str),
    }

    /// A server that replays `fixture`: the version headers on every answer, the recorded
    /// `post_document/` answer, the recorded task polls in order (the last one repeats), and the
    /// recorded Document answers.
    async fn replay(fixture: &Fixture) -> MockServer {
        let server = MockServer::start().await;
        let with_headers = |exchange: &Exchange| {
            let mut response = ResponseTemplate::new(exchange.status).set_body_json(&exchange.body);
            for (name, value) in &exchange.headers {
                response = response.insert_header(name.as_str(), value.as_str());
            }
            response
        };
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-api-version", fixture.x_api_version.as_str())
                    .insert_header("x-version", fixture.paperless_ngx_version.as_str())
                    .set_body_json(json!({"user": {"id": 1, "username": "admin"}})),
            )
            .mount(&server)
            .await;
        let polls: Vec<&Exchange> = fixture
            .exchanges
            .iter()
            .filter(|exchange| exchange.request.starts_with("GET /api/tasks/"))
            .collect();
        for (index, exchange) in polls.iter().enumerate() {
            let mock = Mock::given(method("GET"))
                .and(path("/api/tasks/"))
                .respond_with(with_headers(exchange));
            let mock = if index + 1 < polls.len() {
                mock.up_to_n_times(1)
            } else {
                mock
            };
            mock.mount(&server).await;
        }
        for exchange in &fixture.exchanges {
            let (verb, target) = exchange.request.split_once(' ').unwrap();
            if target.starts_with("/api/tasks/") {
                continue;
            }
            Mock::given(method(verb))
                .and(path(target.split('?').next().unwrap()))
                .respond_with(with_headers(exchange))
                .mount(&server)
                .await;
        }
        server
    }

    fn task_id(result: &UploadResult) -> String {
        match &result.status {
            UploadStatus::Pending { task_id } => task_id.clone(),
            other => panic!("expected pending, got {other:?}"),
        }
    }

    async fn upload_and_wait(
        client: &NgxInstanceClient,
        file: &Path,
    ) -> Result<(UploadResult, usize), InstanceError> {
        let task = task_id(&client.post_document(file, "invoice.pdf", None).await?);
        for pending_polls in 0..10 {
            let outcome = client.task_outcome(&task).await?;
            if !matches!(outcome.status, UploadStatus::Pending { .. }) {
                return Ok((outcome, pending_polls));
            }
        }
        panic!("still pending after 10 polls");
    }

    #[tokio::test]
    async fn every_recorded_answer_maps_to_its_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("invoice.pdf");
        std::fs::write(&file, b"%PDF-1.4 fixture").unwrap();

        for (name, json, expected) in fixtures() {
            let fixture: Fixture = serde_json::from_str(json).unwrap();
            let server = replay(&fixture).await;
            let client = NgxInstanceClient::new(&server.uri().as_str().into(), "token").unwrap();
            let recorded_pending = fixture
                .exchanges
                .iter()
                .filter(|exchange| exchange.request.starts_with("GET /api/tasks/"))
                .count()
                .saturating_sub(1);

            let outcome = upload_and_wait(&client, &file).await;
            match (&expected, outcome) {
                (Expected::Refused(reason), Err(error)) => {
                    assert_eq!(
                        error,
                        InstanceError::UnsupportedFile {
                            reason: (*reason).to_owned()
                        },
                        "{name}"
                    );
                }
                (_, Ok((outcome, pending_polls))) => {
                    assert_eq!(pending_polls, recorded_pending, "{name}: pending polls");
                    let want = match expected {
                        Expected::Stored(id) => result(UploadStatus::Stored, Some(id)),
                        Expected::Duplicate(id, copy) => duplicate(id, copy),
                        Expected::Failed(reason) => failed(Ok(reason.to_owned())),
                        Expected::Refused(_) => unreachable!(),
                    };
                    assert_eq!(outcome, want, "{name}");
                }
                (_, Err(error)) => panic!("{name}: {error:?}"),
            }
            let wanted = format!(
                "application/json; version={}",
                fixture.x_api_version.parse::<u32>().unwrap().min(10)
            );
            for request in server.received_requests().await.unwrap().iter().skip(1) {
                assert_eq!(
                    request.headers.get("accept").unwrap().to_str().unwrap(),
                    wanted,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn every_fixture_file_is_covered() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ngx");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".json"))
            .collect();
        on_disk.sort();
        let mut covered: Vec<String> = fixtures()
            .into_iter()
            .map(|(name, _, _)| name.to_owned())
            // Replayed in `documents.rs`.
            .chain(["list", "version"].map(|name| format!("ngx-3.5.1-api10-{name}.json")))
            .collect();
        covered.sort();
        assert_eq!(on_disk, covered);
    }

    #[tokio::test]
    async fn upload_sends_only_the_document_field_with_the_file_name() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(ResponseTemplate::new(200).insert_header("x-api-version", "10"))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/documents/post_document/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!("task-1")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"%PDF-1.4 content").unwrap();
        let client = NgxInstanceClient::new(&server.uri().as_str().into(), "token").unwrap();

        let answer = client
            .post_document(&file, "Rechnung März.pdf", None)
            .await
            .unwrap();

        assert_eq!(answer, pending("task-1"));
        let requests = server.received_requests().await.unwrap();
        let upload = requests.last().unwrap();
        let body = String::from_utf8_lossy(&upload.body);
        assert_eq!(body.matches("Content-Disposition").count(), 1, "{body}");
        assert!(
            body.contains("name=\"document\"; filename=\"Rechnung März.pdf\""),
            "{body}"
        );
        assert!(body.contains("%PDF-1.4 content"));
    }

    fn task(json: Value) -> TaskState {
        serde_json::from_value::<Task>(json).unwrap().state()
    }

    #[test]
    fn task_states_of_both_api_versions() {
        assert_eq!(task(json!({"status": "STARTED"})), TaskState::Pending);
        assert_eq!(task(json!({"status": "started"})), TaskState::Pending);
        assert_eq!(
            task(
                json!({"status": "SUCCESS", "result": "Success. New document id 42 created",
                        "related_document": null})
            ),
            TaskState::Stored(Some(42))
        );
        assert_eq!(
            task(json!({"status": "FAILURE",
                        "result": "a.pdf: Not consuming a.pdf: It is a duplicate of a (#9).",
                        "related_document": null})),
            TaskState::Duplicate(9)
        );
        assert_eq!(
            task(
                json!({"status": "failure", "result_data": {"duplicate_of": "5", "duplicate_in_trash": true}})
            ),
            TaskState::Duplicate(5)
        );
        assert_eq!(
            task(json!({"status": "REVOKED"})),
            TaskState::Failed(Err(FailureCode::TaskRevoked))
        );
        assert_eq!(
            task(json!({"status": "failure", "result_data": null})),
            TaskState::Failed(Err(FailureCode::ConsumeFailed))
        );
    }

    #[tokio::test]
    async fn a_task_not_recorded_yet_is_pending() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(ResponseTemplate::new(200).insert_header("x-api-version", "10"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/tasks/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!({"count": 0, "next": null, "previous": null, "results": []}),
                ),
            )
            .mount(&server)
            .await;
        let client = NgxInstanceClient::new(&server.uri().as_str().into(), "token").unwrap();
        assert_eq!(client.task_outcome("t-9").await.unwrap(), pending("t-9"));
    }

    /// Uploads a fresh PDF to a real Paperless-ngx server and waits for the outcome, then uploads
    /// it again and expects a Duplicate. Run with
    /// `PAD_NGX_URL=http://127.0.0.1:8000 PAD_NGX_TOKEN=… cargo test real_server -- --ignored`
    /// (scripts/ngx-fixtures/ starts throwaway servers).
    #[tokio::test]
    #[ignore = "needs a Paperless-ngx server"]
    async fn real_server_upload_and_duplicate() {
        let (Ok(url), Ok(token)) = (std::env::var("PAD_NGX_URL"), std::env::var("PAD_NGX_TOKEN"))
        else {
            panic!("set PAD_NGX_URL and PAD_NGX_TOKEN");
        };
        let client = NgxInstanceClient::new(&url.as_str().into(), &token).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("real.pdf");
        let marker = format!("{:?}", std::time::SystemTime::now());
        std::fs::write(&file, minimal_pdf(&marker)).unwrap();

        let wait = |task: String| {
            let client = &client;
            async move {
                for _ in 0..240 {
                    let outcome = client.task_outcome(&task).await.unwrap();
                    if !matches!(outcome.status, UploadStatus::Pending { .. }) {
                        return outcome;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                panic!("no outcome after two minutes");
            }
        };
        let first = wait(task_id(
            &client.post_document(&file, "real.pdf", None).await.unwrap(),
        ))
        .await;
        assert_eq!(first.status, UploadStatus::Stored, "{first:?}");
        let stored = first.document_id.unwrap();
        let again = wait(task_id(
            &client
                .post_document(&file, "real-again.pdf", None)
                .await
                .unwrap(),
        ))
        .await;
        assert_eq!(again.status, UploadStatus::Duplicate, "{again:?}");
        assert_eq!(again.document_id, Some(stored));
        eprintln!(
            "API {:?}: stored {first:?}, again {again:?}",
            client.api_version()
        );
    }

    /// Against a real server (see `real_server_upload_and_duplicate`): the checksum lookup finds a
    /// fresh upload by MD5 (API 9) or SHA-256 (API 10); on API 10 a Document Version is uploaded,
    /// and the lookup still finds only the first upload.
    #[tokio::test]
    #[ignore = "needs a Paperless-ngx server"]
    async fn real_server_checksum_lookup_and_version() {
        use crate::instance::{ChecksumKind, InstanceClient, UploadFile};
        use sha2::Digest;
        let (Ok(url), Ok(token)) = (std::env::var("PAD_NGX_URL"), std::env::var("PAD_NGX_TOKEN"))
        else {
            panic!("set PAD_NGX_URL and PAD_NGX_TOKEN");
        };
        let client = NgxInstanceClient::new(&url.as_str().into(), &token).unwrap();
        client.connect().await.unwrap();
        let hash = |bytes: &[u8]| -> String {
            let digest: Vec<u8> = match client.capabilities().checksum {
                ChecksumKind::Md5 => md5::Md5::digest(bytes).to_vec(),
                _ => sha2::Sha256::digest(bytes).to_vec(),
            };
            digest.iter().map(|byte| format!("{byte:02x}")).collect()
        };
        let wait = |task: String| {
            let client = &client;
            async move {
                for _ in 0..240 {
                    let outcome = client.task_outcome(&task).await.unwrap();
                    if !matches!(outcome.status, UploadStatus::Pending { .. }) {
                        return outcome;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                panic!("no outcome after two minutes");
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("lookup.pdf");
        let first_bytes = minimal_pdf(&format!("lookup {:?}", std::time::SystemTime::now()));
        std::fs::write(&first, &first_bytes).unwrap();
        assert_eq!(
            client.find_document_by_checksum(&hash(&first_bytes)).await,
            Ok(None)
        );
        let stored = wait(task_id(
            &client
                .upload(&UploadFile {
                    path: &first,
                    filename: "lookup.pdf",
                    sha256: "",
                    tag: None,
                })
                .await
                .unwrap(),
        ))
        .await;
        let id = stored.document_id.unwrap();
        assert_eq!(
            client.find_document_by_checksum(&hash(&first_bytes)).await,
            Ok(Some(id))
        );
        assert_eq!(
            client
                .find_document_by_checksum(&hash(&first_bytes).to_uppercase())
                .await,
            Ok(Some(id))
        );

        let second = dir.path().join("lookup-v2.pdf");
        let second_bytes = minimal_pdf(&format!("version {:?}", std::time::SystemTime::now()));
        std::fs::write(&second, &second_bytes).unwrap();
        let version = client
            .upload_version(id, &second, "lookup.pdf", crate::instance::VERSION_COMMENT)
            .await;
        if !client.capabilities().document_versions {
            assert!(
                matches!(version, Err(InstanceError::NotSupported(_))),
                "{version:?}"
            );
            eprintln!(
                "API {:?}: lookup found {id}; no versions",
                client.api_version()
            );
            return;
        }
        let outcome = wait(task_id(&version.unwrap())).await;
        eprintln!(
            "API {:?}: version outcome {outcome:?} (root {id})",
            client.api_version()
        );
        assert!(
            matches!(
                outcome.status,
                UploadStatus::Stored | UploadStatus::Duplicate
            ),
            "{outcome:?}"
        );
        assert_eq!(
            client.find_document_by_checksum(&hash(&second_bytes)).await,
            Ok(None)
        );
        assert_eq!(
            client.find_document_by_checksum(&hash(&first_bytes)).await,
            Ok(Some(id))
        );
        assert_eq!(
            client.upload_version(999_999, &second, "x.pdf", "x").await,
            Err(InstanceError::NotFound)
        );
    }

    /// A one-page PDF showing `text`.
    fn minimal_pdf(text: &str) -> Vec<u8> {
        let text = text.replace(['(', ')', '\\'], " ");
        let stream = format!("BT /F1 18 Tf 72 720 Td ({text}) Tj ET");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>
stream
{stream}
endstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut out = String::from(
            "%PDF-1.4
",
        );
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out += &format!(
                "{} 0 obj
{body}
endobj
",
                index + 1
            );
        }
        let xref = out.len();
        out += &format!(
            "xref
0 {}
0000000000 65535 f 
",
            objects.len() + 1
        );
        for offset in offsets {
            out += &format!(
                "{offset:010} 00000 n 
"
            );
        }
        out += &format!(
            "trailer
<< /Size {} /Root 1 0 R >>
startxref
{xref}
%%EOF
",
            objects.len() + 1
        );
        out.into_bytes()
    }
}
