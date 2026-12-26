//! Single sign-on in the system browser: the app opens a sign-in page and waits; the browser returns to
//! [`REDIRECT_URI`] with a one-time code, which only the holder of the PKCE verifier can exchange. For
//! Paperless-AI ≥ 4.10 (ADR-0011) the page is the Instance's, and the code becomes an API Key. For
//! Paperless-ngx ≥ 3.0 (ADR-0012) it is the one of an identity provider ([`ProviderSignIn`]).
//!
//! At most one sign-in waits. Its verifier, `state` and code live in memory only and are never logged:
//! neither is an address that was opened or came back.

use crate::account::SignInFailure;
use crate::identity_provider::ProviderSignIn;
use crate::instance::address::normalise_url;
use crate::instance::{ConnectionSettings, SingleSignOnOffer};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::oneshot;
use url::{Host, Url};

/// The URL scheme the system hands to this app; `tauri.conf.json` registers it.
pub const SCHEME: &str = "io.github.xxroxxerxx.paperlessai";

/// Where the browser returns to. The same as in the mobile app. Administrators enter it in
/// Paperless-AI or at their identity provider, which compare it exactly, so it must never change.
pub const REDIRECT_URI: &str = "io.github.xxroxxerxx.paperlessai:/oauth/callback";

/// What Paperless-AI sends when the user presses Cancel on its confirmation page.
const CANCELLED_TEXT: &str = "The sign-in was cancelled";

/// The most characters of the Instance's own text that are shown and logged.
const REASON_MAX_CHARS: usize = 300;

/// The system browser and the way back from it.
pub trait SystemBrowser: Send + Sync {
    /// Makes sure that the system hands [`SCHEME`] to this app. May take a moment.
    fn prepare_return(&self) -> Result<(), String>;

    fn open(&self, url: &str) -> Result<(), String>;
}

/// Whether the app offers single sign-on at `url`, whose Instance offers it to apps. Over plain HTTP
/// only for an IP address: the browser looks a name up itself, where the app cannot check that
/// it is still in the user's network ([`crate::instance::address`]).
pub fn offer(url: &str, encrypted: bool) -> SingleSignOnOffer {
    let is_ip = || {
        Url::parse(url)
            .is_ok_and(|url| matches!(url.host(), Some(Host::Ipv4(_)) | Some(Host::Ipv6(_))))
    };
    if encrypted || is_ip() {
        SingleSignOnOffer::Offered
    } else {
        SingleSignOnOffer::NeedsHttps
    }
}

/// Who signs in where.
#[derive(Clone)]
pub struct SignInTarget {
    /// The Account the user signs in to again.
    pub account_id: Option<i64>,
    pub connection: ConnectionSettings,
    pub device_name: String,
    /// The identity provider of a Paperless-ngx Instance; `None` signs in to Paperless-AI.
    pub provider: Option<ProviderSignIn>,
}

/// A sign-in the browser returned from: everything the exchange for an API Key needs.
pub struct Returned {
    pub target: SignInTarget,
    pub code: String,
    pub verifier: String,
}

/// How waiting for the browser ended, or why the browser is not open yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BrowserAnswer {
    /// The user has to check the servers of the identity provider first;
    /// [`SingleSignOn::take_held`] has the sign-in.
    Confirm { hosts: Vec<String> },
    /// The code is there; [`SingleSignOn::take_returned`] has it.
    Returned,
    /// The user stopped waiting in the app, or started another sign-in.
    Stopped,
    /// There is no code. `message` is the Instance's own text, when it sent one.
    Failed {
        reason: SignInFailure,
        message: Option<String>,
    },
}

impl BrowserAnswer {
    fn failed(reason: SignInFailure) -> Self {
        BrowserAnswer::Failed {
            reason,
            message: None,
        }
    }
}

struct Waiting {
    target: SignInTarget,
    verifier: String,
    state: String,
    /// The page of the Instance, to open it again.
    page: String,
    answer: oneshot::Sender<BrowserAnswer>,
}

/// Names a sign-in from [`SingleSignOn::begin`] on, before it waits for the browser.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Attempt(u64);

#[derive(Default)]
struct State {
    /// Counts the sign-ins begun and stopped: only the latest one may open the browser.
    attempt: u64,
    /// The sign-in the user has not confirmed yet.
    held: Option<SignInTarget>,
    waiting: Option<Waiting>,
    returned: Option<Returned>,
}

/// The sign-in that waits for the browser, as Tauri state.
#[derive(Clone)]
pub struct SingleSignOn {
    browser: Arc<dyn SystemBrowser>,
    state: Arc<Mutex<State>>,
}

impl SingleSignOn {
    pub fn new(browser: Arc<dyn SystemBrowser>) -> Self {
        SingleSignOn {
            browser,
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// The user starts a sign-in; one that was still waiting ends as [`BrowserAnswer::Stopped`].
    pub fn begin(&self) -> Attempt {
        let mut current = self.state();
        *current = State {
            attempt: current.attempt + 1,
            ..State::default()
        };
        Attempt(current.attempt)
    }

    /// Keeps the sign-in `target` at an identity provider until the user has checked its servers. The
    /// Instance is not asked again after that, so it cannot name others then.
    pub fn hold(&self, attempt: Attempt, target: SignInTarget) -> BrowserAnswer {
        let mut current = self.state();
        match &target.provider {
            Some(provider) if Attempt(current.attempt) == attempt => {
                let hosts = provider.hosts();
                current.held = Some(target);
                BrowserAnswer::Confirm { hosts }
            }
            _ => BrowserAnswer::Stopped,
        }
    }

    /// The sign-in the user has confirmed, once; `None` when they stopped it.
    pub fn take_held(&self) -> Option<(Attempt, SignInTarget)> {
        let mut current = self.state();
        let target = current.held.take()?;
        Some((Attempt(current.attempt), target))
    }

    /// Opens the sign-in page and waits until the browser returns or the user stops. When the user
    /// stopped since `attempt` began, the browser stays closed.
    pub async fn sign_in(&self, attempt: Attempt, target: SignInTarget) -> BrowserAnswer {
        let (Some(verifier), Some(state)) = (random_text(), random_text()) else {
            log::warn!("single sign-on: the system gives no random numbers");
            return BrowserAnswer::failed(SignInFailure::Other);
        };
        let Some(page) = sign_in_page(&target, &verifier, &state) else {
            return BrowserAnswer::failed(SignInFailure::Other);
        };
        let instance_url = target.connection.address.clone();
        let (answer, answered) = oneshot::channel();
        {
            let mut current = self.state();
            if Attempt(current.attempt) != attempt {
                return BrowserAnswer::Stopped;
            }
            current.waiting = Some(Waiting {
                target,
                verifier,
                state: state.clone(),
                page: page.clone(),
                answer,
            });
        }
        log::info!("single sign-on at {instance_url}: opening the browser");
        if !self.open(&state, page, true).await {
            let mut current = self.state();
            if current.waiting.as_ref().is_some_and(|w| w.state == state) {
                current.waiting = None;
                return BrowserAnswer::failed(SignInFailure::BrowserUnavailable);
            }
        }
        let answer = answered.await.unwrap_or(BrowserAnswer::Stopped);
        match &answer {
            // The text of an identity provider stays out of the log.
            BrowserAnswer::Failed {
                reason: reason @ SignInFailure::SsoProviderRefused,
                ..
            } => log::info!("single sign-on at {instance_url}: {reason:?}"),
            answer => log::info!("single sign-on at {instance_url}: {answer:?}"),
        }
        answer
    }

    /// Opens the page of the waiting sign-in once more. False only when the browser does not open: a
    /// sign-in that is still being prepared opens it by itself, and a stopped one no longer needs it.
    pub async fn open_again(&self) -> bool {
        let waiting = self
            .state()
            .waiting
            .as_ref()
            .map(|waiting| (waiting.state.clone(), waiting.page.clone()));
        match waiting {
            Some((state, page)) => self.open(&state, page, false).await,
            None => true,
        }
    }

    fn waits_with(&self, state: &str) -> bool {
        let current = self.state();
        current.waiting.as_ref().is_some_and(|w| w.state == state)
    }

    /// Opens the `page` of the sign-in with `state`, unless the user stops it before that. False when
    /// it cannot open. The error texts stay out of the log: they can contain the address.
    async fn open(&self, state: &str, page: String, prepare: bool) -> bool {
        let browser = self.browser.clone();
        let (sso, state) = (self.clone(), state.to_owned());
        let opened = tokio::task::spawn_blocking(move || {
            if prepare && browser.prepare_return().is_err() {
                log::warn!(
                    "single sign-on: the system does not hand the return address to the app"
                );
                return false;
            }
            // Preparing takes a moment, in which the user can press Cancel.
            if !sso.waits_with(&state) {
                return true;
            }
            let opened = browser.open(&page).is_ok();
            if !opened {
                log::warn!("single sign-on: the browser cannot be opened");
            }
            opened
        });
        opened.await.unwrap_or(false)
    }

    /// The user stops waiting: a browser that returns later is ignored.
    pub fn stop(&self) {
        self.begin();
    }

    /// The system handed `url` to the app. Only the answer to the waiting sign-in, told by its
    /// `state`, has an effect; anything else is ignored and that sign-in goes on waiting.
    pub fn on_callback(&self, url: &str) {
        if !self.accept(url) {
            log::info!("single sign-on: ignored a return that no sign-in waits for");
        }
    }

    fn accept(&self, url: &str) -> bool {
        let Some(callback) = Callback::parse(url) else {
            return false;
        };
        let mut current = self.state();
        if !current
            .waiting
            .as_ref()
            .is_some_and(|waiting| waiting.state == callback.state)
        {
            return false;
        }
        let Some(waiting) = current.waiting.take() else {
            return false;
        };
        let answer = match callback.answer {
            Ok(code) => {
                current.returned = Some(Returned {
                    target: waiting.target,
                    code,
                    verifier: waiting.verifier,
                });
                BrowserAnswer::Returned
            }
            Err((error, description)) if waiting.target.provider.is_some() => {
                provider_refusal(error, description)
            }
            Err((error, description)) => refusal(&error, description),
        };
        drop(current);
        let _ = waiting.answer.send(answer);
        true
    }

    /// The sign-in the browser returned from, once.
    pub fn take_returned(&self) -> Option<Returned> {
        self.state().returned.take()
    }
}

/// Whether the system started the app with `arg` because of its URL scheme.
pub fn is_callback(arg: &str) -> bool {
    arg.get(..SCHEME.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(SCHEME))
        && arg[SCHEME.len()..].starts_with(':')
}

/// The query of a return to [`REDIRECT_URI`].
struct Callback {
    state: String,
    /// The one-time code, or `error` and `error_description`.
    answer: Result<String, (String, Option<String>)>,
}

impl Callback {
    /// `None` for another address, or one without `state` or without an answer.
    fn parse(url: &str) -> Option<Self> {
        let url = Url::parse(url).ok()?;
        let expected = Url::parse(REDIRECT_URI).ok()?;
        if url.scheme() != expected.scheme() || url.has_host() || url.path() != expected.path() {
            return None;
        }
        let value = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
                .filter(|value| !value.is_empty())
        };
        let answer = match (value("error"), value("code")) {
            (Some(error), _) => Err((error, value("error_description"))),
            (None, Some(code)) => Ok(code),
            (None, None) => return None,
        };
        Some(Callback {
            state: value("state")?,
            answer,
        })
    }
}

fn refusal(error: &str, description: Option<String>) -> BrowserAnswer {
    match error {
        "access_denied" if description.as_deref() == Some(CANCELLED_TEXT) => {
            BrowserAnswer::failed(SignInFailure::SsoCancelled)
        }
        "access_denied" => BrowserAnswer::Failed {
            reason: SignInFailure::SsoRefused,
            message: clean_reason(description),
        },
        "temporarily_unavailable" => BrowserAnswer::failed(SignInFailure::SsoProviderUnreachable),
        _ => BrowserAnswer::failed(SignInFailure::Other),
    }
}

/// What the `error` of an identity provider means (OpenID Connect).
fn provider_refusal(error: String, description: Option<String>) -> BrowserAnswer {
    let description = clean_reason(description);
    match error.as_str() {
        "access_denied" if description.is_none() => {
            BrowserAnswer::failed(SignInFailure::SsoCancelled)
        }
        "temporarily_unavailable" | "server_error" => {
            BrowserAnswer::failed(SignInFailure::SsoProviderUnreachable)
        }
        _ => BrowserAnswer::Failed {
            reason: SignInFailure::SsoProviderRefused,
            message: description.or_else(|| clean_reason(Some(error))),
        },
    }
}

/// The text of a server as one short line; `None` when nothing is left.
pub fn clean_reason(text: Option<String>) -> Option<String> {
    let line: String = text?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(REASON_MAX_CHARS)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// 32 random bytes as 43 characters, as PKCE wants them.
fn random_text() -> Option<String> {
    let mut bytes = [0u8; 32];
    aws_lc_rs::rand::fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The address the browser opens. It has the challenge, never the verifier.
fn sign_in_page(target: &SignInTarget, verifier: &str, state: &str) -> Option<String> {
    if let Some(provider) = &target.provider {
        return Some(provider.page(&challenge(verifier), state));
    }
    let base = normalise_url(&target.connection.address);
    let mut url = Url::parse(&format!("{base}/api/auth/oidc/login")).ok()?;
    url.query_pairs_mut()
        .append_pair("app", "1")
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("code_challenge", &challenge(verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("device_name", &target.device_name);
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};

    const URL: &str = "https://paperless.example.com";

    #[derive(Default)]
    struct FakeBrowser {
        opened: Mutex<Vec<String>>,
        no_browser: AtomicBool,
        no_return: AtomicBool,
        /// Called while the return is being prepared.
        while_preparing: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl SystemBrowser for FakeBrowser {
        fn prepare_return(&self) -> Result<(), String> {
            if let Some(action) = self.while_preparing.lock().unwrap().take() {
                action();
            }
            match self.no_return.load(Ordering::SeqCst) {
                true => Err("xdg-mime is missing".into()),
                false => Ok(()),
            }
        }

        fn open(&self, url: &str) -> Result<(), String> {
            if self.no_browser.load(Ordering::SeqCst) {
                return Err(format!("cannot open {url}"));
            }
            self.opened.lock().unwrap().push(url.to_owned());
            Ok(())
        }
    }

    fn target() -> SignInTarget {
        SignInTarget {
            account_id: Some(7),
            connection: URL.into(),
            device_name: "Büro & Co".into(),
            provider: None,
        }
    }

    fn setup() -> (Arc<FakeBrowser>, SingleSignOn) {
        let browser = Arc::new(FakeBrowser::default());
        (browser.clone(), SingleSignOn::new(browser))
    }

    async fn start(
        browser: &FakeBrowser,
        sso: &SingleSignOn,
    ) -> (
        tokio::task::JoinHandle<BrowserAnswer>,
        HashMap<String, String>,
    ) {
        let (waiting, page) = start_with(target(), browser, sso).await;
        assert_eq!(page.path(), "/api/auth/oidc/login");
        (waiting, page.query_pairs().into_owned().collect())
    }

    /// Starts a sign-in and answers it with the page the browser opened.
    async fn start_with(
        target: SignInTarget,
        browser: &FakeBrowser,
        sso: &SingleSignOn,
    ) -> (tokio::task::JoinHandle<BrowserAnswer>, Url) {
        let before = browser.opened.lock().unwrap().len();
        let waiting = tokio::spawn({
            let sso = sso.clone();
            async move { sso.sign_in(sso.begin(), target).await }
        });
        loop {
            if let Some(page) = browser.opened.lock().unwrap().get(before) {
                return (waiting, Url::parse(page).unwrap());
            }
            tokio::task::yield_now().await;
        }
    }

    fn callback(query: &[(&str, &str)]) -> String {
        let mut url = Url::parse(REDIRECT_URI).unwrap();
        url.query_pairs_mut().extend_pairs(query);
        url.into()
    }

    #[test]
    fn the_return_address_is_the_registered_one_and_never_changes() {
        assert_eq!(
            REDIRECT_URI,
            "io.github.xxroxxerxx.paperlessai:/oauth/callback"
        );
        assert!(is_callback(REDIRECT_URI));
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(
            config["plugins"]["deep-link"]["desktop"]["schemes"],
            serde_json::json!([SCHEME])
        );
    }

    #[test]
    fn a_file_is_not_a_callback() {
        for arg in [
            "",
            "--send",
            "C:\\scan.pdf",
            "ü",
            "io.github.xxroxxerxx.paperlessai",
            "io.github.xxroxxerxx.paperlessai.pdf",
        ] {
            assert!(!is_callback(arg), "{arg}");
        }
        assert!(is_callback(
            "IO.github.xxroxxerxx.paperlessai:/oauth/callback"
        ));
    }

    #[test]
    fn plain_http_only_with_an_ip_address() {
        use SingleSignOnOffer::{NeedsHttps, Offered};
        assert_eq!(offer("https://docs.example.com", true), Offered);
        assert_eq!(offer("http://192.168.1.5:3000", false), Offered);
        assert_eq!(offer("http://[fd00::1]:3000", false), Offered);
        assert_eq!(offer("http://nas.local:3000", false), NeedsHttps);
        assert_eq!(offer("http://nas", false), NeedsHttps);
    }

    #[tokio::test]
    async fn the_browser_returns_with_a_code() {
        let (browser, sso) = setup();
        let (waiting, page) = start(&browser, &sso).await;
        assert_eq!(page["app"], "1");
        assert_eq!(page["redirect_uri"], REDIRECT_URI);
        assert_eq!(page["code_challenge_method"], "S256");
        assert_eq!(page["device_name"], "Büro & Co");
        assert_eq!(page.len(), 6, "nothing else, above all not the verifier");

        sso.on_callback(&callback(&[("code", "c-1"), ("state", &page["state"])]));
        assert_eq!(waiting.await.unwrap(), BrowserAnswer::Returned);
        let returned = sso.take_returned().unwrap();
        assert_eq!(returned.code, "c-1");
        assert_eq!(returned.target.account_id, Some(7));
        assert_eq!(returned.verifier.len(), 43);
        assert_eq!(challenge(&returned.verifier), page["code_challenge"]);
        assert!(sso.take_returned().is_none(), "only once");
    }

    #[test]
    fn the_challenge_is_the_one_of_rfc_7636() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[tokio::test]
    async fn only_the_answer_with_its_state_ends_the_wait() {
        let (browser, sso) = setup();
        sso.on_callback(&callback(&[("code", "early"), ("state", "x")]));
        assert!(sso.take_returned().is_none());

        let (waiting, page) = start(&browser, &sso).await;
        let state = &page["state"];
        for ignored in [
            callback(&[("code", "c"), ("state", "wrong")]),
            callback(&[("code", "c")]),
            callback(&[("error", "access_denied")]),
            callback(&[("error", "access_denied"), ("state", "wrong")]),
            callback(&[("state", state)]),
            format!("{SCHEME}:/other?code=c&state={state}"),
            format!("{SCHEME}://oauth/callback?code=c&state={state}"),
            format!("https://example.com/oauth/callback?code=c&state={state}"),
        ] {
            sso.on_callback(&ignored);
            assert!(!waiting.is_finished(), "{ignored}");
            assert!(sso.take_returned().is_none(), "{ignored}");
        }
        sso.on_callback(&callback(&[("code", "right"), ("state", state)]));
        // Too late to replace the first answer.
        sso.on_callback(&callback(&[("code", "second"), ("state", state)]));
        assert_eq!(waiting.await.unwrap(), BrowserAnswer::Returned);
        assert_eq!(sso.take_returned().unwrap().code, "right");
    }

    #[tokio::test]
    async fn every_refusal_has_its_answer() {
        use SignInFailure::{Other, SsoCancelled, SsoProviderUnreachable, SsoRefused};
        let disabled = "This account is disabled";
        for (error, description, reason, message) in [
            ("access_denied", CANCELLED_TEXT, SsoCancelled, None),
            (
                "access_denied",
                "This account is\ndisabled",
                SsoRefused,
                Some(disabled),
            ),
            ("access_denied", "", SsoRefused, None),
            ("temporarily_unavailable", "x", SsoProviderUnreachable, None),
            ("invalid_request", "x", Other, None),
        ] {
            let answer = BrowserAnswer::Failed {
                reason,
                message: message.map(str::to_owned),
            };
            let (browser, sso) = setup();
            let (waiting, page) = start(&browser, &sso).await;
            sso.on_callback(&callback(&[
                ("error", error),
                ("error_description", description),
                ("state", &page["state"]),
            ]));
            assert_eq!(waiting.await.unwrap(), answer);
            assert!(sso.take_returned().is_none());
        }
    }

    fn provider() -> ProviderSignIn {
        let url = |text| Url::parse(text).unwrap();
        ProviderSignIn {
            provider: crate::instance::ngx::headless::SsoProvider {
                id: "keycloak".into(),
                name: "Keycloak".into(),
                client_id: "paper less".into(),
                configuration_url: url("https://auth.example/discovery"),
            },
            endpoints: crate::identity_provider::Endpoints {
                authorization: url("https://auth.example/authorize?realm=home"),
                token: url("https://auth.example/token"),
            },
            scope: "openid groups".into(),
        }
    }

    #[tokio::test]
    async fn the_page_of_an_identity_provider_gets_only_what_it_needs() {
        let (browser, sso) = setup();
        let target = SignInTarget {
            provider: Some(provider()),
            ..target()
        };
        let (waiting, page) = start_with(target, &browser, &sso).await;
        assert_eq!(page.host_str(), Some("auth.example"));
        assert_eq!(page.path(), "/authorize");
        let query: HashMap<String, String> = page.query_pairs().into_owned().collect();
        for (name, value) in [
            ("realm", "home"),
            ("response_type", "code"),
            ("client_id", "paper less"),
            ("redirect_uri", REDIRECT_URI),
            ("scope", "openid groups"),
            ("code_challenge_method", "S256"),
        ] {
            assert_eq!(query[name], value);
        }
        assert_eq!(query.len(), 8, "nothing about the Instance or the device");

        sso.on_callback(&callback(&[("code", "c-1"), ("state", "wrong")]));
        assert!(!waiting.is_finished());
        sso.on_callback(&callback(&[("code", "c-1"), ("state", &query["state"])]));
        assert_eq!(waiting.await.unwrap(), BrowserAnswer::Returned);
        let returned = sso.take_returned().unwrap();
        assert_eq!(challenge(&returned.verifier), query["code_challenge"]);
        assert!(returned.target.provider.is_some());
    }

    #[tokio::test]
    async fn an_identity_provider_waits_for_the_user_to_confirm_it() {
        let (browser, sso) = setup();
        let at_provider = || SignInTarget {
            provider: Some(provider()),
            ..target()
        };
        let attempt = sso.begin();
        let hosts = vec!["auth.example".to_owned()];
        assert_eq!(
            sso.hold(attempt, at_provider()),
            BrowserAnswer::Confirm { hosts }
        );
        assert!(sso.open_again().await);
        assert!(browser.opened.lock().unwrap().is_empty());

        let (held, confirmed) = sso.take_held().unwrap();
        assert!(held == attempt && confirmed.provider.is_some());
        assert!(sso.take_held().is_none(), "only once");

        // Stopped while the user looks at it, or before.
        sso.hold(attempt, at_provider());
        sso.stop();
        assert!(sso.take_held().is_none());
        assert_eq!(sso.hold(attempt, at_provider()), BrowserAnswer::Stopped);
        assert!(sso.take_held().is_none());
    }

    #[test]
    fn every_refusal_of_an_identity_provider_has_its_answer() {
        use SignInFailure::{SsoCancelled, SsoProviderRefused, SsoProviderUnreachable};
        for (error, description, reason, message) in [
            ("access_denied", None, SsoCancelled, None),
            (
                "access_denied",
                Some("Not in the group"),
                SsoProviderRefused,
                Some("Not in the group"),
            ),
            (
                "unauthorized_client",
                Some(" "),
                SsoProviderRefused,
                Some("unauthorized_client"),
            ),
            ("server_error", Some("x"), SsoProviderUnreachable, None),
        ] {
            assert_eq!(
                provider_refusal(error.into(), description.map(str::to_owned)),
                BrowserAnswer::Failed {
                    reason,
                    message: message.map(str::to_owned)
                }
            );
        }
    }

    #[tokio::test]
    async fn a_stopped_sign_in_ignores_the_browser() {
        let (browser, sso) = setup();
        let (waiting, page) = start(&browser, &sso).await;
        sso.stop();
        assert_eq!(waiting.await.unwrap(), BrowserAnswer::Stopped);
        sso.on_callback(&callback(&[("code", "late"), ("state", &page["state"])]));
        assert!(sso.take_returned().is_none());
        assert!(sso.open_again().await);
        assert_eq!(browser.opened.lock().unwrap().len(), 1, "not again");

        // Stopped after the browser returned: the code is gone, too.
        let (waiting, page) = start(&browser, &sso).await;
        sso.on_callback(&callback(&[("code", "c"), ("state", &page["state"])]));
        assert_eq!(waiting.await.unwrap(), BrowserAnswer::Returned);
        sso.stop();
        assert!(sso.take_returned().is_none());
    }

    #[tokio::test]
    async fn a_sign_in_stopped_before_it_waits_opens_no_browser() {
        let (browser, sso) = setup();
        let attempt = sso.begin();
        sso.stop();
        assert_eq!(sso.sign_in(attempt, target()).await, BrowserAnswer::Stopped);
        assert!(browser.opened.lock().unwrap().is_empty());
        assert!(sso.state().waiting.is_none());
    }

    #[tokio::test]
    async fn a_sign_in_stopped_while_the_return_is_prepared_opens_no_browser() {
        let (browser, sso) = setup();
        let stopping = sso.clone();
        *browser.while_preparing.lock().unwrap() = Some(Box::new(move || stopping.stop()));
        assert_eq!(
            sso.sign_in(sso.begin(), target()).await,
            BrowserAnswer::Stopped
        );
        assert!(browser.opened.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_new_sign_in_replaces_the_waiting_one() {
        let (browser, sso) = setup();
        let (first, first_page) = start(&browser, &sso).await;
        let (second, second_page) = start(&browser, &sso).await;
        assert_eq!(first.await.unwrap(), BrowserAnswer::Stopped);
        assert_ne!(first_page["state"], second_page["state"]);
        assert_ne!(first_page["code_challenge"], second_page["code_challenge"]);
        sso.on_callback(&callback(&[("code", "a"), ("state", &first_page["state"])]));
        assert!(!second.is_finished());
        sso.stop();
        second.await.unwrap();
    }

    #[tokio::test]
    async fn the_browser_opens_the_same_page_again() {
        let (browser, sso) = setup();
        let (waiting, _) = start(&browser, &sso).await;
        assert!(sso.open_again().await);
        let opened = browser.opened.lock().unwrap().clone();
        assert_eq!(opened.len(), 2);
        assert_eq!(opened[0], opened[1]);
        assert!(!waiting.is_finished());
        sso.stop();
        waiting.await.unwrap();
    }

    #[tokio::test]
    async fn opening_again_while_the_sign_in_is_prepared_is_no_failure() {
        let (browser, sso) = setup();
        // `begin` comes first; the page is known only after the identity provider answered.
        let attempt = sso.begin();
        assert!(sso.open_again().await);
        assert!(browser.opened.lock().unwrap().is_empty());

        let waiting = tokio::spawn({
            let sso = sso.clone();
            async move { sso.sign_in(attempt, target()).await }
        });
        while browser.opened.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        browser.no_browser.store(true, Ordering::SeqCst);
        assert!(!sso.open_again().await, "now it is one");
        sso.stop();
        waiting.await.unwrap();
    }

    #[tokio::test]
    async fn without_a_browser_or_a_way_back_nothing_waits() {
        for no_return in [true, false] {
            let (browser, sso) = setup();
            browser.no_return.store(no_return, Ordering::SeqCst);
            browser.no_browser.store(!no_return, Ordering::SeqCst);
            assert_eq!(
                sso.sign_in(sso.begin(), target()).await,
                BrowserAnswer::failed(SignInFailure::BrowserUnavailable)
            );
            assert!(browser.opened.lock().unwrap().is_empty());
            assert!(sso.state().waiting.is_none());
        }
    }
}
