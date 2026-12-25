//! `POST /api/token/`: trades a username and password (and the two-factor code) for the user's API
//! Token. Paperless-ngx keeps one token per user: this answers the one shown in My Profile, or
//! creates it.
//!
//! Every refusal of the credentials is a 400 told apart by its text only; the texts of the
//! two-factor step are not translated by Paperless-ngx (the same in 2.16 and 3.x). They become
//! [`InstanceError::Unauthorized`] with one of the codes below, without the server's text.

use super::super::connection::ConnectionSettings;
use super::super::http::build_http_client;
use super::super::transport::{self, Refusal};
use super::super::InstanceError;
use super::map_status;
use reqwest::header::ACCEPT;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

/// The password is right, and the user has to enter the two-factor code.
pub const CODE_REQUIRED: &str = "mfa_code_required";
/// The password is right, the two-factor code is not.
pub const WRONG_CODE: &str = "mfa_code_wrong";
/// Wrong username or password, or a user without a password (single sign-on).
pub const WRONG_CREDENTIALS: &str = "wrong_credentials";

const TOKEN_PATH: &str = "/api/token/";

// No `Debug`: these hold secrets.
#[derive(Serialize)]
struct TokenRequest<'a> {
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
}

#[derive(Deserialize)]
struct TokenAnswer {
    token: String,
}

#[derive(Deserialize)]
struct RefusalBody {
    non_field_errors: Vec<String>,
}

/// Asks the server `connection` leads to for the API Token of `username`.
pub async fn fetch_api_token(
    connection: &ConnectionSettings,
    username: &str,
    password: &str,
    code: Option<&str>,
) -> Result<String, InstanceError> {
    let base_url = connection.address.trim_end_matches('/');
    let request = build_http_client(connection)?
        .post(format!("{base_url}{TOKEN_PATH}"))
        .header(ACCEPT, "application/json")
        .json(&TokenRequest {
            username,
            password,
            code,
        });
    let answer: TokenAnswer = transport::send_json(
        request,
        connection,
        |refusal| map_refusal(refusal, base_url),
        "Paperless-ngx",
    )
    .await?;
    Ok(answer.token)
}

fn map_refusal(refusal: Refusal, base_url: &str) -> InstanceError {
    if refusal.status == StatusCode::BAD_REQUEST {
        if let Ok(body) = serde_json::from_str::<RefusalBody>(&refusal.body) {
            let says = |text: &str| body.non_field_errors.iter().any(|error| error == text);
            let code = if says("MFA code is required") {
                CODE_REQUIRED
            } else if says("Invalid MFA code") {
                WRONG_CODE
            } else {
                WRONG_CREDENTIALS
            };
            return InstanceError::Unauthorized {
                code: Some(code.to_owned()),
                message: None,
            };
        }
    }
    let host = url::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    map_status(
        refusal.status,
        &refusal.body,
        refusal.retry_after_secs,
        &host,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server(answer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(answer)
            .mount(&server)
            .await;
        server
    }

    async fn refusal(answer: ResponseTemplate) -> InstanceError {
        let server = server(answer).await;
        fetch_api_token(&server.uri().as_str().into(), "anna", "pw", None)
            .await
            .unwrap_err()
    }

    #[tokio::test]
    async fn sends_the_credentials_and_answers_the_token() {
        for (code, body) in [
            (None, json!({"username": "anna", "password": " pw "})),
            (
                Some("123456"),
                json!({"username": "anna", "password": " pw ", "code": "123456"}),
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(TOKEN_PATH))
                .and(body_json(body))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "tok-1"})))
                .mount(&server)
                .await;
            let token = fetch_api_token(
                &format!("{}/", server.uri()).as_str().into(),
                "anna",
                " pw ",
                code,
            )
            .await;
            assert_eq!(token.unwrap(), "tok-1");
        }
    }

    #[tokio::test]
    async fn refused_credentials_are_told_apart_by_their_text() {
        for (text, code) in [
            ("MFA code is required", CODE_REQUIRED),
            ("Invalid MFA code", WRONG_CODE),
            (
                "Unable to log in with provided credentials.",
                WRONG_CREDENTIALS,
            ),
            // Django translates this one.
            (
                "Die Anmeldung mit den angegebenen Zugangsdaten ist nicht möglich.",
                WRONG_CREDENTIALS,
            ),
        ] {
            let error = refusal(
                ResponseTemplate::new(400).set_body_json(json!({"non_field_errors": [text]})),
            )
            .await;
            assert_eq!(error.code(), Some(code), "{text}");
        }
    }

    #[tokio::test]
    async fn other_refusals_are_not_wrong_credentials() {
        let host =
            refusal(ResponseTemplate::new(400).set_body_string("<h1>Bad Request (400)</h1>")).await;
        assert!(
            matches!(&host, InstanceError::HostNotAllowed { host } if host == "127.0.0.1"),
            "{host:?}"
        );
        // Paperless-ngx 3.x allows 5 attempts a minute.
        let limited = refusal(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "42")
                .set_body_json(json!({"detail": "Request was throttled."})),
        )
        .await;
        assert_eq!(
            limited,
            InstanceError::RateLimited {
                retry_after_secs: Some(42)
            }
        );
        let field =
            refusal(ResponseTemplate::new(400).set_body_json(json!({"username": ["Required."]})))
                .await;
        assert!(matches!(field, InstanceError::Other(_)), "{field:?}");
    }
}
