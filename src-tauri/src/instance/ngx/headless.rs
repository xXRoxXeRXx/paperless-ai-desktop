//! The sign-in for apps of Paperless-ngx 3.0 and newer (django-allauth "headless", under
//! `/api/auth/headless/`): which identity providers it knows, and the exchange of a provider's
//! `id_token` for the user's API Token. Checked against 3.5.1.
//!
//! Unlike the rest of the API, its answers are `{"status": …, "data": …, "meta": …}`, so a 401 or 403
//! without `status` comes from a proxy.

use super::super::connection::ConnectionSettings;
use super::super::http::build_http_client;
use super::super::transport::{self, Refusal};
use super::super::InstanceError;
use super::map_status;
use crate::identity_provider::https_url;
use reqwest::header::{ACCEPT, COOKIE, LOCATION, REFERER, SET_COOKIE};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

const APP: &str = "/api/auth/headless/app/v1";
const BROWSER: &str = "/api/auth/headless/browser/v1";

/// The wait for what the sign-in works without: the list of providers and the scope.
const OPTIONAL_TIMEOUT: Duration = Duration::from_secs(10);

/// Paperless-ngx does not take the `id_token`, e.g. because it was issued for another client.
pub const TOKEN_REFUSED: &str = "id_token_refused";
/// The user is unknown to Paperless-ngx, and it adds nobody without a form.
pub const NO_ACCOUNT: &str = "sign_up_required";
/// The two-factor code is wrong; another try is possible.
pub const WRONG_CODE: &str = "incorrect_code";
/// The sign-in that waited for the code is gone.
pub const EXPIRED: &str = "sign_in_expired";

/// An OpenID Connect provider the administrator set up in Paperless-ngx.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsoProvider {
    pub id: String,
    /// The name the administrator gave it.
    pub name: String,
    /// The client Paperless-ngx is at the provider. The app signs in as the same one, because
    /// Paperless-ngx takes only an `id_token` issued for it.
    pub client_id: String,
    /// The discovery document; always `https://`.
    pub configuration_url: Url,
}

/// What the Instance answers to an `id_token`. No `Debug`: both are secrets.
pub enum TokenAnswer {
    ApiToken(String),
    /// The user has two-factor authentication: the code goes with this session to
    /// [`confirm_code`].
    CodeRequired {
        session: String,
    },
}

#[derive(Deserialize)]
struct ProviderEntry {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    flows: Vec<String>,
    client_id: Option<String>,
    openid_configuration_url: Option<String>,
}

impl ProviderEntry {
    fn usable(self) -> Option<SsoProvider> {
        if self.id.is_empty() || !self.flows.iter().any(|flow| flow == "provider_token") {
            return None;
        }
        let name = self.name.trim();
        Some(SsoProvider {
            name: if name.is_empty() { &self.id } else { name }.to_owned(),
            client_id: self.client_id.filter(|id| !id.is_empty())?,
            configuration_url: https_url(&self.openid_configuration_url?)?,
            id: self.id,
        })
    }
}

fn base_url(connection: &ConnectionSettings) -> &str {
    connection.address.trim_end_matches('/')
}

/// The providers the Instance at `connection` lets apps sign in with. An Instance older than 3.0
/// answers with an error.
pub async fn providers(connection: &ConnectionSettings) -> Result<Vec<SsoProvider>, InstanceError> {
    let base = base_url(connection);
    let request = build_http_client(connection)?
        .get(format!("{base}{APP}/config"))
        .header(ACCEPT, "application/json")
        .timeout(OPTIONAL_TIMEOUT);
    let refused = |refusal: Refusal| other(&refusal, base);
    let answer: Value = transport::send_json(request, connection, refused, "Paperless-ngx").await?;
    let entries = answer["data"]["socialaccount"]["providers"].as_array();
    Ok(entries
        .into_iter()
        .flatten()
        .filter_map(|entry| ProviderEntry::deserialize(entry).ok()?.usable())
        .collect())
}

/// The scope the administrator set up for `provider`, so that Paperless-ngx gets the same claims (such
/// as groups) as when the user signs in there. It is in the address the Instance would send a browser
/// to; nothing follows it. `None` when the Instance does not say.
pub async fn scope(connection: &ConnectionSettings, provider: &SsoProvider) -> Option<String> {
    let base = base_url(connection);
    let http = build_http_client(connection).ok()?;
    let config = http
        .get(format!("{base}{BROWSER}/config"))
        .header(ACCEPT, "application/json")
        .timeout(OPTIONAL_TIMEOUT)
        .send()
        .await
        .ok()?;
    // Only for this one request; dropped with it.
    let cookies: Vec<&str> = config
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok()?.split(';').next())
        .collect();
    // `PAPERLESS_COOKIE_PREFIX` can come before the name.
    let csrf = cookies.iter().find_map(|cookie| {
        let (name, value) = cookie.split_once('=')?;
        name.ends_with("csrftoken").then_some(value)
    })?;
    let answer = http
        .post(format!("{base}{BROWSER}/auth/provider/redirect"))
        .timeout(OPTIONAL_TIMEOUT)
        .header(COOKIE, cookies.join("; "))
        // Django refuses an HTTPS POST without it.
        .header(REFERER, format!("{base}/"))
        .form(&[
            ("provider", provider.id.as_str()),
            ("process", "login"),
            ("callback_url", &format!("{base}/")),
            ("csrfmiddlewaretoken", csrf),
        ])
        .send()
        .await
        .ok()?;
    if !answer.status().is_redirection() {
        return None;
    }
    let location = Url::parse(answer.headers().get(LOCATION)?.to_str().ok()?).ok()?;
    let scope = location.query_pairs().find(|(name, _)| name == "scope")?.1;
    // The Instance answers problems with a redirect, too, but that one names no scope of OpenID.
    scope
        .split_whitespace()
        .any(|part| part == "openid")
        .then(|| scope.trim().to_owned())
}

/// Hands the `id_token` of `provider` to the Instance, which answers with the user's API Token (the
/// one they have, or a new one).
pub async fn sign_in(
    connection: &ConnectionSettings,
    provider: &SsoProvider,
    id_token: &str,
) -> Result<TokenAnswer, InstanceError> {
    let base = base_url(connection);
    let request = build_http_client(connection)?
        .post(format!("{base}{APP}/auth/provider/token"))
        .header(ACCEPT, "application/json")
        .json(&json!({
            "provider": provider.id,
            "process": "login",
            "token": { "client_id": provider.client_id, "id_token": id_token },
        }));
    let mut session = None;
    let answer = transport::send_json(
        request,
        connection,
        |refusal| match (refusal.status, body(&refusal)) {
            (StatusCode::UNAUTHORIZED, Some(answer)) => {
                if is_pending(&answer, "mfa_authenticate") {
                    session = answer["meta"]["session_token"].as_str().map(str::to_owned);
                }
                let sign_up = is_pending(&answer, "provider_signup");
                unauthorized(if sign_up { NO_ACCOUNT } else { TOKEN_REFUSED })
            }
            // Signing up is switched off.
            (StatusCode::FORBIDDEN, Some(_)) => unauthorized(NO_ACCOUNT),
            (StatusCode::BAD_REQUEST, Some(_)) => unauthorized(TOKEN_REFUSED),
            _ => other(&refusal, base),
        },
        "Paperless-ngx",
    )
    .await;
    match (answer, session) {
        (Err(_), Some(session)) => Ok(TokenAnswer::CodeRequired { session }),
        (answer, _) => api_token(&answer?).map(TokenAnswer::ApiToken),
    }
}

/// Finishes a sign-in that waits for the two-factor `code`: one from an authenticator app or a
/// recovery code.
pub async fn confirm_code(
    connection: &ConnectionSettings,
    session: &str,
    code: &str,
) -> Result<String, InstanceError> {
    let base = base_url(connection);
    let mut session =
        reqwest::header::HeaderValue::from_str(session).map_err(|_| unauthorized(EXPIRED))?;
    session.set_sensitive(true);
    let request = build_http_client(connection)?
        .post(format!("{base}{APP}/auth/2fa/authenticate"))
        .header(ACCEPT, "application/json")
        .header("x-session-token", session)
        .json(&json!({ "code": code }));
    let answer = transport::send_json(
        request,
        connection,
        |refusal| match (refusal.status, body(&refusal)) {
            (StatusCode::BAD_REQUEST, Some(_)) => unauthorized(WRONG_CODE),
            (StatusCode::UNAUTHORIZED | StatusCode::CONFLICT | StatusCode::GONE, Some(_)) => {
                unauthorized(EXPIRED)
            }
            _ => other(&refusal, base),
        },
        "Paperless-ngx",
    )
    .await?;
    api_token(&answer)
}

fn unauthorized(code: &str) -> InstanceError {
    InstanceError::Unauthorized {
        code: Some(code.to_owned()),
        message: None,
    }
}

/// The body of a refusal by the sign-in for apps; `None` when something else answered.
fn body(refusal: &Refusal) -> Option<Value> {
    let body: Value = serde_json::from_str(&refusal.body).ok()?;
    body["status"].is_number().then_some(body)
}

fn is_pending(answer: &Value, flow: &str) -> bool {
    answer["data"]["flows"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|entry| entry["id"] == flow && entry["is_pending"] == true)
}

fn api_token(answer: &Value) -> Result<String, InstanceError> {
    answer["meta"]["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| InstanceError::Other("Paperless-ngx sent no API Token".into()))
}

fn other(refusal: &Refusal, base_url: &str) -> InstanceError {
    let host = Url::parse(base_url)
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
    use crate::account::{confirm_ngx_sso, fetch_ngx_api_token_by_sso};
    use crate::account::{SignInFailure, SignInOutcome};
    use crate::identity_provider::ProviderSignIn;
    use crate::instance::mutual_tls::with_tls;
    use crate::instance::ProxyHeader;
    use wiremock::matchers::{body_json, body_string_contains, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// As recorded from 3.5.1, shortened.
    fn config(providers: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "status": 200,
            "data": {
                "account": { "login_methods": ["username"], "is_open_for_signup": false },
                "socialaccount": { "providers": providers },
                "mfa": { "supported_types": ["recovery_codes", "totp"] }
            }
        }))
    }

    fn entry(id: &str, discovery: &str) -> Value {
        json!({
            "id": id, "name": "Company Login", "flows": ["provider_redirect", "provider_token"],
            "client_id": "paperless", "openid_configuration_url": discovery
        })
    }

    fn token(token: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "status": 200, "data": { "user": { "id": 3 } },
            "meta": { "is_authenticated": true, "session_token": "s", "access_token": token }
        }))
    }

    fn refusal(status: u16, flows: Value) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_json(json!({
            "status": status, "data": { "flows": flows },
            "meta": { "is_authenticated": false, "session_token": "session-1" }
        }))
    }

    async fn answering(verb: &str, at: &str, answer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(answer)
            .mount(&server)
            .await;
        server
    }

    fn provider(discovery: &str) -> SsoProvider {
        SsoProvider {
            id: "keycloak".into(),
            name: "Company Login".into(),
            client_id: "paperless".into(),
            configuration_url: Url::parse(discovery).unwrap(),
        }
    }

    const DISCOVERY: &str = "https://auth.example/.well-known/openid-configuration";
    const CONFIG: &str = "/api/auth/headless/app/v1/config";
    const TOKEN: &str = "/api/auth/headless/app/v1/auth/provider/token";
    const CODE: &str = "/api/auth/headless/app/v1/auth/2fa/authenticate";

    #[tokio::test]
    async fn only_providers_the_app_can_use_are_listed() {
        let mut nameless = entry("authelia", DISCOVERY);
        nameless["name"] = json!(" ");
        let mut web_only = entry("web", DISCOVERY);
        web_only["flows"] = json!(["provider_redirect"]);
        // Not OpenID Connect: it names no discovery document.
        let google = json!({ "id": "google", "name": "Google", "flows": ["provider_token"], "client_id": "g" });
        let answer = config(json!([
            entry("keycloak", DISCOVERY),
            nameless,
            web_only,
            google,
            entry("plain", "http://auth.example/openid"),
            "nonsense"
        ]));
        let server = answering("GET", CONFIG, answer).await;
        let found = providers(&server.uri().as_str().into()).await.unwrap();
        let names: Vec<_> = found.iter().map(|p| (&*p.id, &*p.name)).collect();
        assert_eq!(
            names,
            [("keycloak", "Company Login"), ("authelia", "authelia")]
        );
        assert_eq!(found[0], provider(DISCOVERY));
    }

    #[tokio::test]
    async fn a_server_without_this_sign_in_lists_none() {
        for answer in [
            ResponseTemplate::new(404),
            ResponseTemplate::new(302).insert_header("location", "/accounts/login/"),
            ResponseTemplate::new(200).set_body_string("<html>"),
            ResponseTemplate::new(200).set_body_json(json!({ "data": {} })),
            config(json!([])),
        ] {
            let server = answering("GET", CONFIG, answer).await;
            let found = providers(&server.uri().as_str().into()).await;
            assert!(found.unwrap_or_default().is_empty());
        }
    }

    async fn scope_at(location: ResponseTemplate, cookie: &str) -> Option<String> {
        let server = answering(
            "GET",
            "/api/auth/headless/browser/v1/config",
            ResponseTemplate::new(200)
                .append_header("set-cookie", "other=1; Path=/")
                .append_header("set-cookie", format!("{cookie}=abc; Path=/; SameSite=Lax")),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/api/auth/headless/browser/v1/auth/provider/redirect"))
            .and(header("cookie", format!("other=1; {cookie}=abc")))
            .and(header("referer", format!("{}/", server.uri())))
            .and(body_string_contains("provider=keycloak"))
            .and(body_string_contains("csrfmiddlewaretoken=abc"))
            .respond_with(location)
            .mount(&server)
            .await;
        scope(&server.uri().as_str().into(), &provider(DISCOVERY)).await
    }

    #[tokio::test]
    async fn the_scope_is_the_one_the_instance_asks_for() {
        let to = |location: &str| ResponseTemplate::new(302).insert_header("location", location);
        let page = "https://auth.example/authorize?client_id=p&scope=profile+openid+groups&state=x";
        for cookie in ["csrftoken", "homecsrftoken"] {
            assert_eq!(
                scope_at(to(page), cookie).await.as_deref(),
                Some("profile openid groups")
            );
        }
        for answer in [
            to("https://auth.example/authorize"),
            to("https://auth.example/authorize?scope=other"),
            to("/accounts/login/"),
            ResponseTemplate::new(403),
            // Paperless-ngx cannot reach the provider.
            ResponseTemplate::new(500),
        ] {
            assert_eq!(scope_at(answer, "csrftoken").await, None);
        }
        assert_eq!(scope_at(to(page), "session").await, None);
    }

    #[tokio::test]
    async fn the_id_token_becomes_the_api_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN))
            .and(body_json(json!({
                "provider": "keycloak", "process": "login",
                "token": { "client_id": "paperless", "id_token": "id-1" }
            })))
            .respond_with(token("tok-1"))
            .mount(&server)
            .await;
        let answer = sign_in(&server.uri().as_str().into(), &provider(DISCOVERY), "id-1").await;
        assert!(matches!(answer, Ok(TokenAnswer::ApiToken(token)) if token == "tok-1"));
    }

    #[tokio::test]
    async fn every_refusal_of_the_id_token_is_told_apart() {
        let login = json!({ "id": "login" });
        let pending = |id: &str| json!([login, { "id": id, "is_pending": true }]);
        let invalid = ResponseTemplate::new(400).set_body_json(json!({
            "status": 400,
            "errors": [{ "message": "Invalid token.", "code": "invalid_token", "param": "token" }]
        }));
        for (answer, code) in [
            (invalid, Some(TOKEN_REFUSED)),
            (refusal(401, json!([login])), Some(TOKEN_REFUSED)),
            (refusal(401, pending("provider_signup")), Some(NO_ACCOUNT)),
            (
                ResponseTemplate::new(403).set_body_json(json!({ "status": 403 })),
                Some(NO_ACCOUNT),
            ),
            // Not from Paperless-ngx.
            (ResponseTemplate::new(401).set_body_string("no"), None),
        ] {
            let server = answering("POST", TOKEN, answer).await;
            let answer = sign_in(&server.uri().as_str().into(), &provider(DISCOVERY), "i").await;
            let Err(error) = answer else {
                panic!("{code:?}")
            };
            assert_eq!(error.code(), code);
            if code.is_none() {
                assert_eq!(error, InstanceError::ProxyRefused { status: 401 });
            }
        }
        let server = answering("POST", TOKEN, refusal(401, pending("mfa_authenticate"))).await;
        let answer = sign_in(&server.uri().as_str().into(), &provider(DISCOVERY), "i").await;
        assert!(
            matches!(answer, Ok(TokenAnswer::CodeRequired { session }) if session == "session-1")
        );
    }

    #[tokio::test]
    async fn the_two_factor_code_ends_the_sign_in() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(CODE))
            .and(header("x-session-token", "session-1"))
            .and(body_json(json!({ "code": "123456" })))
            .respond_with(token("tok-2"))
            .mount(&server)
            .await;
        let connection = server.uri().as_str().into();
        let answer = confirm_ngx_sso(&connection, "session-1", " 123456 ").await;
        assert_eq!(answer.unwrap(), "tok-2");

        use SignInFailure::{ProxyRefused, RateLimited, SsoExpired, WrongCode};
        let wrong =
            json!({ "status": 400, "errors": [{ "code": "incorrect_code", "param": "code" }] });
        for (answer, reason) in [
            (ResponseTemplate::new(400).set_body_json(wrong), WrongCode),
            (refusal(401, json!([])), SsoExpired),
            (refusal(409, json!([])), SsoExpired),
            (refusal(410, json!([])), SsoExpired),
            (ResponseTemplate::new(429), RateLimited),
            (ResponseTemplate::new(302), ProxyRefused),
        ] {
            let server = answering("POST", CODE, answer).await;
            let answer = confirm_ngx_sso(&server.uri().as_str().into(), "s", "1").await;
            assert_eq!(answer.unwrap_err(), SignInOutcome::failed(reason));
        }
    }

    /// The whole sign-in but the browser, behind a proxy that wants its header.
    #[tokio::test]
    async fn no_proxy_header_reaches_the_identity_provider() {
        let idp = MockServer::start().await;
        let idp_url = with_tls(&idp.uri()).await;
        let discovery = json!({
            "authorization_endpoint": format!("{idp_url}/authorize"),
            "token_endpoint": format!("{idp_url}/token")
        });
        for (verb, at, body) in [
            ("GET", "/openid", discovery),
            ("POST", "/token", json!({ "id_token": "id-1" })),
        ] {
            Mock::given(method(verb))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&idp)
                .await;
        }
        let instance = MockServer::start().await;
        let listed = config(json!([entry("keycloak", &format!("{idp_url}/openid"))]));
        for (verb, at, answer) in [("GET", CONFIG, listed), ("POST", TOKEN, token("tok-1"))] {
            Mock::given(method(verb))
                .and(path(at))
                .and(header("x-proxy-auth", "secret"))
                .respond_with(answer)
                .mount(&instance)
                .await;
        }
        let mut connection = ConnectionSettings::new(instance.uri());
        connection.secrets.proxy_headers = vec![ProxyHeader {
            name: "X-Proxy-Auth".into(),
            value: "secret".into(),
        }];

        let sign_in = ProviderSignIn::prepare(&connection, "keycloak")
            .await
            .unwrap();
        assert_eq!(sign_in.scope, "openid profile email");
        let page = sign_in.page("challenge", "state");
        assert!(page.starts_with(&format!("{idp_url}/authorize?")) && !page.contains("secret"));
        let token = fetch_ngx_api_token_by_sso(&connection, &sign_in, "c-1", "v-1").await;
        assert_eq!(token.unwrap(), "tok-1");

        let asked = idp.received_requests().await.unwrap();
        assert_eq!(asked.len(), 2);
        for request in asked {
            assert!(!request.headers.contains_key("x-proxy-auth"));
            assert!(!String::from_utf8_lossy(&request.body).contains("secret"));
        }
        for request in instance.received_requests().await.unwrap() {
            assert_eq!(request.headers["x-proxy-auth"], "secret");
        }

        assert_eq!(
            ProviderSignIn::prepare(&connection, "gone")
                .await
                .unwrap_err(),
            SignInOutcome::failed(SignInFailure::Other)
        );
    }
}
