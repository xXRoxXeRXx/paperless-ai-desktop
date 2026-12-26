//! Signing in to an Instance: the device name the API Key is issued for, the password and
//! two-factor steps, and saving the issued API Key in the credential store. For a Paperless-ngx
//! Instance they fetch the user's API Token, which the user can also paste.
//!
//! The password passes through here once and is never stored: only the API Key the Instance
//! issues (or the API Token) is saved.

use crate::credentials::{on_keyring, CredentialError, SharedCredentialStore, StoredAccount};
use crate::db::accounts::Account;
use crate::identity_provider::{IdentityProvider, ProviderSignIn};
use crate::instance::ngx::{headless, token, NgxServer, NgxUser};
use crate::instance::{
    CertificateProblem, ConnectionSettings, InstanceError, InstanceKind, PaperlessAiClient,
    PaperlessNgxClient, SessionUser, SignInResult, EXPIRED_SSO_CODE,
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

/// An Account as the main window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    /// The Account's id; commands name it.
    pub id: i64,
    pub kind: InstanceKind,
    pub instance_url: String,
    pub user_id: String,
    /// The display name, or the username when the Account has none.
    pub display_name: String,
    /// The Account Name.
    pub name: String,
}

impl From<&Account> for AccountSummary {
    fn from(account: &Account) -> Self {
        AccountSummary {
            id: account.id,
            kind: account.kind,
            instance_url: account.instance_url.clone(),
            user_id: account.user_id.clone(),
            display_name: account.display_name.clone(),
            name: account.name.clone(),
        }
    }
}

/// Whether an Account can synchronize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountState {
    SignedIn,
    /// The keyring holds no credentials for it. Its Watched Folders and its history stay.
    SignedOut,
    /// Its database cannot be opened (the log says why), signed in or not: nothing is synchronized
    /// for it.
    Unavailable,
}

/// One entry of the window's Account list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountEntry {
    pub account: AccountSummary,
    pub state: AccountState,
    /// The keyring holds its credentials; says so also for an unavailable Account.
    pub signed_in: bool,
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
    /// A proxy in front of the Instance answered instead of it.
    ProxyRefused,
    /// The server wants a Client Certificate, and the client has none.
    ClientCertificateMissing,
    /// The server does not accept the Client Certificate.
    ClientCertificateRefused,
    /// The Client Certificate has expired.
    ClientCertificateExpired,
    /// The app does not have the chosen Client Certificate (any more); nothing was sent.
    CertificateGone,
    /// The options stored for the Account cannot be read right now; nothing was sent.
    StoredOptionsUnavailable,
    /// Single sign-on: the user cancelled in the browser.
    SsoCancelled,
    /// Single sign-on: the Instance does not let the user or this app sign in.
    SsoRefused,
    /// Single sign-on: the Instance cannot reach the identity provider.
    SsoProviderUnreachable,
    /// Single sign-on: the one-time code has expired or was used.
    SsoExpired,
    /// Single sign-on: the identity provider of a Paperless-ngx Instance refused. `message` is its text.
    SsoProviderRefused,
    /// Single sign-on: Paperless-ngx does not take the sign-in of the identity provider.
    SsoTokenRefused,
    /// Single sign-on: Paperless-ngx has no user for this sign-in and does not add one.
    SsoNoAccount,
    /// Single sign-on: the browser cannot be opened, or could not return to the app.
    BrowserUnavailable,
    /// Anything else.
    Other,
}

impl From<CertificateProblem> for SignInFailure {
    fn from(problem: CertificateProblem) -> Self {
        match problem {
            CertificateProblem::Missing => SignInFailure::ClientCertificateMissing,
            CertificateProblem::Refused => SignInFailure::ClientCertificateRefused,
            CertificateProblem::Expired => SignInFailure::ClientCertificateExpired,
        }
    }
}

/// The answer of one sign-in step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SignInOutcome {
    /// Signed in; the credentials are saved. `added`: the Account is new; otherwise this sign-in
    /// replaced the credentials of one that was there.
    SignedIn {
        account: AccountSummary,
        added: bool,
    },
    /// Signed in and the credentials are saved, but the Account's database cannot be opened
    /// ([`AccountStatus::Unavailable`]).
    Unavailable {
        account: AccountSummary,
        added: bool,
    },
    /// The user signed in to an Account again, but as somebody else. Nothing is saved: the
    /// credentials are held until the user decides ([`crate::accounts::Accounts::accept_other_user`],
    /// [`crate::accounts::Accounts::decline_other_user`]).
    OtherUser {
        /// Who signed in.
        display_name: String,
        /// The Account this user already has in the client.
        existing: Option<Box<AccountSummary>>,
    },
    /// The user has two-factor authentication: ask for the code and send it with `ticket`.
    TwoFactor { ticket: String },
    /// Paperless-ngx wants the two-factor code. It issues no ticket: send the code together with the
    /// username and password again.
    CodeRequired,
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
    /// The one-time code of a single sign-on ([`crate::single_sign_on`]).
    SingleSignOn {
        code: &'a str,
        verifier: &'a str,
    },
}

/// What a sign-in step ended with: the credentials the Instance accepted, not saved yet
/// ([`crate::accounts::Accounts::complete_sign_in`] does that), or what the form shows next.
pub type SignInStep<T = StoredAccount> = Result<T, SignInOutcome>;

/// Runs one sign-in step against `client`. When the Instance issues an API Key, answers it together
/// with `connection` and the user.
pub async fn sign_in(
    client: &dyn PaperlessAiClient,
    connection: &ConnectionSettings,
    device_name: &str,
    credentials: Credentials<'_>,
) -> SignInStep {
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
        Credentials::SingleSignOn { code, verifier } => {
            client.sign_in_sso(code, verifier, &device_name).await
        }
    };
    let step = match answer {
        Ok(SignInResult::TwoFactor { ticket }) => Err(SignInOutcome::TwoFactor { ticket }),
        Ok(SignInResult::Token { token, user, .. }) => {
            Ok(paperless_ai_account(connection, token, user))
        }
        Err(error) => Err(failure(
            error,
            matches!(credentials, Credentials::Ticket { .. }),
        )),
    };
    log_step(connection, step.as_ref());
    step
}

/// The log line of a sign-in step: never the API Key, the password, the code or the ticket.
fn log_step(connection: &ConnectionSettings, step: Result<&StoredAccount, &SignInOutcome>) {
    let instance_url = &connection.address;
    match step {
        Ok(account) => log::info!("signed in to {instance_url} as user {}", account.user_id),
        // The text of an identity provider stays out of the log: it could repeat what was sent.
        Err(SignInOutcome::Failed {
            reason: reason @ SignInFailure::SsoProviderRefused,
            ..
        }) => log::warn!("sign-in to {instance_url} failed: {reason:?}"),
        Err(SignInOutcome::Failed { reason, message }) => log::warn!(
            "sign-in to {instance_url} failed: {reason:?}{}",
            message
                .as_deref()
                .map(|text| format!(" ({text})"))
                .unwrap_or_default()
        ),
        Err(SignInOutcome::TwoFactor { .. } | SignInOutcome::CodeRequired) => {
            log::info!("sign-in to {instance_url}: two-factor code required");
        }
        // Only `Accounts` answers these.
        Err(
            SignInOutcome::SignedIn { .. }
            | SignInOutcome::Unavailable { .. }
            | SignInOutcome::OtherUser { .. },
        ) => {}
    }
}

/// Signs in with an API Key the user pasted. `client` must send `api_key`. The key is checked
/// with an authenticated request (the Document ids) before it is accepted; `/api/session` then names
/// its user.
pub async fn sign_in_with_api_key(
    client: &dyn PaperlessAiClient,
    connection: &ConnectionSettings,
    api_key: &str,
) -> SignInStep {
    let step = check_api_key(client, connection, api_key).await;
    log_step(connection, step.as_ref());
    step
}

async fn check_api_key(
    client: &dyn PaperlessAiClient,
    connection: &ConnectionSettings,
    api_key: &str,
) -> SignInStep {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(SignInOutcome::failed(SignInFailure::InvalidKey));
    }
    let refused = |error| match error {
        InstanceError::Unauthorized { .. } => SignInOutcome::failed(SignInFailure::InvalidKey),
        error => failure(error, false),
    };
    client.list_document_ids().await.map_err(refused)?;
    let session = client.get_session().await.map_err(refused)?;
    match session.user {
        Some(user) => Ok(paperless_ai_account(connection, api_key.to_owned(), user)),
        None => Err(SignInOutcome::failed(SignInFailure::NotPersonalKey)),
    }
}

/// Fetches the user's API Token from a Paperless-ngx Instance with the username and password, and the
/// two-factor `code` once [`SignInOutcome::CodeRequired`] asked for it. The password is used for this
/// one request only; [`sign_in_with_api_token`] signs in with the token.
pub async fn fetch_ngx_api_token(
    connection: &ConnectionSettings,
    username: &str,
    password: &str,
    code: Option<&str>,
) -> SignInStep<String> {
    let code = code.map(str::trim).filter(|code| !code.is_empty());
    token::fetch_api_token(connection, username.trim(), password, code)
        .await
        .map_err(|error| {
            let outcome = ngx_password_failure(error);
            log_step(connection, Err(&outcome));
            outcome
        })
}

/// Fetches the user's API Token after the browser returned from the identity provider: exchanges the
/// one-time `code` there, and what it answers at the Instance. Answers [`SignInOutcome::TwoFactor`] when
/// Paperless-ngx wants a code; [`confirm_ngx_sso`] goes on with it.
pub async fn fetch_ngx_api_token_by_sso(
    connection: &ConnectionSettings,
    sign_in: &ProviderSignIn,
    code: &str,
    verifier: &str,
) -> SignInStep<String> {
    let exchange = async {
        let id_token = IdentityProvider::new()?
            .id_token(
                &sign_in.endpoints.token,
                &sign_in.provider.client_id,
                code,
                verifier,
            )
            .await?;
        match headless::sign_in(connection, &sign_in.provider, &id_token).await {
            Ok(headless::TokenAnswer::ApiToken(token)) => Ok(token),
            Ok(headless::TokenAnswer::CodeRequired { session }) => {
                Err(SignInOutcome::TwoFactor { ticket: session })
            }
            Err(error) => Err(ngx_sso_failure(error)),
        }
    };
    let step = exchange.await;
    if let Err(outcome) = &step {
        log_step(connection, Err(outcome));
    }
    step
}

/// Finishes a single sign-on that waits for the two-factor `code`, and answers the user's API Token.
pub async fn confirm_ngx_sso(
    connection: &ConnectionSettings,
    ticket: &str,
    code: &str,
) -> SignInStep<String> {
    headless::confirm_code(connection, ticket, code.trim())
        .await
        .map_err(|error| {
            let outcome = ngx_sso_failure(error);
            log_step(connection, Err(&outcome));
            outcome
        })
}

/// The sign-in failure for an error of [`headless`]. No API Token was sent.
pub fn ngx_sso_failure(error: InstanceError) -> SignInOutcome {
    let reason = match error.code() {
        Some(headless::TOKEN_REFUSED) => SignInFailure::SsoTokenRefused,
        Some(headless::NO_ACCOUNT) => SignInFailure::SsoNoAccount,
        Some(headless::WRONG_CODE) => SignInFailure::WrongCode,
        Some(headless::EXPIRED) => SignInFailure::SsoExpired,
        _ => return without_token_refusal(ngx_failure(error)),
    };
    SignInOutcome::failed(reason)
}

/// The outcome of a sign-in with a token the app fetched. When that token is refused
/// (e.g. a proxy drops the `Authorization` header), "invalid token" would name something the user
/// never entered, so it becomes [`SignInFailure::Other`].
pub fn without_token_refusal(outcome: SignInOutcome) -> SignInOutcome {
    match outcome {
        SignInOutcome::Failed {
            reason: SignInFailure::InvalidToken,
            ..
        } => SignInOutcome::failed(SignInFailure::Other),
        outcome => outcome,
    }
}

fn ngx_password_failure(error: InstanceError) -> SignInOutcome {
    match error.code() {
        Some(token::CODE_REQUIRED) => SignInOutcome::CodeRequired,
        Some(token::WRONG_CODE) => SignInOutcome::failed(SignInFailure::WrongCode),
        Some(token::WRONG_CREDENTIALS) => SignInOutcome::failed(SignInFailure::WrongCredentials),
        _ => match error {
            // Paperless-ngx answers neither here; a proxy in front of it may. No token was sent.
            InstanceError::Unauthorized { .. } | InstanceError::Forbidden { .. } => {
                SignInOutcome::failed(SignInFailure::Other)
            }
            error => ngx_failure(error),
        },
    }
}

/// Signs in to a Paperless-ngx Instance with an API Token the user pasted, or the one
/// [`fetch_ngx_api_token`] answered. `client` must send
/// `api_token`. The token is checked with authenticated requests (the API version, then the user
/// it belongs to) before it is accepted. Answers the agreed server too, so the caller can store its
/// version.
pub async fn sign_in_with_api_token(
    client: &dyn PaperlessNgxClient,
    connection: &ConnectionSettings,
    api_token: &str,
) -> SignInStep<(StoredAccount, NgxServer)> {
    let step = check_api_token(client, connection, api_token).await;
    log_step(connection, step.as_ref().map(|(account, _)| account));
    step
}

async fn check_api_token(
    client: &dyn PaperlessNgxClient,
    connection: &ConnectionSettings,
    api_token: &str,
) -> SignInStep<(StoredAccount, NgxServer)> {
    let api_token = api_token.trim();
    if api_token.is_empty() {
        return Err(SignInOutcome::failed(SignInFailure::InvalidToken));
    }
    let server = client.connect().await.map_err(ngx_failure)?;
    let NgxUser {
        id,
        username,
        display_name,
    } = client.current_user().await.map_err(ngx_failure)?;
    let account = StoredAccount {
        kind: InstanceKind::PaperlessNgx,
        connection: connection.clone(),
        credential: api_token.to_owned(),
        user_id: id.to_string(),
        display_name: Some(display_name.unwrap_or(username)),
    };
    Ok((account, server))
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
        InstanceError::ProxyRefused { .. } => SignInOutcome::failed(SignInFailure::ProxyRefused),
        InstanceError::ClientCertificate(problem) => SignInOutcome::failed(problem.into()),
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

/// Signs the Account `id` out: revokes the API Key on the Instance (best effort: errors and timeouts are ignored,
/// so it works offline) and removes the credentials from the store. `client` sends the stored key;
/// it is `None` when there is no usable address. Local state stays.
pub async fn sign_out(
    client: Option<&dyn PaperlessAiClient>,
    store: &SharedCredentialStore,
    id: i64,
) -> Result<(), CredentialError> {
    if let Some(client) = client {
        revoke(client).await;
    }
    on_keyring(store, move |store| store.delete(id)).await?;
    log::info!("signed out");
    Ok(())
}

/// Revokes the API Key `client` sends, best effort: errors and timeouts are only logged.
pub async fn revoke(client: &dyn PaperlessAiClient) {
    match tokio::time::timeout(SIGN_OUT_TIMEOUT, client.sign_out()).await {
        Ok(Ok(())) => log::info!("API Key revoked on the Instance"),
        Ok(Err(error)) => log::warn!("cannot revoke the API Key on the Instance: {error}"),
        Err(_) => log::warn!("the Instance did not answer the sign-out in time"),
    }
}

fn paperless_ai_account(
    connection: &ConnectionSettings,
    api_key: String,
    user: SessionUser,
) -> StoredAccount {
    let display_name = user
        .display_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(user.username);
    StoredAccount {
        kind: InstanceKind::PaperlessAi,
        connection: connection.clone(),
        credential: api_key,
        user_id: user.id.to_string(),
        display_name: Some(display_name),
    }
}

fn failure(error: InstanceError, code_step: bool) -> SignInOutcome {
    let reason = match &error {
        InstanceError::Unauthorized { .. } if error.code() == Some("ticket_expired") => {
            SignInFailure::TicketExpired
        }
        InstanceError::Unauthorized { .. } if error.code() == Some(EXPIRED_SSO_CODE) => {
            SignInFailure::SsoExpired
        }
        InstanceError::Unauthorized { .. } if code_step => SignInFailure::WrongCode,
        InstanceError::Unauthorized { .. } => SignInFailure::WrongCredentials,
        InstanceError::Forbidden { .. } if error.code() == Some("password_login_disabled") => {
            SignInFailure::PasswordLoginDisabled
        }
        InstanceError::Forbidden { .. } => SignInFailure::Forbidden,
        InstanceError::RateLimited { .. } => SignInFailure::RateLimited,
        InstanceError::HttpRefused { .. } => SignInFailure::Refused,
        InstanceError::ProxyRefused { .. } => SignInFailure::ProxyRefused,
        InstanceError::ClientCertificate(problem) => (*problem).into(),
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
    use crate::credentials::{CredentialStore, MemoryStore};
    use crate::instance::fake::{CallKind, FAKE_PASSWORD, FAKE_USERNAME};
    use crate::instance::FakeInstance;
    use serde_json::json;
    use std::sync::Arc;

    const URL: &str = "https://paperless.example.com";

    #[test]
    fn a_refusing_proxy_is_not_a_wrong_credential() {
        let certificate = InstanceError::ClientCertificate;
        for (refused, reason) in [
            (
                InstanceError::ProxyRefused { status: 302 },
                SignInFailure::ProxyRefused,
            ),
            (
                certificate(CertificateProblem::Missing),
                SignInFailure::ClientCertificateMissing,
            ),
            (
                certificate(CertificateProblem::Expired),
                SignInFailure::ClientCertificateExpired,
            ),
        ] {
            let expected = SignInOutcome::failed(reason);
            assert_eq!(failure(refused.clone(), false), expected);
            assert_eq!(failure(refused.clone(), true), expected);
            assert_eq!(ngx_failure(refused.clone()), expected);
            assert_eq!(ngx_password_failure(refused), expected);
        }
    }

    #[tokio::test]
    async fn a_single_sign_on_code_works_once_and_with_its_verifier() {
        let sso = |code, verifier| Credentials::SingleSignOn { code, verifier };
        let expired = |outcome| {
            matches!(
                outcome,
                Err(SignInOutcome::Failed {
                    reason: SignInFailure::SsoExpired,
                    ..
                })
            )
        };
        // Also while password sign-in is off.
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_password_login_disabled()
            .with_sso_code("c-1", "v-1");
        let account = sign_in(&fake, &URL.into(), "pc", sso("c-1", "v-1"))
            .await
            .unwrap();
        assert_eq!(account.kind, InstanceKind::PaperlessAi);
        assert_eq!(account.credential, "pai_fake_1");
        assert!(expired(
            sign_in(&fake, &URL.into(), "pc", sso("c-1", "v-1")).await
        ));

        let fake = FakeInstance::builtin()
            .signed_out()
            .with_sso_code("c-1", "v-1");
        assert!(expired(
            sign_in(&fake, &URL.into(), "pc", sso("c-1", "other")).await
        ));
    }

    #[tokio::test]
    async fn api_token_sign_in_answers_a_paperless_ngx_account() {
        for (api_version, version) in [(9, "2.16.3"), (10, "3.5.1")] {
            let fake = FakeInstance::ngx(api_version).with_version(version);

            let (account, agreed) = sign_in_with_api_token(&fake, &URL.into(), " tok-123 ")
                .await
                .unwrap();

            assert_eq!(
                account,
                StoredAccount {
                    kind: InstanceKind::PaperlessNgx,
                    connection: URL.into(),
                    credential: "tok-123".into(),
                    user_id: "1".into(),
                    display_name: Some("Anna".into())
                }
            );
            assert_eq!(agreed.api_version, api_version);
            assert_eq!(agreed.version.as_deref(), Some(version));
            assert_eq!(fake.call_count(CallKind::NgxConnect), 1);
            assert_eq!(fake.call_count(CallKind::NgxCurrentUser), 1);
        }
    }

    #[tokio::test]
    async fn api_token_sign_in_reports_every_refusal() {
        // Invalid token (401) and blank token.
        let unauthed = FakeInstance::ngx(10).signed_out();
        assert_eq!(
            sign_in_with_api_token(&unauthed, &URL.into(), "wrong").await,
            Err(SignInOutcome::failed(SignInFailure::InvalidToken))
        );
        assert_eq!(
            sign_in_with_api_token(&unauthed, &URL.into(), "   ").await,
            Err(SignInOutcome::failed(SignInFailure::InvalidToken))
        );

        // Unsupported Paperless-ngx version (API < 9).
        let old = FakeInstance::ngx(8).with_version("2.15.3");
        assert_eq!(
            sign_in_with_api_token(&old, &URL.into(), "tok").await,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::NgxVersionTooOld,
                message: Some("2.15.3".into())
            })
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
            sign_in_with_api_token(&fake, &URL.into(), "tok").await,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::HostNotAllowed,
                message: Some("127.0.0.1".into())
            })
        );

        // Offline / unreachable.
        fake.fail_next(
            CallKind::NgxConnect,
            InstanceError::Network("offline".into()),
        );
        assert_eq!(
            sign_in_with_api_token(&fake, &URL.into(), "tok").await,
            Err(SignInOutcome::failed(SignInFailure::Unreachable))
        );
    }

    #[test]
    fn a_refused_ngx_password_never_reads_as_a_refused_token() {
        let unauthorized = |code: Option<&str>| {
            ngx_password_failure(InstanceError::Unauthorized {
                code: code.map(str::to_owned),
                message: None,
            })
        };
        assert_eq!(
            unauthorized(Some(token::CODE_REQUIRED)),
            SignInOutcome::CodeRequired
        );
        for (code, reason) in [
            (Some(token::WRONG_CODE), SignInFailure::WrongCode),
            (
                Some(token::WRONG_CREDENTIALS),
                SignInFailure::WrongCredentials,
            ),
            // A proxy in front of Paperless-ngx.
            (None, SignInFailure::Other),
        ] {
            assert_eq!(unauthorized(code), SignInOutcome::failed(reason));
        }
        assert_eq!(
            ngx_password_failure(InstanceError::RateLimited {
                retry_after_secs: None
            }),
            SignInOutcome::failed(SignInFailure::RateLimited)
        );
        assert_eq!(
            serde_json::to_value(SignInOutcome::CodeRequired).unwrap(),
            serde_json::json!({ "kind": "codeRequired" })
        );
        // The fetched token is refused; other failures stay as they are.
        for (reason, shown) in [
            (SignInFailure::InvalidToken, SignInFailure::Other),
            (SignInFailure::Unreachable, SignInFailure::Unreachable),
        ] {
            assert_eq!(
                without_token_refusal(SignInOutcome::failed(reason)),
                SignInOutcome::failed(shown)
            );
        }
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
    async fn password_sign_in_answers_the_key_and_never_the_password() {
        let fake = FakeInstance::builtin().signed_out();

        let account = sign_in(
            &fake,
            &URL.into(),
            "Paperless-AI Desktop (pc)",
            password(" anna ", FAKE_PASSWORD),
        )
        .await
        .unwrap();

        assert_eq!(
            account,
            StoredAccount {
                kind: InstanceKind::PaperlessAi,
                connection: URL.into(),
                credential: fake.api_key().unwrap(),
                user_id: "1".into(),
                display_name: Some("Anna".into())
            }
        );
        let store = MemoryStore::default();
        store.save(1, &account).unwrap();
        assert!(!store.raw(1).unwrap().contains(FAKE_PASSWORD));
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

        let first = sign_in(&fake, &URL.into(), "pc", password("anna", FAKE_PASSWORD)).await;
        let Err(SignInOutcome::TwoFactor { ticket }) = first else {
            panic!("expected the code step, got {first:?}");
        };

        let wrong = sign_in(
            &fake,
            &URL.into(),
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: "000000",
            },
        )
        .await;
        assert_eq!(
            wrong,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::WrongCode,
                message: Some("Wrong code".into())
            })
        );

        let done = sign_in(
            &fake,
            &URL.into(),
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: " 123456 ",
            },
        )
        .await;
        assert!(done.is_ok(), "{done:?}");
    }

    #[tokio::test]
    async fn expired_ticket_sends_the_user_back_to_the_password() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let Err(SignInOutcome::TwoFactor { ticket }) =
            sign_in(&fake, &URL.into(), "pc", password("anna", FAKE_PASSWORD)).await
        else {
            panic!("expected the code step");
        };
        fake.expire_tickets();

        let outcome = sign_in(
            &fake,
            &URL.into(),
            "pc",
            Credentials::Ticket {
                ticket: &ticket,
                code: "123456",
            },
        )
        .await;
        assert!(matches!(
            outcome,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::TicketExpired,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn failures_carry_the_server_message() {
        let fake = FakeInstance::builtin().signed_out();
        assert_eq!(
            sign_in(&fake, &URL.into(), "pc", password("anna", "wrong")).await,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::WrongCredentials,
                message: Some("Invalid username or password".into())
            })
        );

        let disabled = FakeInstance::builtin()
            .signed_out()
            .with_password_login_disabled();
        assert!(matches!(
            sign_in(
                &disabled,
                &URL.into(),
                "pc",
                password("anna", FAKE_PASSWORD)
            )
            .await,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::PasswordLoginDisabled,
                message: Some(_)
            })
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
            let outcome = sign_in(&fake, &URL.into(), "pc", password("anna", FAKE_PASSWORD)).await;
            assert!(
                matches!(outcome, Err(SignInOutcome::Failed { reason: r, .. }) if r == reason),
                "{outcome:?}"
            );
        }
    }

    #[test]
    fn username_stands_in_for_a_missing_display_name() {
        for display_name in [None, Some("  ".to_owned())] {
            let user = SessionUser {
                id: 7,
                username: "bob".into(),
                display_name,
            };
            let account = paperless_ai_account(&URL.into(), "k".into(), user);
            assert_eq!(account.display_name.as_deref(), Some("bob"));
            assert_eq!(account.user_id, "7");
        }
    }

    #[tokio::test]
    async fn a_pasted_key_is_checked() {
        let fake = FakeInstance::builtin();

        let account = sign_in_with_api_key(&fake, &URL.into(), "  pai_pasted  ")
            .await
            .unwrap();

        assert_eq!(
            account,
            StoredAccount {
                kind: InstanceKind::PaperlessAi,
                connection: URL.into(),
                credential: "pai_pasted".into(),
                user_id: "1".into(),
                display_name: Some("Anna".into())
            }
        );
        assert_eq!(fake.call_count(CallKind::ListDocumentIds), 1);
        assert_eq!(fake.call_count(CallKind::SignIn), 0);
    }

    #[tokio::test]
    async fn an_invalid_key_is_refused() {
        let fake = FakeInstance::builtin().signed_out();
        assert_eq!(
            sign_in_with_api_key(&fake, &URL.into(), "pai_wrong").await,
            Err(SignInOutcome::failed(SignInFailure::InvalidKey))
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &URL.into(), "   ").await,
            Err(SignInOutcome::failed(SignInFailure::InvalidKey))
        );
    }

    #[tokio::test]
    async fn the_legacy_key_is_refused() {
        let fake = FakeInstance::builtin().with_legacy_api_key();
        assert_eq!(
            sign_in_with_api_key(&fake, &URL.into(), "global-key").await,
            Err(SignInOutcome::failed(SignInFailure::NotPersonalKey))
        );
    }

    #[tokio::test]
    async fn key_check_failures_are_reported() {
        let fake = FakeInstance::builtin();
        fake.fail_next(
            CallKind::ListDocumentIds,
            InstanceError::Network("down".into()),
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &URL.into(), "pai_x").await,
            Err(SignInOutcome::failed(SignInFailure::Unreachable))
        );
        fake.fail_next(
            CallKind::ListDocumentIds,
            InstanceError::Forbidden {
                code: Some("missing_scope".into()),
                message: Some("This API key lacks the read permission".into()),
            },
        );
        assert_eq!(
            sign_in_with_api_key(&fake, &URL.into(), "pai_x").await,
            Err(SignInOutcome::Failed {
                reason: SignInFailure::Forbidden,
                message: Some("This API key lacks the read permission".into())
            })
        );
    }

    fn stored() -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            connection: URL.into(),
            credential: "pai_fake_0".into(),
            user_id: "1".into(),
            display_name: Some("Anna".into()),
        }
    }

    #[tokio::test]
    async fn sign_out_revokes_the_key_and_forgets_it() {
        let fake = FakeInstance::builtin();
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        store.save(1, &stored()).unwrap();

        sign_out(Some(&fake), &store, 1).await.unwrap();

        assert_eq!(fake.call_count(CallKind::SignOut), 1);
        assert_eq!(fake.api_key(), None);
        assert!(store.load(1).unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_works_offline() {
        let fake = FakeInstance::builtin();
        fake.fail_next(CallKind::SignOut, InstanceError::Network("offline".into()));
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        store.save(1, &stored()).unwrap();

        sign_out(Some(&fake), &store, 1).await.unwrap();
        assert!(store.load(1).unwrap().is_none());

        // Nothing stored and no client: still fine.
        sign_out(None, &store, 1).await.unwrap();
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
                    id: 4,
                    kind: InstanceKind::PaperlessAi,
                    instance_url: URL.into(),
                    user_id: "1".into(),
                    display_name: "Anna".into(),
                    name: "Anna".into()
                },
                added: true
            })
            .unwrap(),
            json!({ "kind": "signedIn", "account": { "id": 4, "kind": "paperlessAi", "instanceUrl": URL, "userId": "1", "displayName": "Anna", "name": "Anna" }, "added": true })
        );
    }

    #[test]
    fn account_list_serializes_for_the_frontend() {
        let entry = AccountEntry {
            account: AccountSummary {
                id: 4,
                kind: InstanceKind::PaperlessAi,
                instance_url: URL.into(),
                user_id: "1".into(),
                display_name: "Anna".into(),
                name: "Private".into(),
            },
            state: AccountState::SignedOut,
            signed_in: false,
        };
        assert_eq!(
            serde_json::to_value(entry).unwrap(),
            json!({
                "account": {
                    "id": 4, "kind": "paperlessAi", "instanceUrl": URL, "userId": "1",
                    "displayName": "Anna", "name": "Private"
                },
                "state": "signedOut",
                "signedIn": false
            })
        );
    }
}
