//! Recognising a Paperless-ngx server before the user has entered an API Token.
//!
//! Checked against Paperless-ngx 2.16.3 and 3.5.1 (2026-12-05): without credentials, `GET /api/`
//! only redirects to the schema view, but every API view answers 401 with Django REST framework's
//! `{"detail": "Authentication credentials were not provided."}` and a `WWW-Authenticate` header
//! (`Basic realm="api"` on 2.x, `Token` on 3.x). The client probes `/api/ui_settings/`, the view it
//! signs in with later. The version headers come only with an authenticated answer, so the version
//! is checked after the token is entered.

use super::{is_host_refusal, UI_SETTINGS_PATH};
use crate::instance::client_certificate::{is_refusing_answer, CertificateProblem, Presented};
use crate::instance::connection::ConnectionSettings;
use crate::instance::http::build_http_client;
use crate::instance::{transport, InstanceError};
use reqwest::header::{ACCEPT, WWW_AUTHENTICATE};
use reqwest::{Response, StatusCode};

/// What an unauthenticated request says about the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NgxProbe {
    /// A Paperless-ngx server asking for credentials.
    PaperlessNgx,
    /// Django's host check refused the address (`PAPERLESS_ALLOWED_HOSTS`, enforced since 3.5).
    HostNotAllowed { host: String },
    /// A redirect, or a 401 or 403 without the body of Django REST framework: a reverse proxy or its
    /// sign-in page answers.
    ProxyAnswers,
    /// The server wants a Client Certificate it accepts.
    ClientCertificate(CertificateProblem),
    /// No connection, or it broke before an answer.
    Unreachable,
    /// Something else answers.
    NotPaperlessNgx,
}

/// Asks the server `connection` leads to whether it is Paperless-ngx.
pub async fn probe(connection: &ConnectionSettings) -> NgxProbe {
    let Ok(http) = build_http_client(connection) else {
        return NgxProbe::NotPaperlessNgx;
    };
    let base_url = connection.address.as_str();
    let url = format!("{}{UI_SETTINGS_PATH}", base_url.trim_end_matches('/'));
    let response = match http
        .get(&url)
        .header(ACCEPT, "application/json")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            let error = transport::network_error(error, connection).await;
            log::debug!("GET {UI_SETTINGS_PATH} (unauthenticated) -> {error}");
            return match error {
                InstanceError::ClientCertificate(problem) => NgxProbe::ClientCertificate(problem),
                InstanceError::Network(_) => NgxProbe::Unreachable,
                _ => NgxProbe::NotPaperlessNgx,
            };
        }
    };
    log::debug!(
        "GET {UI_SETTINGS_PATH} (unauthenticated) -> {}",
        response.status().as_u16()
    );
    let host = url::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    classify(response, host, connection.presented()).await
}

async fn classify(response: Response, host: String, presented: Presented) -> NgxProbe {
    let status = response.status();
    let asks_for_credentials = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            let value = value.trim();
            value.starts_with("Token") || value.starts_with("Basic realm=\"api\"")
        });
    let body = transport::read_text(response).await;
    match status {
        StatusCode::UNAUTHORIZED if asks_for_credentials && has_detail(&body) => {
            NgxProbe::PaperlessNgx
        }
        status if is_refusing_answer(status.as_u16(), &body) => {
            NgxProbe::ClientCertificate(presented.problem())
        }
        StatusCode::BAD_REQUEST if is_host_refusal(&body) => NgxProbe::HostNotAllowed { host },
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if !has_detail(&body) => {
            NgxProbe::ProxyAnswers
        }
        status if status.is_redirection() => NgxProbe::ProxyAnswers,
        _ => NgxProbe::NotPaperlessNgx,
    }
}

/// Django REST framework's error body: a JSON object with a `detail` text.
fn has_detail(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.get("detail").map(serde_json::Value::is_string))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const NOT_PROVIDED: &str = "Authentication credentials were not provided.";

    async fn server_answering(response: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(UI_SETTINGS_PATH))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn recognises_paperless_ngx_2_and_3() {
        // As recorded from 2.16.3 and 3.5.1.
        for challenge in ["Basic realm=\"api\"", "Token"] {
            let server = server_answering(
                ResponseTemplate::new(401)
                    .insert_header("www-authenticate", challenge)
                    .set_body_json(json!({ "detail": NOT_PROVIDED })),
            )
            .await;
            assert_eq!(
                probe(&server.uri().as_str().into()).await,
                NgxProbe::PaperlessNgx,
                "{challenge}"
            );
        }
    }

    #[tokio::test]
    async fn sends_no_credentials() {
        let server = MockServer::start().await;
        Mock::given(path(UI_SETTINGS_PATH))
            .and(header_exists("authorization"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(path(UI_SETTINGS_PATH))
            .respond_with(
                ResponseTemplate::new(401)
                    .insert_header("www-authenticate", "Token")
                    .set_body_json(json!({ "detail": NOT_PROVIDED })),
            )
            .mount(&server)
            .await;
        assert_eq!(
            probe(&server.uri().as_str().into()).await,
            NgxProbe::PaperlessNgx
        );
    }

    #[tokio::test]
    async fn reports_a_refused_host() {
        let server = server_answering(
            ResponseTemplate::new(400)
                .set_body_string("<!doctype html>\n<html lang=\"en\"><head><title>Bad Request (400)</title></head><body><h1>Bad Request (400)</h1><p></p></body></html>"),
        )
        .await;
        assert_eq!(
            probe(&server.uri().as_str().into()).await,
            NgxProbe::HostNotAllowed {
                host: "127.0.0.1".into()
            }
        );
    }

    #[tokio::test]
    async fn other_servers_are_not_paperless_ngx() {
        let answers = [
            // Paperless-AI: an unknown API path.
            ResponseTemplate::new(404).set_body_json(json!({ "error": "Not found" })),
            // Some other API asking for credentials without Django's body or challenge.
            ResponseTemplate::new(401).set_body_json(json!({ "detail": NOT_PROVIDED })),
            ResponseTemplate::new(401)
                .insert_header("www-authenticate", "Bearer")
                .set_body_json(json!({ "detail": NOT_PROVIDED })),
            ResponseTemplate::new(200).set_body_string("<html>a router</html>"),
            ResponseTemplate::new(400).set_body_json(json!({ "error": "bad" })),
        ];
        for answer in answers {
            let server = server_answering(answer).await;
            assert_eq!(
                probe(&server.uri().as_str().into()).await,
                NgxProbe::NotPaperlessNgx
            );
        }
    }

    #[tokio::test]
    async fn a_proxy_in_front_is_told_apart() {
        let answers = [
            ResponseTemplate::new(302).insert_header("location", "https://auth.example/login"),
            ResponseTemplate::new(401)
                .insert_header("www-authenticate", "Basic realm=\"home\"")
                .set_body_string("<html>401 Authorization Required</html>"),
            ResponseTemplate::new(403).set_body_string("<html>Forbidden</html>"),
        ];
        for answer in answers {
            let server = server_answering(answer).await;
            assert_eq!(
                probe(&server.uri().as_str().into()).await,
                NgxProbe::ProxyAnswers
            );
        }
    }

    #[tokio::test]
    async fn nothing_listening_is_unreachable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(
            probe(&format!("http://{address}").as_str().into()).await,
            NgxProbe::Unreachable
        );
    }

    /// Run with `PAD_NGX_URL=http://127.0.0.1:18351 cargo test real_server_detection -- --ignored`
    /// against the throwaway servers of `scripts/ngx-fixtures`.
    #[tokio::test]
    #[ignore = "needs a real Paperless-ngx server"]
    async fn real_server_detection() {
        let url = std::env::var("PAD_NGX_URL").expect("PAD_NGX_URL");
        assert_eq!(probe(&url.as_str().into()).await, NgxProbe::PaperlessNgx);
    }
}
