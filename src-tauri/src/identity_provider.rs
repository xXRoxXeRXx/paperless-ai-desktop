//! The identity provider of a Paperless-ngx Instance (ADR-0012): the one server besides the Instance
//! that the client talks to, and only while the user signs in with single sign-on.
//!
//! - Only the addresses the Instance names, and those in the discovery document behind them.
//! - `https://` only, even if the Instance is on a local `http://` address. No redirects.
//! - Neither Proxy Headers nor the Client Certificate: they are for the Instance.
//! - The log gets the method, host and status of each request, never a path, query or body, and never
//!   the provider's text, which could repeat what was sent.

use crate::account::{self, SignInFailure, SignInOutcome};
use crate::instance::http::user_agent;
use crate::instance::ngx::headless::{self, SsoProvider};
use crate::instance::transport::{read_json, with_causes};
use crate::instance::ConnectionSettings;
use crate::single_sign_on::{clean_reason, REDIRECT_URI};
use reqwest::header::ACCEPT;
use reqwest::{RequestBuilder, StatusCode};
use serde::Deserialize;
use std::time::Duration;
use url::Url;

/// Why the identity provider was of no help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// It cannot be reached, or answers with a server error.
    Unreachable,
    /// It refuses the sign-in: its own text, else the status.
    Refused(String),
    /// Its answer is not the one of an OpenID Connect provider, or names an address without
    /// encryption, or there is no discovery document at its address.
    Unusable,
}

/// Where the discovery document says to sign in and to exchange the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub authorization: Url,
    pub token: Url,
}

// No `Debug` on what holds tokens.
#[derive(Deserialize)]
struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
}

#[derive(Deserialize)]
struct Tokens {
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct Refusal {
    error: Option<String>,
    error_description: Option<String>,
}

/// `text` as an address the client may talk to or open: encrypted, and without credentials in it.
pub fn https_url(text: &str) -> Option<Url> {
    Url::parse(text).ok().filter(|url| {
        url.scheme() == "https"
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// A sign-in at `provider`, ready for the browser.
#[derive(Debug, Clone)]
pub struct ProviderSignIn {
    pub provider: SsoProvider,
    pub endpoints: Endpoints,
    pub scope: String,
}

/// The scope when the Instance does not say which one the administrator set up.
const DEFAULT_SCOPE: &str = "openid profile email";

impl ProviderSignIn {
    /// Asks the Instance at `connection` about its provider `id`, and that provider for its addresses.
    pub async fn prepare(connection: &ConnectionSettings, id: &str) -> Result<Self, SignInOutcome> {
        let providers = headless::providers(connection)
            .await
            .map_err(account::ngx_sso_failure)?;
        let provider = providers
            .into_iter()
            .find(|provider| provider.id == id)
            .ok_or_else(|| SignInOutcome::failed(SignInFailure::Other))?;
        let client = IdentityProvider::new()?;
        let (endpoints, scope) = tokio::join!(
            client.discover(&provider),
            headless::scope(connection, &provider)
        );
        Ok(ProviderSignIn {
            endpoints: endpoints?,
            provider,
            scope: scope.unwrap_or_else(|| DEFAULT_SCOPE.to_owned()),
        })
    }

    /// The servers this sign-in goes to, for the user to check: the one with the sign-in page, and the
    /// one that gets the code when that is another. A name with special characters is in its ASCII form
    /// (`xn--…`), so that it cannot look like another name.
    pub fn hosts(&self) -> Vec<String> {
        let host = |url: &Url| {
            let host = url.host_str().unwrap_or_default();
            match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            }
        };
        let mut hosts = vec![
            host(&self.endpoints.authorization),
            host(&self.endpoints.token),
        ];
        hosts.dedup();
        hosts
    }

    /// The address the browser opens. It has the `challenge`, never the verifier.
    pub fn page(&self, challenge: &str, state: &str) -> String {
        let mut url = self.endpoints.authorization.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.provider.client_id)
            .append_pair("redirect_uri", REDIRECT_URI)
            .append_pair("scope", &self.scope)
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        url.into()
    }
}

impl From<ProviderError> for SignInOutcome {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::Unreachable | ProviderError::Unusable => {
                SignInOutcome::failed(SignInFailure::SsoProviderUnreachable)
            }
            ProviderError::Refused(reason) => SignInOutcome::Failed {
                reason: SignInFailure::SsoProviderRefused,
                message: Some(reason),
            },
        }
    }
}

pub struct IdentityProvider {
    http: reqwest::Client,
}

impl IdentityProvider {
    pub fn new() -> Result<Self, ProviderError> {
        let builder = reqwest::Client::builder()
            .user_agent(user_agent())
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20));
        #[cfg(test)]
        let builder = builder.tls_certs_merge([crate::instance::mutual_tls::authority().root()]);
        let http = builder.build().map_err(|_| ProviderError::Unusable)?;
        Ok(IdentityProvider { http })
    }

    /// Reads the discovery document of `provider`. Nobody has signed in yet, so a redirect or a 4xx is
    /// no [`ProviderError::Refused`]: the address of the document is wrong.
    pub async fn discover(&self, provider: &SsoProvider) -> Result<Endpoints, ProviderError> {
        let request = self.http.get(provider.configuration_url.clone());
        let answer: Discovery = send(request).await.map_err(|error| match error {
            ProviderError::Refused(_) => ProviderError::Unusable,
            error => error,
        })?;
        let endpoint = |text: &str| https_url(text).ok_or(ProviderError::Unusable);
        Ok(Endpoints {
            authorization: endpoint(&answer.authorization_endpoint)?,
            token: endpoint(&answer.token_endpoint)?,
        })
    }

    /// Exchanges the one-time `code` for the `id_token`; the `verifier` proves that this app began the
    /// sign-in.
    pub async fn id_token(
        &self,
        token_endpoint: &Url,
        client_id: &str,
        code: &str,
        verifier: &str,
    ) -> Result<String, ProviderError> {
        let request = self.http.post(token_endpoint.clone()).form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("redirect_uri", REDIRECT_URI),
            ("code_verifier", verifier),
        ]);
        let answer: Tokens = send(request).await?;
        answer
            .id_token
            .filter(|token| !token.is_empty())
            .ok_or(ProviderError::Unusable)
    }
}

async fn send<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, ProviderError> {
    let (http, request) = request.header(ACCEPT, "application/json").build_split();
    let request = request.map_err(|_| ProviderError::Unusable)?;
    let call = format!(
        "{} at the identity provider {}",
        request.method(),
        request.url().host_str().unwrap_or_default()
    );
    let response = http.execute(request).await.map_err(|error| {
        log::warn!("{call}: {}", with_causes(error));
        ProviderError::Unreachable
    })?;
    let status = response.status();
    log::debug!("{call} -> {}", status.as_u16());
    if status.is_success() {
        return read_json(response).await.ok_or(ProviderError::Unusable);
    }
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderError::Unreachable);
    }
    let refusal: Option<Refusal> = read_json(response).await;
    let reason = refusal.and_then(|refusal| {
        clean_reason(refusal.error_description).or_else(|| clean_reason(refusal.error))
    });
    Err(ProviderError::Refused(
        reason.unwrap_or_else(|| format!("HTTP {}", status.as_u16())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::mutual_tls::with_tls;
    use serde_json::json;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn provider(base: &str) -> SsoProvider {
        SsoProvider {
            id: "keycloak".into(),
            name: "Keycloak".into(),
            client_id: "paperless".into(),
            configuration_url: Url::parse(&format!("{base}/discovery")).unwrap(),
        }
    }

    async fn answering(path_: &str, answer: ResponseTemplate) -> (MockServer, String) {
        let server = MockServer::start().await;
        Mock::given(path(path_))
            .respond_with(answer)
            .mount(&server)
            .await;
        let url = with_tls(&server.uri()).await;
        (server, url)
    }

    #[test]
    fn only_encrypted_addresses_are_used() {
        assert!(https_url("https://auth.example.com/x?y=1").is_some());
        for refused in [
            "",
            "auth.example.com",
            "http://auth.example.com",
            "http://192.168.1.5",
            "https://user:pw@auth.example.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(https_url(refused).is_none(), "{refused}");
        }
    }

    #[test]
    fn the_user_sees_every_server_of_the_sign_in() {
        let hosts = |authorization: &str, token: &str| {
            ProviderSignIn {
                provider: provider("https://auth.example"),
                endpoints: Endpoints {
                    authorization: Url::parse(authorization).unwrap(),
                    token: Url::parse(token).unwrap(),
                },
                scope: DEFAULT_SCOPE.into(),
            }
            .hosts()
        };
        assert_eq!(
            hosts("https://auth.example/a?x=1", "https://auth.example:443/t"),
            ["auth.example"]
        );
        assert_eq!(
            hosts("https://auth.example/a", "https://auth.example:8443/t"),
            ["auth.example", "auth.example:8443"]
        );
        // With a Cyrillic "a".
        assert_eq!(
            hosts("https://\u{430}uth.example/a", "https://evil.example/t"),
            ["xn--uth-5cd.example", "evil.example"]
        );
    }

    #[tokio::test]
    async fn the_discovery_document_names_the_endpoints() {
        let document = |authorization: &str, token: &str| {
            ResponseTemplate::new(200).set_body_json(json!({
                "authorization_endpoint": authorization, "token_endpoint": token, "issuer": "x"
            }))
        };
        let (secure, plain) = ("https://a.example/authorize", "http://a.example/token");
        for (answer, expected) in [
            (document(secure, "https://a.example/token"), None),
            (document(secure, plain), Some(ProviderError::Unusable)),
            (document(plain, secure), Some(ProviderError::Unusable)),
            (
                ResponseTemplate::new(200).set_body_string("<html>"),
                Some(ProviderError::Unusable),
            ),
            (
                ResponseTemplate::new(302).insert_header("location", secure),
                Some(ProviderError::Unusable),
            ),
            (
                ResponseTemplate::new(404).set_body_json(json!({ "error": "not_found" })),
                Some(ProviderError::Unusable),
            ),
            (ResponseTemplate::new(503), Some(ProviderError::Unreachable)),
        ] {
            let (_server, url) = answering("/discovery", answer).await;
            let found = IdentityProvider::new()
                .unwrap()
                .discover(&provider(&url))
                .await;
            assert_eq!(found.as_ref().err(), expected.as_ref());
            if let Ok(found) = found {
                assert_eq!(found.authorization.as_str(), secure);
                assert_eq!(found.token.as_str(), "https://a.example/token");
            }
        }
    }

    #[tokio::test]
    async fn plain_http_is_never_asked() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let found = IdentityProvider::new()
            .unwrap()
            .discover(&provider(&server.uri()))
            .await;
        assert!(found.is_err());
    }

    #[tokio::test]
    async fn the_code_and_the_verifier_become_the_id_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("client_id=paperless"))
            .and(body_string_contains("code=c-1"))
            .and(body_string_contains("code_verifier=v-1"))
            .and(body_string_contains(
                "redirect_uri=io.github.xxroxxerxx.paperlessai%3A%2Foauth%2Fcallback",
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "id_token": "id-1", "access_token": "a" })),
            )
            .mount(&server)
            .await;
        let url = with_tls(&server.uri()).await;
        let endpoint = Url::parse(&format!("{url}/token")).unwrap();
        let token = IdentityProvider::new()
            .unwrap()
            .id_token(&endpoint, "paperless", "c-1", "v-1")
            .await;
        assert_eq!(token.unwrap(), "id-1");
    }

    #[tokio::test]
    async fn a_refused_code_has_the_text_of_the_provider() {
        for (answer, expected) in [
            (
                ResponseTemplate::new(401).set_body_json(
                    json!({ "error": "invalid_client", "error_description": "Client\nsecret missing" }),
                ),
                ProviderError::Refused("Client secret missing".into()),
            ),
            (
                ResponseTemplate::new(400).set_body_json(json!({ "error": "invalid_grant" })),
                ProviderError::Refused("invalid_grant".into()),
            ),
            (
                ResponseTemplate::new(400).set_body_string("nope"),
                ProviderError::Refused("HTTP 400".into()),
            ),
            (
                ResponseTemplate::new(200).set_body_json(json!({ "access_token": "a" })),
                ProviderError::Unusable,
            ),
        ] {
            let (_server, url) = answering("/token", answer).await;
            let endpoint = Url::parse(&format!("{url}/token")).unwrap();
            let refused = IdentityProvider::new()
                .unwrap()
                .id_token(&endpoint, "paperless", "c", "v")
                .await;
            assert_eq!(refused.unwrap_err(), expected);
        }
    }
}
