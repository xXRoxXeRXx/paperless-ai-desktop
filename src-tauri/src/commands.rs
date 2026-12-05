//! Tauri commands: the backend side of the frontend's desktop adapter.

use crate::account::{self, AccountSummary, Credentials, SignInFailure, SignInOutcome};
use crate::binding::{self, AccountStatus};
use crate::credentials::{CredentialStore, StoredAccount};
use crate::db;
use crate::file_types;
use crate::instance::address::{check_url, document_url, normalise_url, UrlPolicy};
use crate::instance::{
    self, connect::InstanceCheck, HttpInstanceClient, InstanceKind, NgxInstanceClient,
};
use crate::instance_settings;
use crate::locale::{self, CurrentLocale};
use crate::preferences;
use crate::problems;
use crate::remote_index::RemoteIndex;
use crate::removable::ActiveRemovableVolumes;
use crate::scanner;
use crate::sync::control::SyncControl;
use crate::sync::status::{SyncStatus, SyncStatusBoard};
use crate::watched_folders::availability::FolderAvailability;
use crate::watched_folders::{
    self, cancel::FolderCancellations, exclusions::ExclusionError, scan_requests::ScanRequests,
    AddFolderError, WatchedFolderSummary,
};
use crate::watcher::FolderWatcher;
use serde::Serialize;
use sqlx::SqlitePool;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

/// The frontend event that tells the main window to reload the Watched Folders (a folder became
/// available or unavailable, or moved to another drive letter).
pub const WATCHED_FOLDERS_CHANGED: &str = "watched-folders-changed";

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

/// The Account from the OS keyring and whether the local state belongs to it. An unreadable
/// keyring counts as signed out.
#[tauri::command]
pub async fn get_account(app: AppHandle) -> Result<AccountStatus, String> {
    let store = app.state::<SharedCredentialStore>().inner().clone();
    let Some(stored) = store.load().ok().flatten() else {
        return Ok(AccountStatus::SignedOut);
    };
    let pool = app.state::<SqlitePool>();
    binding::status_for(&pool, AccountSummary::from(&stored))
        .await
        .map_err(|error| error.to_string())
}

/// The user confirmed signing in to a different Account: forget the Synchronization history of
/// every Watched Folder and bind the state to the signed-in Account.
#[tauri::command]
pub async fn reset_sync_history(app: AppHandle) -> Result<AccountSummary, String> {
    let store = app.state::<SharedCredentialStore>().inner().clone();
    let stored = store
        .load()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "nobody is signed in".to_owned())?;
    let account = AccountSummary::from(&stored);
    let pool = app.state::<SqlitePool>();
    binding::reset_sync_history(&pool, &account)
        .await
        .map_err(|error| error.to_string())?;
    // Every Local File is checked again.
    scan_all(&app).await;
    Ok(account)
}

/// Every Watched Folder with its path and the number of Local Files per state.
#[tauri::command]
pub async fn list_watched_folders(app: AppHandle) -> Result<Vec<WatchedFolderSummary>, String> {
    let pool = app.state::<SqlitePool>();
    watched_folders::list(&pool, &app.state::<FolderAvailability>())
        .await
        .map_err(|error| error.to_string())
}

/// Adds a folder as a Watched Folder. A folder that equals, lies inside or contains an existing
/// Watched Folder is refused.
#[tauri::command]
pub async fn add_watched_folder(
    app: AppHandle,
    path: String,
) -> Result<WatchedFolderSummary, AddFolderError> {
    let pool = app.state::<SqlitePool>();
    let volumes = app.state::<ActiveRemovableVolumes>();
    let folder = watched_folders::add_on_volumes(&pool, &volumes, &path).await?;
    if let Err(error) = app.state::<FolderWatcher>().watch(&folder.path) {
        log::warn!("cannot watch '{}': {error}", folder.path);
    }
    app.state::<ScanRequests>().request(folder.id);
    Ok(folder)
}

/// Replaces the Exclusion Patterns of a Watched Folder, forgets Local Files that are now excluded
/// (their Documents stay) and scans the folder again. Returns the patterns as stored.
#[tauri::command]
pub async fn set_exclusion_patterns(
    app: AppHandle,
    folder_id: i64,
    patterns: Vec<String>,
) -> Result<Vec<String>, ExclusionError> {
    let pool = app.state::<SqlitePool>();
    let scans = app.state::<ScanRequests>();
    watched_folders::set_exclusion_patterns(&pool, &scans, folder_id, patterns).await
}

/// Removes a Watched Folder and forgets its Local Files. Files on disk and Documents stay.
#[tauri::command]
pub async fn remove_watched_folder(app: AppHandle, id: i64) -> Result<bool, String> {
    let pool = app.state::<SqlitePool>();
    let cancellations = app.state::<FolderCancellations>();
    if let Ok(Some(folder)) = crate::db::folders::get_folder(&pool, id).await {
        let _ = app.state::<FolderWatcher>().unwatch(&folder.path);
    }
    app.state::<FolderAvailability>().mark(id, true);
    watched_folders::remove(&pool, &cancellations, id)
        .await
        .map_err(|error| error.to_string())
}

/// Whether adding a Watched Folder must first show the Companion Mode warning.
#[tauri::command]
pub async fn companion_warning_needed(app: AppHandle) -> bool {
    let pool = app.state::<SqlitePool>();
    instance_settings::companion_warning_needed(&pool).await
}

/// The user chose "Don't show again" in the Companion Mode warning.
#[tauri::command]
pub async fn dismiss_companion_warning(app: AppHandle) -> Result<(), String> {
    let pool = app.state::<SqlitePool>();
    instance_settings::dismiss_companion_warning(&pool)
        .await
        .map_err(|error| error.to_string())
}

/// Whether Synchronization is paused.
#[tauri::command]
pub fn get_sync_paused(app: AppHandle) -> bool {
    app.state::<SyncControl>().is_paused()
}

/// Pauses Synchronization: no new Local File starts; uploads already running finish. Stays
/// paused across restarts.
#[tauri::command]
pub async fn pause_sync(app: AppHandle) -> Result<(), String> {
    pause(&app).await
}

/// Resumes Synchronization and lets the queue runner look for work at once.
#[tauri::command]
pub async fn resume_sync(app: AppHandle) -> Result<(), String> {
    resume(&app).await
}

/// Pauses Synchronization (main window and tray): stored first, then the in-memory flag; the
/// status board says Paused.
pub(crate) async fn pause(app: &AppHandle) -> Result<(), String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    let control = app.state::<SyncControl>().inner().clone();
    control
        .pause(&pool)
        .await
        .map_err(|error| error.to_string())?;
    app.state::<SyncStatusBoard>().set(SyncStatus::Paused);
    Ok(())
}

/// Resumes Synchronization (main window and tray).
pub(crate) async fn resume(app: &AppHandle) -> Result<(), String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    let control = app.state::<SyncControl>().inner().clone();
    control
        .resume(&pool)
        .await
        .map_err(|error| error.to_string())?;
    // The runner, woken now, reports Synchronizing when work is due.
    let status = app.state::<SyncStatusBoard>();
    if status.get() == SyncStatus::Paused {
        status.set(SyncStatus::Synchronized);
    }
    Ok(())
}

/// Before an update installs: pauses Synchronization and waits for running uploads (at most five
/// minutes). Remembers whether it was running, so the restarted app resumes it.
#[tauri::command]
pub async fn prepare_update(app: AppHandle) -> Result<(), String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    let control = app.state::<SyncControl>().inner().clone();
    let result = crate::update::prepare(&pool, &control, crate::update::WAIT_FOR_UPLOADS).await;
    if control.is_paused() {
        app.state::<SyncStatusBoard>().set(SyncStatus::Paused);
    }
    result.map_err(|error| error.to_string())
}

/// The update did not install: resumes Synchronization if `prepare_update` paused it.
#[tauri::command]
pub async fn abandon_update(app: AppHandle) -> Result<(), String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    let control = app.state::<SyncControl>().inner().clone();
    if crate::update::abandon(&pool, &control)
        .await
        .map_err(|error| error.to_string())?
    {
        let status = app.state::<SyncStatusBoard>();
        if status.get() == SyncStatus::Paused {
            status.set(SyncStatus::Synchronized);
        }
    }
    Ok(())
}

/// Every Failed Synchronization, most recent first.
#[tauri::command]
pub async fn list_failed_synchronizations(
    app: AppHandle,
) -> Result<Vec<problems::FailedSynchronization>, String> {
    let pool = app.state::<SqlitePool>();
    problems::list(&pool)
        .await
        .map_err(|error| error.to_string())
}

/// Puts the given Failed Synchronizations (all when `ids` is missing) back in the queue and lets
/// the runner start on them at once. Returns how many.
#[tauri::command]
pub async fn retry_failed_synchronizations(
    app: AppHandle,
    ids: Option<Vec<i64>>,
) -> Result<u64, String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    let count = problems::retry(&pool, ids.as_deref())
        .await
        .map_err(|error| error.to_string())?;
    app.state::<SyncControl>().wake();
    crate::tray::refresh_failed(&app);
    Ok(count)
}

/// Why "Show in folder" did not work.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RevealError {
    /// Neither the file nor its folder exists any more.
    NotFound,
    /// The file manager could not be opened.
    Failed { message: String },
}

/// Shows a Local File in Explorer / Finder / the file manager. The path comes from the database,
/// never from the frontend. When the file is gone, the nearest folder that still exists opens.
#[tauri::command]
pub async fn reveal_local_file(app: AppHandle, id: i64) -> Result<(), RevealError> {
    let pool = app.state::<SqlitePool>();
    let target = problems::reveal_target(&pool, id)
        .await
        .map_err(|error| RevealError::Failed {
            message: error.to_string(),
        })?
        .ok_or(RevealError::NotFound)?;
    let result = match target {
        problems::RevealTarget::File(path) => tauri_plugin_opener::reveal_item_in_dir(path),
        problems::RevealTarget::Folder(path) => tauri_plugin_opener::open_path(path, None::<&str>),
    };
    result.map_err(|error| RevealError::Failed {
        message: error.to_string(),
    })
}

/// The Activity log, newest first (at most 500 entries).
#[tauri::command]
pub async fn list_activity(app: AppHandle) -> Result<Vec<db::activity::ActivityEntry>, String> {
    let pool = app.state::<SqlitePool>();
    db::activity::list(&pool)
        .await
        .map_err(|error| error.to_string())
}

/// Opens Document `document_id` of the signed-in Instance in the browser (Paperless-AI:
/// `<Instance>/documents/<id>`, Paperless-ngx: `<Instance>/documents/<id>/details`). The address
/// and the kind come from the stored Account, never from the frontend.
#[tauri::command]
pub async fn open_document(app: AppHandle, document_id: i64) -> Result<(), String> {
    let stored = app
        .state::<SharedCredentialStore>()
        .load()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "not signed in".to_owned())?;
    let url = document_url(&stored.instance_url, stored.kind, document_id)
        .ok_or_else(|| format!("not a web address: {}", stored.instance_url))?;
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|error| error.to_string())
}

/// The stored settings for language, theme, accent and upload parallelism.
#[tauri::command]
pub async fn get_preferences(app: AppHandle) -> preferences::Preferences {
    let pool = app.state::<SqlitePool>();
    preferences::load(&pool).await
}

/// Stores the settings and applies what the backend owns at once: the Rust-side locale (tray) and
/// the upload parallelism (the runner reads it at the start of each run, and is woken for it).
#[tauri::command]
pub async fn set_preferences(
    app: AppHandle,
    preferences: preferences::Preferences,
) -> Result<preferences::Preferences, String> {
    let pool = app.state::<SqlitePool>();
    // The login item changes first: when the system refuses, nothing is stored and the window
    // shows the previous value again.
    if preferences::load(&pool).await.start_with_system != preferences.start_with_system {
        crate::autostart::apply(&app, preferences.start_with_system)?;
    }
    preferences::save(&pool, &preferences)
        .await
        .map_err(|error| error.to_string())?;
    app.state::<CurrentLocale>()
        .set(locale::for_setting(preferences.language));
    app.state::<SyncControl>().wake();
    Ok(preferences)
}

/// The archive mode of the signed-in Instance as last read from `/api/session`; `None` until the
/// first read.
#[tauri::command]
pub async fn get_archive_mode(app: AppHandle) -> Option<instance::ArchiveMode> {
    let pool = app.state::<SqlitePool>();
    instance_settings::archive_mode(&pool).await
}

/// Archive mode and Paperless-AI version of the signed-in Instance, as last read from it.
#[tauri::command]
pub async fn get_instance_info(app: AppHandle) -> instance_settings::InstanceInfo {
    let pool = app.state::<SqlitePool>();
    instance_settings::info(&pool).await
}

/// Stores the Account setting "Tika is enabled in Paperless-ngx" and rescans every Watched Folder,
/// so Office documents and e-mails are picked up, or forgotten locally (nothing changes on the
/// Instance).
#[tauri::command]
pub async fn set_tika_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    let pool = app.state::<SqlitePool>().inner().clone();
    file_types::set_tika_enabled(&pool, enabled)
        .await
        .map_err(|error| error.to_string())?;
    log::info!(
        "Tika in Paperless-ngx: {}",
        if enabled { "on" } else { "off" }
    );
    if let Err(error) = scanner::request_all(&pool, &app.state::<ScanRequests>()).await {
        log::warn!("cannot request a scan of the watched folders: {error}");
    }
    Ok(())
}

/// The app's source repository, from `Cargo.toml`.
pub const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// Opens the app's source repository in the browser. The address is fixed here, so the webview
/// cannot open other addresses through this command.
#[tauri::command]
pub fn open_repository() -> Result<(), String> {
    tauri_plugin_opener::open_url(REPOSITORY_URL, None::<&str>).map_err(|error| error.to_string())
}

/// Opens the folder with the app's log files in Explorer / Finder / the file manager. The path
/// is resolved here, never taken from the frontend.
#[tauri::command]
pub fn open_log_folder(app: AppHandle) -> Result<(), String> {
    let folder = app
        .path()
        .app_log_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    tauri_plugin_opener::open_path(folder, None::<&str>).map_err(|error| error.to_string())
}

/// The overall Synchronization state; changes arrive as the `sync-status` event.
#[tauri::command]
pub fn get_sync_status(app: AppHandle) -> SyncStatus {
    app.state::<SyncStatusBoard>().get()
}

/// Signs out (also to cancel signing in to a different Account): revokes the API Key on a
/// Paperless-AI Instance when it can be reached and removes it from the keyring. A Paperless-ngx
/// Instance is not asked at all: it has no API to revoke a token. Watched Folders, Local Files
/// and the binding stay.
#[tauri::command]
pub async fn sign_out(app: AppHandle) -> Result<(), String> {
    let store = app.state::<SharedCredentialStore>().inner().clone();
    let client = store
        .load()
        .ok()
        .flatten()
        .and_then(|stored| revoking_client(&stored));
    let client = client
        .as_ref()
        .map(|client| client as &dyn instance::PaperlessAiClient);
    account::sign_out(client, store.as_ref())
        .await
        .map_err(|error| error.to_string())
}

/// The client that revokes the stored credentials at sign-out: only a Paperless-AI Instance can
/// revoke its API Key. Paperless-ngx has no API to revoke a token, so it is not asked at all.
fn revoking_client(stored: &StoredAccount) -> Option<HttpInstanceClient> {
    match stored.kind {
        InstanceKind::PaperlessAi => {
            HttpInstanceClient::new(&stored.instance_url, Some(stored.api_key.clone())).ok()
        }
        InstanceKind::PaperlessNgx => None,
    }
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
    let outcome = account::sign_in_with_api_key(&client, store.as_ref(), &url, &api_key).await;
    refresh_after_sign_in(&app, &client, &outcome).await;
    check_binding(&app, outcome).await
}

/// Signs in to a Paperless-ngx Instance with an API Token the user pasted, after checking it with
/// authenticated requests; stores the agreed API version and the Paperless-ngx version.
#[tauri::command]
pub async fn sign_in_with_api_token(
    app: AppHandle,
    url: String,
    api_token: String,
) -> SignInOutcome {
    let url = match allowed_url(&url).await {
        Ok(url) => url,
        Err(outcome) => return outcome,
    };
    let Ok(client) = NgxInstanceClient::new(&url, &api_token) else {
        return SignInOutcome::failed(SignInFailure::InvalidToken);
    };
    let store = app.state::<SharedCredentialStore>().inner().clone();
    let (outcome, server) =
        account::sign_in_with_api_token(&client, store.as_ref(), &url, &api_token).await;
    if let (SignInOutcome::SignedIn { .. }, Some(server)) = (&outcome, server) {
        instance_settings::store_ngx(&app.state::<SqlitePool>(), &server).await;
    }
    check_binding(&app, outcome).await
}

/// After a successful sign-in, re-reads what the Instance allows (FR-11: Office files), with the
/// client that now holds the new API Key.
async fn refresh_after_sign_in(
    app: &AppHandle,
    client: &HttpInstanceClient,
    outcome: &SignInOutcome,
) {
    if matches!(outcome, SignInOutcome::SignedIn { .. }) {
        let pool = app.state::<SqlitePool>();
        instance_settings::refresh(&pool, client).await;
    }
}

/// At start: re-reads what the Instance allows for the stored Account, in the background.
/// Offline, the values from the last run stay.
pub fn refresh_at_start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let store = app.state::<SharedCredentialStore>().inner().clone();
        let Ok(Some(stored)) = store.load() else {
            return;
        };
        let pool = app.state::<SqlitePool>();
        match stored.kind {
            InstanceKind::PaperlessAi => {
                let Ok(client) =
                    HttpInstanceClient::new(&stored.instance_url, Some(stored.api_key.clone()))
                else {
                    return;
                };
                instance_settings::refresh(&pool, &client).await;
            }
            InstanceKind::PaperlessNgx => {
                let Ok(client) = NgxInstanceClient::new(&stored.instance_url, &stored.api_key)
                else {
                    return;
                };
                match client.connect().await {
                    Ok(server) => instance_settings::store_ngx(&pool, &server).await,
                    Err(error) => log::warn!("cannot read the Paperless-ngx version: {error}"),
                }
            }
        }
        // The initial scan, with the Office setting just read. Not while the local state belongs
        // to another Account and the user has not decided yet.
        if let Ok(AccountStatus::SignedIn { .. }) =
            binding::status_for(&pool, AccountSummary::from(&stored)).await
        {
            scan_all(&app).await;
        }
    });
}

/// Watches every Watched Folder, then, in the background, refreshes the remote checksum index and
/// asks the scanner to scan each folder (a full scan). The index comes first, so the files the
/// scan finds are compared against the current archive.
async fn scan_all(app: &AppHandle) {
    // Signed in with the bound Account (again): a 401 that stopped the queue no longer holds.
    if app.state::<SyncStatusBoard>().clear_sign_in_required() {
        app.state::<SyncControl>().wake();
    }
    let pool = app.state::<SqlitePool>().inner().clone();
    if let Err(error) = app.state::<FolderWatcher>().watch_all(&pool).await {
        log::warn!("cannot watch the watched folders: {error}");
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(client) = bound_client(&app).await {
            let index = app.state::<RemoteIndex>().inner().clone();
            if let Err(error) = index.refresh(&pool, client.as_ref()).await {
                log::warn!("cannot refresh the remote checksum index: {error}");
            }
        }
        if let Err(error) = scanner::request_all(&pool, &app.state::<ScanRequests>()).await {
            log::warn!("cannot request a scan of the watched folders: {error}");
        }
    });
}

/// The stored Account, when the local state is bound to it; `None` when signed out or while the
/// user has not decided about a different Account.
async fn bound_account(app: &AppHandle) -> Option<StoredAccount> {
    let stored = app.state::<SharedCredentialStore>().load().ok()??;
    let pool = app.state::<SqlitePool>();
    match binding::status_for(&pool, AccountSummary::from(&stored)).await {
        Ok(AccountStatus::SignedIn { .. }) => Some(stored),
        _ => None,
    }
}

/// The client the sync engine uses for the bound Account, of either kind of Instance.
pub async fn sync_client(app: &AppHandle) -> Option<Arc<dyn instance::InstanceClient>> {
    let stored = bound_account(app).await?;
    match stored.kind {
        InstanceKind::PaperlessAi => bound_client(app)
            .await
            .map(|client| client as Arc<dyn instance::InstanceClient>),
        InstanceKind::PaperlessNgx => {
            let pool = app.state::<SqlitePool>();
            let api_version = instance_settings::api_version(&pool).await;
            ngx_client(&stored, api_version)
                .map(|client| client as Arc<dyn instance::InstanceClient>)
        }
    }
}

/// One Paperless-ngx client per Account, kept between runs so the version is negotiated once.
fn ngx_client(stored: &StoredAccount, api_version: Option<u32>) -> Option<Arc<NgxInstanceClient>> {
    type Cached = Option<(String, String, Arc<NgxInstanceClient>)>;
    static CLIENT: std::sync::Mutex<Cached> = std::sync::Mutex::new(None);
    let mut cached = CLIENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((url, token, client)) = cached.as_ref() {
        if *url == stored.instance_url && *token == stored.api_key {
            return Some(client.clone());
        }
    }
    let mut client = NgxInstanceClient::new(&stored.instance_url, &stored.api_key).ok()?;
    if let Some(api_version) = api_version {
        client = client.with_api_version(api_version);
    }
    let client = Arc::new(client);
    *cached = Some((
        stored.instance_url.clone(),
        stored.api_key.clone(),
        client.clone(),
    ));
    Some(client)
}

/// A Paperless-AI client for the bound Account (see [`bound_account`]). Its checksum lookup reads
/// the remote checksum index. The sync engine takes it as `Arc<dyn InstanceClient>` (an upcast,
/// [`sync_client`]). `None` for a Paperless-ngx Account: nothing may send Paperless-AI requests
/// with its token.
pub async fn bound_client(app: &AppHandle) -> Option<Arc<dyn instance::PaperlessAiClient>> {
    let stored = bound_account(app).await?;
    if stored.kind != InstanceKind::PaperlessAi {
        return None;
    }
    let pool = app.state::<SqlitePool>();
    let client = HttpInstanceClient::new(&stored.instance_url, Some(stored.api_key))
        .ok()?
        .with_checksum_index(pool.inner().clone());
    Some(Arc::new(client))
}

/// After a successful sign-in: is the local state the signed-in Account's? Binds it when nothing
/// was bound; answers `accountChanged` when it belongs to another Account.
async fn check_binding(app: &AppHandle, outcome: SignInOutcome) -> SignInOutcome {
    let SignInOutcome::SignedIn { account } = outcome else {
        return outcome;
    };
    let pool = app.state::<SqlitePool>();
    match binding::status_for(&pool, account).await {
        Ok(AccountStatus::AccountChanged { account }) => SignInOutcome::AccountChanged { account },
        Ok(AccountStatus::SignedIn { account }) => {
            scan_all(app).await;
            SignInOutcome::SignedIn { account }
        }
        Ok(AccountStatus::SignedOut) | Err(_) => {
            // The state cannot be checked: do not stay signed in with an unknown binding.
            let _ = app.state::<SharedCredentialStore>().delete();
            SignInOutcome::failed(SignInFailure::Other)
        }
    }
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
    let outcome = account::sign_in(&client, store.as_ref(), &url, device_name, credentials).await;
    refresh_after_sign_in(app, &client, &outcome).await;
    check_binding(app, outcome).await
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

    fn stored(kind: InstanceKind) -> StoredAccount {
        StoredAccount {
            kind,
            instance_url: "https://paperless.example".into(),
            api_key: "secret".into(),
            user_id: "3".into(),
            display_name: Some("Anna".into()),
        }
    }

    #[test]
    fn sign_out_revokes_only_a_paperless_ai_key() {
        let client = revoking_client(&stored(InstanceKind::PaperlessAi)).expect("a client");
        assert_eq!(client.base_url(), "https://paperless.example");
        assert!(
            revoking_client(&stored(InstanceKind::PaperlessNgx)).is_none(),
            "no request may go to Paperless-ngx at sign-out"
        );
    }

    #[tokio::test]
    async fn signing_out_of_paperless_ngx_keeps_the_local_state() {
        use crate::db::{folders, local_files, test_pool};
        let pool = test_pool().await;
        let folder = folders::add_folder(&pool, "/scans", None).await.unwrap();
        local_files::upsert_discovered(&pool, folder, "a.pdf", 1, 1)
            .await
            .unwrap();
        let store = crate::credentials::MemoryStore::default();
        store.save(&stored(InstanceKind::PaperlessNgx)).unwrap();

        let client = revoking_client(&store.load().unwrap().unwrap());
        account::sign_out(
            client
                .as_ref()
                .map(|c| c as &dyn instance::PaperlessAiClient),
            &store,
        )
        .await
        .unwrap();

        assert!(store.load().unwrap().is_none());
        assert_eq!(folders::get_folders(&pool).await.unwrap().len(), 1);
        assert_eq!(
            local_files::list_for_folder(&pool, folder)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn repository_url_is_the_github_repository() {
        assert_eq!(
            REPOSITORY_URL,
            "https://github.com/xXRoxXeRXx/paperless-ai-desktop"
        );
    }
}
