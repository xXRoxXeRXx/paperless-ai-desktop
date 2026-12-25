//! Tags of a Paperless-ngx Instance. An upload names them by id, so a tag name is looked up first
//! (`GET /api/tags/`) and created when it is missing (`POST /api/tags/`).
//!
//! The name is looked up for every upload: a tag deleted or renamed on the Instance in the meantime
//! is simply created again.

use super::NgxInstanceClient;
use crate::instance::InstanceError;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

/// `matching_algorithm` "None": Paperless-ngx never assigns the tag to other Documents by itself.
const MATCH_NONE: u32 = 0;

#[derive(Deserialize)]
struct TagPage {
    results: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    id: i64,
    name: String,
}

impl NgxInstanceClient {
    /// The id of the tag `name`, created when it is missing. `None` when the user may not view or
    /// create tags, or the Instance refuses this one: the file is then uploaded without it. Errors
    /// that may pass, and 401, are errors here, too, so the upload is tried again with the tag.
    pub(super) async fn tag_id(&self, name: &str) -> Result<Option<i64>, InstanceError> {
        match self.find_or_create_tag(name).await {
            Ok(id) => Ok(Some(id)),
            Err(error)
                if error.is_transient() || matches!(error, InstanceError::Unauthorized { .. }) =>
            {
                Err(error)
            }
            Err(error) => {
                log::warn!("uploading without the tag of the Watched Folder: {error}");
                Ok(None)
            }
        }
    }

    async fn find_or_create_tag(&self, name: &str) -> Result<i64, InstanceError> {
        if let Some(id) = self.find_tag(name).await? {
            return Ok(id);
        }
        // Uploads that run at the same time create the tag once.
        let _creating = self.creating_tag.lock().await;
        if let Some(id) = self.find_tag(name).await? {
            return Ok(id);
        }
        let request = self
            .request(Method::POST, "/api/tags/")
            .await?
            .json(&json!({ "name": name, "matching_algorithm": MATCH_NONE }));
        match self.send_change::<Tag>(request).await {
            Ok(tag) => Ok(tag.id),
            // Another client may have created it since the lookup (400: the name is taken).
            Err(error @ InstanceError::Other(_)) => self.find_tag(name).await?.ok_or(error),
            Err(error) => Err(error),
        }
    }

    /// The tag `name` as the user sees it, ignoring case; one spelled exactly like it comes first.
    /// Names are unique only per owner, so the user may see several: always the one with the lowest
    /// id, because Paperless-ngx lists equal names in no fixed order.
    async fn find_tag(&self, name: &str) -> Result<Option<i64>, InstanceError> {
        let request = self
            .request(Method::GET, "/api/tags/")
            .await?
            .query(&[("name__iexact", name)]);
        let page: TagPage = self.send_json(request).await?;
        let first = page
            .results
            .iter()
            .min_by_key(|tag| (tag.name != name, tag.id));
        Ok(first.map(|tag| tag.id))
    }
}

#[cfg(test)]
mod tests {
    use crate::instance::{
        InstanceClient, InstanceError, NgxInstanceClient, UploadFile, UploadResult, UploadStatus,
    };
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    const TAG: &str = "Paperless Desktop";

    /// A server that takes uploads and answers tag requests with `list` and `create`.
    async fn server(list: ResponseTemplate, create: ResponseTemplate) -> MockServer {
        let server = bare_server().await;
        Mock::given(method("GET"))
            .and(path("/api/tags/"))
            .and(query_param("name__iexact", TAG))
            .respond_with(list)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/tags/"))
            .respond_with(create)
            .mount(&server)
            .await;
        server
    }

    async fn bare_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/ui_settings/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("X-Api-Version", "9")
                    .set_body_json(json!({"user": {"id": 3, "username": "anna"}})),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/documents/post_document/"))
            .respond_with(ResponseTemplate::new(200).set_body_json("task-1"))
            .mount(&server)
            .await;
        server
    }

    fn tags(tags: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "count": 0, "results": tags }))
    }

    async fn upload(
        client: &NgxInstanceClient,
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        std::fs::write(&path, b"%PDF scan").unwrap();
        client
            .upload(&UploadFile {
                path: &path,
                filename: "scan.pdf",
                sha256: "",
                tag,
            })
            .await
    }

    fn client(server: &MockServer) -> NgxInstanceClient {
        NgxInstanceClient::new(&server.uri().as_str().into(), "token").unwrap()
    }

    async fn requests(server: &MockServer, verb: &str, at: &str) -> Vec<Request> {
        let mut requests = server.received_requests().await.unwrap();
        requests.retain(|request| request.method.as_str() == verb && request.url.path() == at);
        requests
    }

    /// The bodies of the uploads the server received.
    async fn uploads(server: &MockServer) -> Vec<String> {
        requests(server, "POST", "/api/documents/post_document/")
            .await
            .iter()
            .map(|request| String::from_utf8_lossy(&request.body).into_owned())
            .collect()
    }

    fn has_tag(body: &str, id: i64) -> bool {
        body.contains(&format!("name=\"tags\"\r\n\r\n{id}\r\n"))
    }

    #[tokio::test]
    async fn an_existing_tag_is_sent_by_its_id() {
        let list = tags(json!([
            {"id": 4, "name": "paperless desktop"},
            {"id": 12, "name": TAG},
            {"id": 9, "name": TAG}
        ]));
        let server = server(list, ResponseTemplate::new(500)).await;

        let result = upload(&client(&server), Some(TAG)).await.unwrap();

        assert!(matches!(result.status, UploadStatus::Pending { .. }));
        assert!(!result.tag_refused);
        assert!(has_tag(&uploads(&server).await[0], 9));
        assert!(requests(&server, "POST", "/api/tags/").await.is_empty());
    }

    #[tokio::test]
    async fn without_a_tag_nothing_is_looked_up_or_sent() {
        let server = bare_server().await;
        let result = upload(&client(&server), None).await.unwrap();
        assert!(!result.tag_refused);
        assert!(!uploads(&server).await[0].contains("name=\"tags\""));
        assert!(requests(&server, "GET", "/api/tags/").await.is_empty());
    }

    #[tokio::test]
    async fn parallel_uploads_create_a_missing_tag_once() {
        let server = bare_server().await;
        let created = Arc::new(Mutex::new(false));
        let seen = created.clone();
        Mock::given(method("GET"))
            .and(path("/api/tags/"))
            .respond_with(move |_: &Request| {
                let found = if *seen.lock().unwrap() {
                    json!([{"id": 7, "name": TAG}])
                } else {
                    json!([])
                };
                tags(found).set_delay(Duration::from_millis(20))
            })
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/tags/"))
            .respond_with(move |_: &Request| {
                *created.lock().unwrap() = true;
                ResponseTemplate::new(201).set_body_json(json!({"id": 7, "name": TAG}))
            })
            .mount(&server)
            .await;

        let client = client(&server);
        let (a, b, c) = tokio::join!(
            upload(&client, Some(TAG)),
            upload(&client, Some(TAG)),
            upload(&client, Some(TAG))
        );
        assert!([a, b, c].iter().all(Result::is_ok));

        let creations = requests(&server, "POST", "/api/tags/").await;
        assert_eq!(creations.len(), 1);
        assert_eq!(
            creations[0].body_json::<Value>().unwrap(),
            json!({"name": TAG, "matching_algorithm": 0})
        );
        let uploads = uploads(&server).await;
        assert_eq!(uploads.len(), 3);
        assert!(uploads.iter().all(|body| has_tag(body, 7)));
    }

    #[tokio::test]
    async fn a_refused_tag_does_not_stop_the_upload() {
        let forbidden = || ResponseTemplate::new(403).set_body_json(json!({"detail": "no"}));
        let invalid = ResponseTemplate::new(400).set_body_json(json!({"name": ["Invalid"]}));
        for (list, create) in [
            (forbidden(), forbidden()),
            (tags(json!([])), forbidden()),
            (tags(json!([])), invalid),
        ] {
            let server = server(list, create).await;
            let result = upload(&client(&server), Some(TAG)).await.unwrap();
            assert!(matches!(result.status, UploadStatus::Pending { .. }));
            assert!(result.tag_refused);
            assert!(!uploads(&server).await[0].contains("name=\"tags\""));
        }
    }

    /// A server on which `/api/tags/` always finds the tag, but the first `refused` uploads with it
    /// answer that it does not exist.
    async fn server_losing_the_tag(refused: u64) -> MockServer {
        let server = server(
            tags(json!([{"id": 7, "name": TAG}])),
            ResponseTemplate::new(500),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/api/documents/post_document/"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(json!({"tags": ["Invalid pk \"7\" - object does not exist."]})),
            )
            .up_to_n_times(refused)
            .with_priority(1)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn a_tag_deleted_after_the_lookup_is_looked_up_again() {
        let server = server_losing_the_tag(1).await;
        let result = upload(&client(&server), Some(TAG)).await.unwrap();
        assert!(!result.tag_refused);
        assert_eq!(requests(&server, "GET", "/api/tags/").await.len(), 2);
        let uploads = uploads(&server).await;
        assert_eq!(uploads.len(), 2);
        assert!(has_tag(&uploads[1], 7));
    }

    #[tokio::test]
    async fn a_tag_the_upload_keeps_refusing_is_left_out() {
        let server = server_losing_the_tag(2).await;
        let result = upload(&client(&server), Some(TAG)).await.unwrap();
        assert!(result.tag_refused);
        let uploads = uploads(&server).await;
        assert_eq!(uploads.len(), 3);
        assert!(!uploads[2].contains("name=\"tags\""));
    }

    #[tokio::test]
    async fn an_error_that_may_pass_keeps_the_file_for_later() {
        let server = server(ResponseTemplate::new(503), ResponseTemplate::new(503)).await;
        assert_eq!(
            upload(&client(&server), Some(TAG)).await,
            Err(InstanceError::NotSent(Box::new(InstanceError::Server {
                status: 503
            })))
        );
        assert!(uploads(&server).await.is_empty());
    }
}
