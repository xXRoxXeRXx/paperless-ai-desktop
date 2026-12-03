//! Tauri commands: the backend side of the frontend's desktop adapter.

use crate::account::{self, AccountSummary, Credentials, SignInFailure, SignInOutcome};
use crate::credentials::CredentialStore;
use crate::instance::address::{check_url, normalise_url, UrlPolicy};
use crate::instance::{self, connect::InstanceCheck, HttpInstanceClient};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

/// The credential store the app uses, managed as Tauri state.
pub type SharedCredentialStore = Arc<dyn CredentialStore>;

/// The version of the running app, taken from the Rust package.
#[tauri::command]
pub fn get_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Checks an Instance address the user typed: HTTP policy, reachability, version, archive mode.
#[tauri::command]
pub async fn check_instance(url: String) -> InstanceCheck {
    instance::connect::check_instance(&url).await
}

/// The device name the sign-in form starts with: `Paperless-AI Desktop (<host name>)`.
#[tauri::command]
pub fn default_device_name() -> String {
    account::this_device_name()
}

/// The signed-in Account from the OS keyring, or `None` when nobody is signed in or the keyring
/// cannot be read.
#[tauri::command]
pub fn get_account(app: AppHandle) -> Option<AccountSummary> {
    let store = app.state::<SharedCredentialStore>();
    store
        .load()
        .ok()
        .flatten()
        .map(|stored| AccountSummary::from(&stored))
}

/// Signs in with username and password. Answers `twoFactor` when a code is needed.
#[tauri::command]
pub async fn sign_in(
    app: AppHandle,
    url: String,
    username: String,
    password: String,
    device_name: String,
) -> SignInOutcome {
    let credentials = Credentials::Password {
        username: &username,
        password: &password,
    };
    run_sign_in(&app, &url, &device_name, credentials).await
}

/// The second sign-in step: the two-factor code with the ticket from [`sign_in`].
#[tauri::command]
pub async fn sign_in_with_code(
    app: AppHandle,
    url: String,
    ticket: String,
    code: String,
    device_name: String,
) -> SignInOutcome {
    let credentials = Credentials::Ticket {
        ticket: &ticket,
        code: &code,
    };
    run_sign_in(&app, &url, &device_name, credentials).await
}

/// Signs in with an API Key the user pasted, after checking it with an authenticated request.
#[tauri::command]
pub async fn sign_in_with_api_key(app: AppHandle, url: String, api_key: String) -> SignInOutcome {
    let url = match allowed_url(&url).await {
        Ok(url) => url,
        Err(outcome) => return outcome,
    };
    let Ok(client) = HttpInstanceClient::new(&url, Some(api_key.trim().to_owned())) else {
        return SignInOutcome::failed(SignInFailure::Refused);
    };
    let store = app.state::<SharedCredentialStore>().inner().clone();
    account::sign_in_with_api_key(&client, store.as_ref(), &url, &api_key).await
}

/// The address was checked on the connect screen; apply the HTTP policy again anyway, so no
/// password or API Key is sent where the policy forbids it.
async fn allowed_url(url: &str) -> Result<String, SignInOutcome> {
    let url = normalise_url(url);
    match check_url(&url).await {
        Ok(UrlPolicy::Allowed { .. }) => Ok(url),
        _ => Err(SignInOutcome::failed(SignInFailure::Refused)),
    }
}

async fn run_sign_in(
    app: &AppHandle,
    url: &str,
    device_name: &str,
    credentials: Credentials<'_>,
) -> SignInOutcome {
    let url = match allowed_url(url).await {
        Ok(url) => url,
        Err(outcome) => return outcome,
    };
    let Ok(client) = HttpInstanceClient::new(&url, None) else {
        return SignInOutcome::failed(SignInFailure::Refused);
    };
    let store = app.state::<SharedCredentialStore>().inner().clone();
    account::sign_in(&client, store.as_ref(), &url, device_name, credentials).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_is_the_package_version() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        assert_eq!(get_app_version(), env!("CARGO_PKG_VERSION"));
        assert_eq!(config["version"], get_app_version());
    }
}
