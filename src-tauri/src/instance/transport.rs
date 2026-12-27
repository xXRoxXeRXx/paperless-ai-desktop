//! Sending a request to an Instance, shared by both clients: execute it, log `METHOD path ->
//! status` (never headers, query strings or bodies), map a failed connection to
//! [`InstanceError::Network`] (or [`InstanceError::HttpRefused`]), a refused or missing Client
//! Certificate to [`InstanceError::ClientCertificate`], and hand a non-2xx answer as a [`Refusal`] to the client's own
//! status mapping.
//!
//! Every body is read here, up to a size and for a time ([`BodyLimit`]): the read timeout of the HTTP
//! client starts again with each piece, so it does not end an answer that goes on forever.

use super::client_certificate::{is_refusal, is_refusing_answer};
use super::connection::ConnectionSettings;
use super::http::refused_without_a_word;
use super::{local_only, InstanceError};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::time::Duration;

/// How much of a body is read, and for how long.
#[derive(Debug, Clone, Copy)]
struct BodyLimit {
    bytes: usize,
    time: Duration,
}

/// For the text of a refusal or an unknown server. Only a short JSON or error page is of use.
const TEXT_LIMIT: BodyLimit = BodyLimit {
    bytes: 1024 * 1024,
    time: Duration::from_secs(30),
};

/// For a JSON answer. The largest are the pages of the Document list and the list of all Document ids.
const JSON_LIMIT: BodyLimit = BodyLimit {
    bytes: 64 * 1024 * 1024,
    time: Duration::from_secs(5 * 60),
};

/// Reads the body of `response` up to `limit`. Returns what arrived, and whether that is all of it.
async fn read_body(mut response: Response, limit: BodyLimit) -> (Vec<u8>, bool) {
    let mut body = Vec::new();
    let reading = async {
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    let room = limit.bytes - body.len();
                    body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                    if chunk.len() > room {
                        return false;
                    }
                }
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    };
    let complete = tokio::time::timeout(limit.time, reading)
        .await
        .unwrap_or(false);
    (body, complete)
}

/// The body of `response` as text, cut off at [`TEXT_LIMIT`]; empty when it cannot be read.
pub(crate) async fn read_text(response: Response) -> String {
    let (body, _) = read_body(response, TEXT_LIMIT).await;
    String::from_utf8_lossy(&body).into_owned()
}

/// The body of `response` decoded from JSON; `None` when it does not decode or is over
/// [`JSON_LIMIT`].
pub(crate) async fn read_json<T: DeserializeOwned>(response: Response) -> Option<T> {
    let (body, complete) = read_body(response, JSON_LIMIT).await;
    if !complete {
        log::warn!("an answer broke off, or is too large or too slow to read");
        return None;
    }
    serde_json::from_slice(&body).ok()
}

/// A non-2xx answer, for the client to map onto an [`InstanceError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub status: StatusCode,
    /// The `Retry-After` header, in seconds.
    pub retry_after_secs: Option<u64>,
    /// The body as [`read_text`] reads it.
    pub body: String,
}

/// Sends `request` and returns the response if its status is 2xx; any other answer becomes the
/// error `map_refusal` makes of it. `connection` is the one the HTTP client was built for.
pub(crate) async fn send(
    request: RequestBuilder,
    connection: &ConnectionSettings,
    map_refusal: impl FnOnce(Refusal) -> InstanceError,
) -> Result<Response, InstanceError> {
    let (http, request) = request.build_split();
    let request = request.map_err(|error| InstanceError::Network(with_causes(error)))?;
    let method = request.method().clone();
    let path = request.url().path().to_owned();
    let response = match http.execute(request).await {
        Ok(response) => response,
        Err(error) => {
            let error = network_error(error, connection).await;
            log::debug!("{method} {path} -> {error}");
            return Err(error);
        }
    };
    let status = response.status();
    log::debug!("{method} {path} -> {}", status.as_u16());
    if status.is_success() {
        return Ok(response);
    }
    let retry_after_secs = retry_after_secs(response.headers());
    let body = read_text(response).await;
    if is_refusing_answer(status.as_u16(), &body) {
        return Err(InstanceError::ClientCertificate(
            connection.presented().problem(),
        ));
    }
    Err(map_refusal(Refusal {
        status,
        retry_after_secs,
        body,
    }))
}

/// [`send`], then decodes the JSON answer. An answer that does not decode is
/// "`sender` sent an answer the app cannot read".
pub(crate) async fn send_json<T: DeserializeOwned>(
    request: RequestBuilder,
    connection: &ConnectionSettings,
    map_refusal: impl FnOnce(Refusal) -> InstanceError,
    sender: &str,
) -> Result<T, InstanceError> {
    let response = send(request, connection, map_refusal).await?;
    read_json(response)
        .await
        .ok_or_else(|| InstanceError::Other(format!("{sender} sent an answer the app cannot read")))
}

/// The `Retry-After` header as a number of seconds; `None` when missing or not a number.
pub(crate) fn retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
}

/// What `error` means for a request over `connection`. A connection that broke without a reason is
/// asked for it once more ([`refused_without_a_word`]).
pub(crate) async fn network_error(
    error: reqwest::Error,
    connection: &ConnectionSettings,
) -> InstanceError {
    if let Some(refusal) = local_only::refusal_in(&error) {
        return InstanceError::HttpRefused {
            host: refusal.host.clone(),
        };
    }
    let broke = !error.is_connect() && !error.is_timeout();
    if is_refusal(&error) || (broke && refused_without_a_word(connection).await) {
        return InstanceError::ClientCertificate(connection.presented().problem());
    }
    // reqwest errors name the URL but never headers, so a credential cannot leak through them.
    InstanceError::Network(with_causes(error))
}

/// The text of `error` without its URL, followed by what caused it. reqwest itself only says "error
/// sending request"; the reason, such as "No route to host (os error 65)", is in the causes.
pub(crate) fn with_causes(error: reqwest::Error) -> String {
    let error = error.without_url();
    let causes = std::iter::successors(Some(&error as &dyn std::error::Error), |error| {
        error.source()
    });
    let texts: Vec<String> = causes.map(ToString::to_string).collect();
    texts.join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use wiremock::{matchers::any, Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_network_error_names_its_cause_but_not_the_url() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{address}/path?secret=1"))
            .send()
            .await
            .unwrap_err();
        let text = with_causes(error);
        assert!(text.starts_with("error sending request: "), "{text}");
        assert!(text.contains("os error"), "{text}");
        assert!(!text.contains("secret"), "{text}");
    }

    async fn answer(body: &str) -> Response {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        reqwest::get(server.uri()).await.unwrap()
    }

    #[tokio::test]
    async fn a_body_is_read_up_to_its_limit() {
        for (bytes, expected) in [
            (4, ("1234", false)),
            (5, ("12345", true)),
            (6, ("12345", true)),
        ] {
            let limit = BodyLimit {
                bytes,
                ..TEXT_LIMIT
            };
            let (body, complete) = read_body(answer("12345").await, limit).await;
            assert_eq!(
                (body.as_slice(), complete),
                (expected.0.as_bytes(), expected.1)
            );
        }
    }

    #[tokio::test]
    async fn an_oversized_text_is_cut_off() {
        let text = read_text(answer(&"x".repeat(TEXT_LIMIT.bytes + 1)).await).await;
        assert_eq!(text.len(), TEXT_LIMIT.bytes);
    }

    #[tokio::test]
    async fn json_is_decoded_or_nothing() {
        assert_eq!(read_json(answer("[1, 2]").await).await, Some(vec![1, 2]));
        assert_eq!(read_json::<Vec<i64>>(answer("<html>").await).await, None);
    }

    /// Each piece arrives long before a read timeout.
    #[tokio::test]
    async fn a_body_that_never_ends_is_given_up() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 1024]).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 1000000\r\n\r\n")
                .await;
            while stream.write_all(b"x").await.is_ok() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let response = reqwest::get(url).await.unwrap();
        let limit = BodyLimit {
            time: Duration::from_millis(300),
            ..TEXT_LIMIT
        };
        let reading = read_body(response, limit);
        let (body, complete) = tokio::time::timeout(Duration::from_secs(10), reading)
            .await
            .expect("the limit ends it");
        assert!(!complete);
        assert!(body.len() < 1_000_000);
        server.abort();
    }

    fn headers(retry_after: Option<&'static str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(value) = retry_after {
            headers.insert(RETRY_AFTER, HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn retry_after_is_read_as_seconds() {
        assert_eq!(retry_after_secs(&headers(Some("30"))), Some(30));
        assert_eq!(retry_after_secs(&headers(Some(" 7 "))), Some(7));
        assert_eq!(retry_after_secs(&headers(None)), None);
        assert_eq!(retry_after_secs(&headers(Some("soon"))), None);
        assert_eq!(retry_after_secs(&headers(Some("-1"))), None);
        // An HTTP date is not understood (yet): no wait is known.
        assert_eq!(
            retry_after_secs(&headers(Some("Wed, 21 Oct 2026 07:28:00 GMT"))),
            None
        );
    }
}
