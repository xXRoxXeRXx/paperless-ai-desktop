//! Sending a request to an Instance, shared by both clients: execute it, log `METHOD path ->
//! status` (never headers, query strings or bodies), map a failed connection to
//! [`InstanceError::Network`] (or [`InstanceError::HttpRefused`]), a refused or missing Client
//! Certificate to [`InstanceError::ClientCertificate`], and hand a non-2xx answer as a [`Refusal`] to the client's own
//! status mapping.

use super::client_certificate::{is_refusal, is_refusing_answer};
use super::connection::ConnectionSettings;
use super::http::refused_without_a_word;
use super::{local_only, InstanceError};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;

/// A non-2xx answer, for the client to map onto an [`InstanceError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub status: StatusCode,
    /// The `Retry-After` header, in seconds.
    pub retry_after_secs: Option<u64>,
    /// The body as text; empty when it could not be read.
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
    let request =
        request.map_err(|error| InstanceError::Network(error.without_url().to_string()))?;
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
    let body = response.text().await.unwrap_or_default();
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
    send(request, connection, map_refusal)
        .await?
        .json::<T>()
        .await
        .map_err(|_| InstanceError::Other(format!("{sender} sent an answer the app cannot read")))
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
    InstanceError::Network(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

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
