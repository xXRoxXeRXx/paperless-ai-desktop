//! Signing in to an Instance: the device name the API Key is issued for, the password and
//! two-factor steps, and saving the issued API Key in the credential store. A Paperless-ngx
//! Instance signs in only with an API Token the user pasted.
//!
//! The password passes through here once and is never stored: only the API Key the Instance
//! issues (or the API Token the user pasted) is saved.

use crate::credentials::{CredentialError, CredentialStore, StoredAccount};
use crate::db::accounts::{Account, Identity};
use crate::instance::ngx::{NgxServer, NgxUser};
use crate::instance::{
    InstanceError, InstanceKind, PaperlessAiClient, PaperlessNgxClient, SessionUser, SignInResult,
};
use serde::Serialize;
use std::time::Duration;

/// The Instance limits a device name to this many characters.
pub const DEVICE_NAME_MAX_CHARS: usize = 60;

const DEVICE_NAME_PREFIX: &str = "Paperless-AI Desktop";

/// `Paperless-AI Desktop (<host name>)`, with the host name shortened so the whole name fits in
/// [`DEVICE_NAME_MAX_CHARS`]. Without a host name it is just `Paperless-AI Desktop`.
pub fn default_device_name(host: &str) -> String {
    let host = host.trim();
    if host.is_empty() {
        return DEVICE_NAME_PREFIX.to_owned();
    }
    // Prefix, " (" and ")".
    let room = DEVICE_NAME_MAX_CHARS - DEVICE_NAME_PREFIX.chars().count() - 3;
    let host = if host.chars().count() > room {
        let mut short: String = host.chars().take(room - 1).collect();
        short.push('…');
        short
    } else {
        host.to_owned()
    };
    format!("{DEVICE_NAME_PREFIX} ({host})")
}

/// The default device name for this computer.
pub fn this_device_name() -> String {
    default_device_name(&gethostname::gethostname().to_string_lossy())
}

/// The device name to send: trimmed and cut to [`DEVICE_NAME_MAX_CHARS`]; empty means `fallback`.
pub fn clean_device_name(input: &str, fallback: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    trimmed
        .chars()
        .take(DEVICE_NAME_MAX_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The signed-in Account as the main window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub kind: InstanceKind,
    pub instance_url: String,
    pub user_id: String,
    /// The display name, or the username when the Account has none.
    pub display_name: String,
}

impl From<&StoredAccount> for AccountSummary {
    fn from(account: &StoredAccount) -> Self {
        AccountSummary {
            kind: account.kind,
            instance_url: account.instance_url.clone(),
            user_id: account.user_id.clone(),
            display_name: account.display_name.clone().unwrap_or_default(),
        }
    }
}

impl From<&Account> for AccountSummary {
    fn from(account: &Account) -> Self {
        AccountSummary {
            kind: account.kind,
            instance_url: account.instance_url.clone(),
            user_id: account.user_id.clone(),
            display_name: account.display_name.clone(),
        }
    }
}

impl AccountSummary {
    pub fn identity(&self) -> Identity<'_> {
        Identity {
            kind: self.kind,
            instance_url: &self.instance_url,
            user_id: &self.user_id,
        }
    }
}

/// The Account the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AccountStatus {
    /// No Account is signed in.
    SignedOut,
    SignedIn {
        account: AccountSummary,
    },
    /// Signed in, but the Account's database cannot be opened (the log says why): nothing is
    /// synchronized for it.
    Unavailable {
        account: AccountSummary,
    },
}

/// Why a sign-in step failed, one per message on the sign-in form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignInFailure {
    /// 401 on the password step.
    WrongCredentials,
    /// 401 on the code step: the two-factor code is wrong.
    WrongCode,
    /// 401 `ticket_expired`: the user has to enter the password again.
    TicketExpired,
    /// 403 `password_login_disabled`: only an API Key can be used.
    PasswordLoginDisabled,
    /// Any other 403, e.g. a disabled Account.
    Forbidden,
    /// 429: too many attempts.
    RateLimited,
    /// The Instance cannot be reached.
    Unreachable,
    /// The address is not allowed by the HTTP policy, or is not a valid address.
    Refused,
    /// The pasted API Key is not accepted by the Instance (401).
    InvalidKey,
    /// The pasted key is the global legacy key, which belongs to no user.
    NotPersonalKey,
    /// The API Key was issued but could not be saved in the OS keyring.
    KeyringUnavailable,
    /// Paperless-ngx does not accept the pasted API Token (401).
    InvalidToken,
    /// Paperless-ngx is older than 2.16 (API 9). `message` names the version found.
    NgxVersionTooOld,
    /// Paperless-ngx refused the host name (`PAPERLESS_ALLOWED_HOSTS`). `message` names the host.
    HostNotAllowed,
    /// Anything else.
    Other,
}

/// The answer of one sign-in step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SignInOutcome {
    /// Signed in; the credentials are saved.
    SignedIn { account: AccountSummary },
    /// Signed in and the credentials are saved, but the Account's database cannot be opened
    /// ([`AccountStatus::Unavailable`]).
    Unavailable { account: AccountSummary },
    /// The Account uses two-factor authentication: ask for the code and send it with `ticket`.
    TwoFactor { ticket: String },
    /// The step failed. `message` is the Instance's own text, when it sent one.
    Failed {
        reason: SignInFailure,
        message: Option<String>,
    },
}

impl SignInOutcome {
    pub fn failed(reason: SignInFailure) -> Self {
        SignInOutcome::Failed {
            reason,
            message: None,
        }
    }
}

/// What the user entered for one sign-in step.
#[derive(Debug, Clone, Copy)]
pub enum Credentials<'a> {
    Password {
        username: &'a str,
        password: &'a str,
    },
    Ticket {
        ticket: &'a str,
        code: &'a str,
    },
}

/// Runs one sign-in step against `client` and, when the Instance issues an API Key, saves it in
/// `store` together with `instance_url` and the user.
pub async fn sign_in(
    client: &dyn PaperlessAiClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    device_name: &str,
    credentials: Credentials<'_>,
) -> SignInOutcome {
    let device_name = clean_device_name(device_name, &this_device_name());
    let answer = match credentials {
        Credentials::Password { username, password } => {
            client
                .sign_in(username.trim(), password, &device_name, None)
                .await
        }
        Credentials::Ticket { ticket, code } => {
            client
                .sign_in_ticket(ticket, code.trim(), &device_name)
                .await
        }
    };
    let outcome = match answer {
        Ok(SignInResult::TwoFactor { ticket }) => SignInOutcome::TwoFactor { ticket },
        Ok(SignInResult::Token { token, user, .. }) => {
            save(client, store, instance_url, token, user, true).await
        }
        Err(error) => failure(error, matches!(credentials, Credentials::Ticket { .. })),
    };
    log_outcome(instance_url, &outcome);
    outcome
}

/// The log line of a sign-in step: never the API Key, the password, the code or the ticket.
fn log_outcome(instance_url: &str, outcome: &SignInOutcome) {
    match outcome {
        SignInOutcome::SignedIn { account } | SignInOutcome::Unavailable { account } => {
            log::info!("signed in to {instance_url} as user {}", account.user_id);
        }
        SignInOutcome::TwoFactor { .. } => {
            log::info!("sign-in to {instance_url}: two-factor code required");
        }
        SignInOutcome::Failed { reason, message } => log::warn!(
            "sign-in to {instance_url} failed: {reason:?}{}",
            message
                .as_deref()
                .map(|text| format!(" ({text})"))
                .unwrap_or_default()
        ),
    }
}

/// Signs in with an API Key the user pasted. `client` must send `api_key`. The key is checked
/// with an authenticated request (the Document ids) before it is saved; `/api/session` then names
/// its user.
pub async fn sign_in_with_api_key(
    client: &dyn PaperlessAiClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    api_key: &str,
) -> SignInOutcome {
    let outcome = check_api_key(client, store, instance_url, api_key).await;
    log_outcome(instance_url, &outcome);
    outcome
}

async fn check_api_key(
    client: &dyn PaperlessAiClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    api_key: &str,
) -> SignInOutcome {
    if api_key.trim().is_empty() {
        return SignInOutcome::failed(SignInFailure::InvalidKey);
    }
    if let Err(error) = client.list_document_ids().await {
        return match error {
            InstanceError::Unauthorized { .. } => SignInOutcome::failed(SignInFailure::InvalidKey),
            error => failure(error, false),
        };
    }
    match client.get_session().await {
        Ok(session) => match session.user {
            Some(user) => {
                // The user's own key: never revoke it, even when it cannot be saved.
                save(
                    client,
                    store,
                    instance_url,
                    api_key.trim().to_owned(),
                    user,
                    false,
                )
                .await
            }
            None => SignInOutcome::failed(SignInFailure::NotPersonalKey),
        },
        Err(InstanceError::Unauthorized { .. }) => SignInOutcome::failed(SignInFailure::InvalidKey),
        Err(error) => failure(error, false),
    }
}

/// Signs in to a Paperless-ngx Instance with an API Token the user pasted. `client` must send
/// `api_token`. The token is checked with authenticated requests (the API version, then the user
/// it belongs to) before it is saved; nothing is ever revoked, because Paperless-ngx has no API for
/// it. Answers the agreed server too, so the caller can store its version.
pub async fn sign_in_with_api_token(
    client: &dyn PaperlessNgxClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    api_token: &str,
) -> (SignInOutcome, Option<NgxServer>) {
    let result = check_api_token(client, store, instance_url, api_token).await;
    log_outcome(instance_url, &result.0);
    result
}

async fn check_api_token(
    client: &dyn PaperlessNgxClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    api_token: &str,
) -> (SignInOutcome, Option<NgxServer>) {
    if api_token.trim().is_empty() {
        return (SignInOutcome::failed(SignInFailure::InvalidToken), None);
    }
    let server = match client.connect().await {
        Ok(server) => server,
        Err(error) => return (ngx_failure(error), None),
    };
    let user = match client.current_user().await {
        Ok(user) => user,
        Err(error) => return (ngx_failure(error), None),
    };
    let NgxUser {
        id,
        username,
        display_name,
    } = user;
    let account = StoredAccount {
        kind: InstanceKind::PaperlessNgx,
        instance_url: instance_url.to_owned(),
        credential: api_token.trim().to_owned(),
        user_id: id.to_string(),
        display_name: Some(display_name.unwrap_or(username)),
    };
    let outcome = match store.save(&account) {
        Ok(()) => SignInOutcome::SignedIn {
            account: AccountSummary::from(&account),
        },
        Err(error) => SignInOutcome::Failed {
            reason: SignInFailure::KeyringUnavailable,
            message: Some(error.to_string()),
        },
    };
    (outcome, Some(server))
}

/// The sign-in failure for an error of the Paperless-ngx client.
fn ngx_failure(error: InstanceError) -> SignInOutcome {
    match error {
        InstanceError::Unauthorized { .. } => SignInOutcome::failed(SignInFailure::InvalidToken),
        InstanceError::NgxVersionTooOld {
            api_version,
            version,
        } => SignInOutcome::Failed {
            reason: SignInFailure::NgxVersionTooOld,
            message: Some(version.unwrap_or_else(|| format!("API {api_version}"))),
        },
        InstanceError::HostNotAllowed { host } => SignInOutcome::Failed {
            reason: SignInFailure::HostNotAllowed,
            message: Some(host),
        },
        InstanceError::HttpRefused { .. } => SignInOutcome::failed(SignInFailure::Refused),
        InstanceError::Network(_) | InstanceError::Server { .. } => {
            SignInOutcome::failed(SignInFailure::Unreachable)
        }
        InstanceError::Forbidden { message, .. } => SignInOutcome::Failed {
            reason: SignInFailure::Forbidden,
            message: message.filter(|text| !text.trim().is_empty()),
        },
        InstanceError::RateLimited { .. } => SignInOutcome::failed(SignInFailure::RateLimited),
        _ => SignInOutcome::failed(SignInFailure::Other),
    }
}

/// How long signing out waits for the Instance before it goes on without it.
pub const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(5);

/// Signs out: revokes the API Key on the Instance (best effort: errors and timeouts are ignored,
/// so it works offline) and removes the credentials from the store. `client` sends the stored key;
/// it is `None` when there is no usable address. Local state stays.
pub async fn sign_out(
    client: Option<&dyn PaperlessAiClient>,
    store: &dyn CredentialStore,
) -> Result<(), CredentialError> {
    if let Some(client) = client {
        revoke(client).await;
    }
    log::info!("signed out");
    store.delete()
}

/// Revokes the API Key `client` sends, best effort: errors and timeouts are only logged.
pub async fn revoke(client: &dyn PaperlessAiClient) {
    match tokio::time::timeout(SIGN_OUT_TIMEOUT, client.sign_out()).await {
        Ok(Ok(())) => log::info!("API Key revoked on the Instance"),
        Ok(Err(error)) => log::warn!("cannot revoke the API Key on the Instance: {error}"),
        Err(_) => log::warn!("the Instance did not answer the sign-out in time"),
    }
}

async fn save(
    client: &dyn PaperlessAiClient,
    store: &dyn CredentialStore,
    instance_url: &str,
    api_key: String,
    user: SessionUser,
    revoke_on_failure: bool,
) -> SignInOutcome {
    let display_name = user
        .display_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(user.username);
    let account = StoredAccount {
        kind: InstanceKind::PaperlessAi,
        instance_url: instance_url.to_owned(),
        credential: api_key,
        user_id: user.id.to_string(),
        display_name: Some(display_name),
    };
    match store.save(&account) {
        Ok(()) => SignInOutcome::SignedIn {
            account: AccountSummary::from(&account),
        },
        Err(error) => {
            // A key the app issued and nobody can use again should not stay valid: revoke it,
            // best effort.
            if revoke_on_failure {
                let _ = client.sign_out().await;
            }
            SignInOutcome::Failed {
                reason: SignInFailure::KeyringUnavailable,
                message: Some(error.to_string()),
            }
        }
    }
}

fn failure(error: InstanceError, code_step: bool) -> SignInOutcome {
    let reason = match &error {
        InstanceError::Unauthorized { .. } if error.code() == Some("ticket_expired") => {
            SignInFailure::TicketExpired
        }
        InstanceError::Unauthorized { .. } if code_step => SignInFailure::WrongCode,
        InstanceError::Unauthorized { .. } => SignInFailure::WrongCredentials,
        InstanceError::Forbidden { .. } if error.code() == Some("password_login_disabled") => {
            SignInFailure::PasswordLoginDisabled
        }
        InstanceError::Forbidden { .. } => SignInFailure::Forbidden,
        InstanceError::RateLimited { .. } => SignInFailure::RateLimited,
        InstanceError::HttpRefused { .. } => SignInFailure::Refused,
        InstanceError::Network(_) => SignInFailure::Unreachable,
        _ => SignInFailure::Other,
    };
    let message = match error {
        InstanceError::Unauthorized { message, .. } | InstanceError::Forbidden { message, .. } => {
            message.filter(|text| !text.trim().is_empty())
        }
        _ => None,
    };
    SignInOutcome::Failed { reason, message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{CredentialError, MemoryStore};
    use crate::instance::fake::{CallKind, FAKE_PASSWORD, FAKE_USERNAME};
    use crate::instance::FakeInstance;
    use serde_json::json;

    const URL: &str = "https://paperless.example.com";

    #[tokio::test]
    async fn api_token_sign_in_saves_a_paperless_ngx_account() {
        for (api_version, version) in [(9, "2.16.3"), (10, "3.5.1")] {
            let fake = FakeInstance::ngx(api_version).with_version(version);
            let store = MemoryStore::default();

            let (outcome, agreed) = sign_in_with_api_token(&fake, &store, URL, " tok-123 ").await;

            assert_eq!(
                outcome,
                SignInOutcome::SignedIn {
                    account: AccountSummary {
                        kind: InstanceKind::PaperlessNgx,
                        instance_url: URL.into(),
                        user_id: "1".into(),
                        display_name: "Anna".into()
                    }
                }
            );
            let agreed = agreed.unwrap();
            assert_eq!(agreed.api_version, api_version);
            assert_eq!(agreed.version.as_deref(), Some(version));
            let saved = store.load().unwrap().unwrap();
            assert_eq!(saved.kind, InstanceKind::PaperlessNgx);
            assert_eq!(saved.credential, "tok-123");
            assert_eq!(fake.call_count(CallKind::NgxConnect), 1);
            assert_eq!(fake.call_count(CallKind::NgxCurrentUser), 1);
        }
    }

    #[tokio::test]
    async fn api_token_sign_in_reports_every_refusal() {
        let store = MemoryStore::default();

        // Invalid token (401) and blank token.
        let unauthed = FakeInstance::ngx(10).signed_out();
        assert_eq!(
            sign_in_with_api_token(&unauthed, &store, URL, "wrong")
                .await
                .0,
            SignInOutcome::failed(SignInFailure::InvalidToken)
        );
        assert_eq!(
            sign_in_with_api_token(&unauthed, &store, URL, "   ")
                .await
                .0,
            SignInOutcome::failed(SignInFailure::InvalidToken)
        );

        // Unsupported Paperless-ngx version (API < 9).
        let old = FakeInstance::ngx(8).with_version("2.15.3");
        assert_eq!(
            sign_in_with_api_token(&old, &store, URL, "tok").await.0,
            SignInOutcome::Failed {
                reason: SignInFailure::NgxVersionTooOld,
                message: Some("2.15.3".into())
            }
        );

        // Host not allowed (PAPERLESS_ALLOWED_HOSTS).
        let fake = FakeInstance::ngx(10);
        fake.fail_next(
            CallKind::NgxConnect,
            InstanceError::HostNotAllowed {
                host: "127.0.0.1".into(),
            },
        );
        assert_eq!(
            sign_in_with_api_token(&fake, &store, URL, "tok").await.0,
            SignInOutcome::Failed {
                reason: SignInFailure::HostNotAllowed,
                message: Some("127.0.0.1".into())
            }
        );

        // Offline / unreachable.
        fake.fail_next(
            CallKind::NgxConnect,
            InstanceError::Network("offline".into()),
        );
        assert_eq!(
            sign_in_with_api_token(&fake, &store, URL, "tok").await.0,
            SignInOutcome::failed(SignInFailure::Unreachable)
        );

        assert!(store.load().unwrap().is_none(), "nothing was saved");
    }

    #[tokio::test]
    async fn api_token_sign_in_without_a_keyring_keeps_the_token_valid() {
        let fake = FakeInstance::ngx(10).with_version("3.5.1");
        let (outcome, _) = sign_in_with_api_token(&fake, &BrokenStore, URL, "tok").await;
        assert!(matches!(
            outcome,
            SignInOutcome::Failed {
                reason: SignInFailure::KeyringUnavailable,
                ..
            }
        ));
        // Only the version check and the user were asked: nothing is revoked.
        assert_eq!(fake.call_count(CallKind::NgxConnect), 1);
        assert_eq!(fake.call_count(CallKind::NgxCurrentUser), 1);
        assert_eq!(fake.call_count(CallKind::SignOut), 0);
    }

    fn password<'a>(username: &'a str, password: &'a str) -> Credentials<'a> {
        Credentials::Password { username, password }
    }

    #[test]
    fn default_device_name_fits_in_sixty_characters() {
        assert_eq!(default_device_name("pc"), "Paperless-AI Desktop (pc)");
        assert_eq!(default_device_name("  "), "Paperless-AI Desktop");

        let exact = "h".repeat(37);
        assert_eq!(
            default_device_name(&exact),
            format!("Paperless-AI Desktop ({exact})")
        );
        assert_eq!(default_device_name(&exact).chars().count(), 60);

        let long = "ä".repeat(80);
        let name = default_device_name(&long);
        assert_eq!(name.chars().count(), 60);
        assert!(name.starts_with("Paperless-AI Desktop (ää"));
        assert!(name.ends_with("…)"));
    }

    #[test]
    fn device_name_is_trimmed_and_cut() {
        assert_eq!(clean_device_name("  Laptop  ", "x"), "Laptop");
        assert_eq!(clean_device_name("   ", "fallback"), "fallback");
        assert_eq!(clean_device_name(&"a".repeat(70), "x"), "a".repeat(60));
        assert!(this_device_name().chars().count() <= DEVICE_NAME_MAX_CHARS);
    }

    #[tokio::test]
    async fn password_sign_in_saves_the_key_and_never_the_password() {
        let fake = FakeInstance::builtin().signed_out();
        let store = MemoryStore::default();

        let outcome = sign_in(
            &fake,
            &store,
            URL,
            "Paperless-AI Desktop (pc)",
            password(" anna ", FAKE_PASSWORD),
        )
        .await;

        assert_eq!(
            outcome,
            SignInOutcome::SignedIn {
                account: AccountSummary {
                    kind: InstanceKind::PaperlessAi,
                    instance_url: URL.into(),
                    user_id: "1".into(),
                    display_name: "Anna".into()
                }
            }
        );
        let saved = store.load().unwrap().unwrap();
        assert_eq!(saved.credential, fake.api_key().unwrap());
        assert_eq!(saved.instance_url, URL);
        assert!(!store.raw().unwrap().contains(FAKE_PASSWORD));
        assert!(fake.calls().iter().any(|call| matches!(
            call,
            crate::instance::fake::Call::SignIn { username, device_name, code: None }
                if username == FAKE_USERNAME && device_name == "Paperless-AI Desktop (pc)"
        )));
    }

    #[tokio::test]
    async fn two_factor_sign_in_takes_two_steps() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let store = MemoryStore::default();

        let first = sign_in(&fake, &store, URL, "pc", password("anna", FAKE_PASSWORD)).await;
        let SignInOutcome::TwoFactor { ticket } = first else {
            panic!("expected the code step, got {first:?}");
        };
        assert!(store.load().unwrap().is_none());

        let wrong = sign_in(
            &fake,
            &store,
            URL,
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: "000000",
            },
        )
        .await;
        assert_eq!(
            wrong,
            SignInOutcome::Failed {
                reason: SignInFailure::WrongCode,
                message: Some("Wrong code".into())
            }
        );

        let done = sign_in(
            &fake,
            &store,
            URL,
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: " 123456 ",
            },
        )
        .await;
        assert!(matches!(done, SignInOutcome::SignedIn { .. }));
        assert!(store.load().unwrap().is_some());
    }

    #[tokio::test]
    async fn expired_ticket_sends_the_user_back_to_the_password() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let store = MemoryStore::default();
        let SignInOutcome::TwoFactor { ticket } =
            sign_in(&fake, &store, URL, "pc", password("anna", FAKE_PASSWORD)).await
        else {
            panic!("expected the code step");
        };
        fake.expire_tickets();

        let outcome = sign_in(
            &fake,
            &store,
            URL,
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: "123456",
            },
        )
        .await;
        assert!(matches!(
            outcome,
            SignInOutcome::Failed {
                reason: SignInFailure::TicketExpired,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn failures_carry_the_server_message() {
        let fake = FakeInstance::builtin().signed_out();
        let store = MemoryStore::default();
        assert_eq!(
            sign_in(&fake, &store, URL, "pc", password("anna", "wrong")).await,
            SignInOutcome::Failed {
                reason: SignInFailure::WrongCredentials,
                message: Some("Invalid username or password".into())
            }
        );

        let disabled = FakeInstance::builtin()
            .signed_out()
            .with_password_login_disabled();
        assert!(matches!(
            sign_in(
                &disabled,
                &store,
                URL,
                "pc",
                password("anna", FAKE_PASSWORD)
            )
            .await,
            SignInOutcome::Failed {
                reason: SignInFailure::PasswordLoginDisabled,
                message: Some(_)
            }
        ));

        for (error, reason) in [
            (
                InstanceError::Network("down".into()),
                SignInFailure::Unreachable,
            ),
            (
                InstanceError::RateLimited {
                    retry_after_secs: Some(30),
                },
                SignInFailure::RateLimited,
            ),
            (
                InstanceError::Forbidden {
                    code: Some("account_disabled".into()),
                    message: Some("Disabled".into()),
                },
                SignInFailure::Forbidden,
            ),
            (InstanceError::Server { status: 502 }, SignInFailure::Other),
        ] {
            fake.fail_next(CallKind::SignIn, error);
            let outcome = sign_in(&fake, &store, URL, "pc", password("anna", FAKE_PASSWORD)).await;
            assert!(
                matches!(outcome, SignInOutcome::Failed { reason: r, .. } if r == reason),
                "{outcome:?}"
            );
        }
        assert!(store.load().unwrap().is_none());
    }

    struct BrokenStore;

    impl CredentialStore for BrokenStore {
        fn load(&self) -> Result<Option<StoredAccount>, CredentialError> {
            Ok(None)
        }
        fn save(&self, _: &StoredAccount) -> Result<(), CredentialError> {
            Err(CredentialError::Keyring("locked".into()))
        }
        fn delete(&self) -> Result<(), CredentialError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_key_that_cannot_be_saved_is_revoked() {
        let fake = FakeInstance::builtin().signed_out();
        let outcome = sign_in(
            &fake,
            &BrokenStore,
            URL,
            "pc",
            password("anna", FAKE_PASSWORD),
        )
        .await;
        assert!(matches!(
            outcome,
            SignInOutcome::Failed {
                reason: SignInFailure::KeyringUnavailable,
                ..
            }
        ));
        assert_eq!(fake.call_count(CallKind::SignOut), 1);
        assert_eq!(fake.api_key(), None);
    }

    #[tokio::test]
    async fn username_stands_in_for_a_missing_display_name() {
        let fake = FakeInstance::builtin();
        let store = MemoryStore::default();
        for display_name in [None, Some("  ".to_owned())] {
            let user = SessionUser {
                id: 7,
                username: "bob".into(),
                display_name,
            };
            let outcome = save(&fake, &store, URL, "k".into(), user, true).await;
            let SignInOutcome::SignedIn { account } = outcome else {
                panic!("expected success");
            };
            assert_eq!(account.display_name, "bob");
            assert_eq!(account.user_id, "7");
        }
    }

    #[tokio::test]
    async fn a_pasted_key_is_checked_and_saved() {
        let fake = FakeInstance::builtin();
        let store = MemoryStore::default();

        let outcome = sign_in_with_api_key(&fake, &store, URL, "  pai_pasted  ").await;

        assert_eq!(
            outcome,
            SignInOutcome::SignedIn {
                account: AccountSummary {
                    kind: InstanceKind::PaperlessAi,
                    instance_url: URL.into(),
                    user_id: "1".into(),
                    display_name: "Anna".into()
                }
            }
        );
        assert_eq!(store.load().unwrap().unwrap().credential, "pai_pasted");
        assert_eq!(fake.call_count(CallKind::ListDocumentIds), 1);
        assert_eq!(fake.call_count(CallKind::SignIn), 0);
    }

    #[tokio::test]
    async fn an_invalid_key_is_not_saved() {
        let fake = FakeInstance::builtin().signed_out();
        let store = MemoryStore::default();
        assert_eq!(
            sign_in_with_api_key(&fake, &store, URL, "pai_wrong").await,
            SignInOutcome::failed(SignInFailure::InvalidKey)
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &store, URL, "   ").await,
            SignInOutcome::failed(SignInFailure::InvalidKey)
        );
        assert!(store.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn the_legacy_key_is_refused() {
        let fake = FakeInstance::builtin().with_legacy_api_key();
        let store = MemoryStore::default();
        assert_eq!(
            sign_in_with_api_key(&fake, &store, URL, "global-key").await,
            SignInOutcome::failed(SignInFailure::NotPersonalKey)
        );
        assert!(store.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn key_check_failures_are_reported() {
        let fake = FakeInstance::builtin();
        let store = MemoryStore::default();
        fake.fail_next(
            CallKind::ListDocumentIds,
            InstanceError::Network("down".into()),
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &store, URL, "pai_x").await,
            SignInOutcome::failed(SignInFailure::Unreachable)
        );
        fake.fail_next(
            CallKind::ListDocumentIds,
            InstanceError::Forbidden {
                code: Some("missing_scope".into()),
                message: Some("This API key lacks the read permission".into()),
            },
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &store, URL, "pai_x").await,
            SignInOutcome::Failed {
                reason: SignInFailure::Forbidden,
                message: Some("This API key lacks the read permission".into())
            }
        );
        assert!(store.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn a_pasted_key_that_cannot_be_saved_is_not_revoked() {
        let fake = FakeInstance::builtin();
        let outcome = sign_in_with_api_key(&fake, &BrokenStore, URL, "pai_x").await;
        assert!(matches!(
            outcome,
            SignInOutcome::Failed {
                reason: SignInFailure::KeyringUnavailable,
                ..
            }
        ));
        assert_eq!(fake.call_count(CallKind::SignOut), 0);
    }

    fn stored() -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            instance_url: URL.into(),
            credential: "pai_fake_0".into(),
            user_id: "1".into(),
            display_name: Some("Anna".into()),
        }
    }

    #[tokio::test]
    async fn sign_out_revokes_the_key_and_forgets_it() {
        let fake = FakeInstance::builtin();
        let store = MemoryStore::default();
        store.save(&stored()).unwrap();

        sign_out(Some(&fake), &store).await.unwrap();

        assert_eq!(fake.call_count(CallKind::SignOut), 1);
        assert_eq!(fake.api_key(), None);
        assert!(store.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_works_offline() {
        let fake = FakeInstance::builtin();
        fake.fail_next(CallKind::SignOut, InstanceError::Network("offline".into()));
        let store = MemoryStore::default();
        store.save(&stored()).unwrap();

        sign_out(Some(&fake), &store).await.unwrap();
        assert!(store.load().unwrap().is_none());

        // Nothing stored and no client: still fine.
        sign_out(None, &store).await.unwrap();
    }

    #[test]
    fn serializes_for_the_frontend() {
        assert_eq!(
            serde_json::to_value(SignInOutcome::TwoFactor {
                ticket: "t-1".into()
            })
            .unwrap(),
            json!({ "kind": "twoFactor", "ticket": "t-1" })
        );
        assert_eq!(
            serde_json::to_value(SignInOutcome::Failed {
                reason: SignInFailure::TicketExpired,
                message: None
            })
            .unwrap(),
            json!({ "kind": "failed", "reason": "ticketExpired", "message": null })
        );
        assert_eq!(
            serde_json::to_value(SignInFailure::NotPersonalKey).unwrap(),
            json!("notPersonalKey")
        );
        assert_eq!(
            serde_json::to_value(SignInOutcome::SignedIn {
                account: AccountSummary {
                    kind: InstanceKind::PaperlessAi,
                    instance_url: URL.into(),
                    user_id: "1".into(),
                    display_name: "Anna".into()
                }
            })
            .unwrap(),
            json!({ "kind": "signedIn", "account": { "kind": "paperlessAi", "instanceUrl": URL, "userId": "1", "displayName": "Anna" } })
        );
    }

    #[test]
    fn status_serializes_for_the_frontend() {
        assert_eq!(
            serde_json::to_value(AccountStatus::SignedOut).unwrap(),
            json!({ "kind": "signedOut" })
        );
        assert_eq!(
            serde_json::to_value(AccountStatus::Unavailable {
                account: AccountSummary::from(&stored())
            })
            .unwrap(),
            json!({ "kind": "unavailable", "account": { "kind": "paperlessAi", "instanceUrl": URL, "userId": "1", "displayName": "Anna" } })
        );
    }
}
