//! Tauri commands: the backend side of the frontend's desktop adapter.

use crate::account::{self, AccountEntry, Credentials, SignInFailure, SignInOutcome, SignInStep};
use crate::accounts::{AccountRuntime, Accounts};
use crate::credentials::{CredentialError, StoredAccount};
use crate::db;
use crate::file_types;
use crate::identity_provider::ProviderSignIn;
use crate::instance::address::{check_url, document_url, normalise_url, UrlPolicy};
use crate::instance::{
    self,
    client_certificate::{CertificateFileProblem, CertificateInfo, CheckedCertificates},
    connect::InstanceCheck,
    options::{EnteredCertificate, EnteredOptions, InvalidOptions},
    ClientCertificate, ConnectionSettings, HttpInstanceClient, NgxInstanceClient,
    SingleSignOnOffer,
};
use crate::instance_session::SignInRefresh;
use crate::instance_settings;
use crate::locale::{self, CurrentLocale};
use crate::logging;
use crate::preferences;
use crate::problems;
use crate::sent_files::{self, FilesToSend, SendReport};
use crate::single_sign_on::{self, BrowserAnswer, Returned, SignInTarget, SingleSignOn};
use crate::sync::SyncStatus;
use crate::watched_folders::paths::FolderPath;
use crate::watched_folders::{
    self, exclusions::ExclusionError, tag::TagError, AddFolderError, SharedFolder,
    WatchedFolderSummary,
};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};

/// The app database as Tauri state (the Account databases belong to [`Accounts`]).
pub struct AppDatabase(pub SqlitePool);

/// The frontend event that tells the window to ask for the Accounts again: credentials the keyring
/// did not give out at start can be read now, or an Account was signed out or removed.
pub const ACCOUNTS_CHANGED: &str = "accounts-changed";

/// The frontend event that tells the window that the sign-in held since `otherUser` is gone without
/// the user's answer, so it closes the question.
pub const OTHER_USER_DECLINED: &str = "other-user-declined";

/// The Account a command names. An unknown id is an error, never a fallback to another Account.
fn account(app: &AppHandle, id: i64) -> Result<AccountRuntime, String> {
    app.state::<Accounts>()
        .get(id)
        .ok_or_else(|| format!("there is no usable Account {id}"))
}

/// The version of the running app, taken from the Rust package.
#[tauri::command]
pub fn get_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Whether the app looks for updates and installs them. The Microsoft Store updates its own copy.
#[tauri::command]
pub fn updates_itself() -> bool {
    !crate::store_package::is_store_package()
}

/// Checks an Instance address the user typed with its advanced sign-in options: HTTP policy,
/// reachability, version, archive mode. `account_id` is the Account the user signs in to again; what
/// `options` leaves out is what is stored for it.
#[tauri::command]
pub async fn check_instance(
    app: AppHandle,
    url: String,
    account_id: Option<i64>,
    options: Option<EnteredOptions>,
) -> InstanceCheck {
    let entered = options.unwrap_or_default();
    let Ok(stored) = stored_connection(&app, account_id, &entered).await else {
        return InstanceCheck::StoredOptionsUnavailable;
    };
    let checked = checked_certificate(&app, &entered);
    instance::connect::check_instance(&url, &entered, stored.as_ref(), checked).await
}

/// What the window may know of the advanced sign-in options stored for an Account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOptions {
    pub proxy_header_names: Vec<String>,
    pub client_certificate: Option<CertificateInfo>,
}

/// The advanced sign-in options stored for an Account, without their secrets. Fails when they cannot
/// be read right now.
#[tauri::command]
pub async fn get_stored_options(app: AppHandle, account_id: i64) -> Result<StoredOptions, String> {
    let accounts = app.state::<Accounts>().inner().clone();
    let stored = accounts
        .stored_connection(account_id)
        .await
        .map_err(|error| unreadable_connection(account_id, error).to_string())?;
    let secrets = stored.map(|stored| stored.secrets).unwrap_or_default();
    Ok(StoredOptions {
        proxy_header_names: secrets
            .proxy_headers
            .into_iter()
            .map(|header| header.name)
            .collect(),
        client_certificate: secrets
            .client_certificate
            .map(|certificate| certificate.info().clone()),
    })
}

/// The answer of [`read_client_certificate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReadCertificate {
    /// It can be used; `id` names it in the options of the address check and the sign-in.
    Read {
        id: u64,
        info: CertificateInfo,
    },
    Refused {
        problem: CertificateFileProblem,
    },
}

/// Reads and checks the PKCS#12 file the user chose. Nothing is sent, and the window gets only the
/// subject and the expiry. `in_use` is the certificate the window goes on with if the user drops this
/// file.
#[tauri::command]
pub async fn read_client_certificate(
    app: AppHandle,
    path: String,
    password: String,
    in_use: Option<u64>,
) -> Result<ReadCertificate, String> {
    let id = app.state::<CheckedCertificates>().begin();
    let read = tauri::async_runtime::spawn_blocking(move || {
        ClientCertificate::read(std::path::Path::new(&path), &password)
    })
    .await
    .map_err(|_| "the file could not be checked".to_owned())?;
    Ok(match read {
        Ok(certificate) => {
            let info = certificate.info().clone();
            app.state::<CheckedCertificates>()
                .keep(id, certificate, in_use);
            ReadCertificate::Read { id, info }
        }
        Err(problem) => {
            log::info!("the Client Certificate file cannot be used: {problem:?}");
            ReadCertificate::Refused { problem }
        }
    })
}

/// Forgets the certificates read on the connect screen, because the user leaves it or starts afresh.
#[tauri::command]
pub fn forget_client_certificates(app: AppHandle) {
    app.state::<CheckedCertificates>().forget();
}

/// The certificate `entered` names, while the app has it.
fn checked_certificate(app: &AppHandle, entered: &EnteredOptions) -> Option<ClientCertificate> {
    match entered.client_certificate {
        EnteredCertificate::Checked { id } => app.state::<CheckedCertificates>().get(id),
        EnteredCertificate::None | EnteredCertificate::Stored => None,
    }
}

/// The stored settings of the Account the user signs in to again, when `entered` needs a value of
/// them.
async fn stored_connection(
    app: &AppHandle,
    account_id: Option<i64>,
    entered: &EnteredOptions,
) -> Result<Option<ConnectionSettings>, CredentialError> {
    let Some(id) = account_id else {
        return Ok(None);
    };
    if !entered.need_stored() {
        return Ok(None);
    }
    let accounts = app.state::<Accounts>().inner().clone();
    accounts
        .stored_connection(id)
        .await
        .map_err(|error| unreadable_connection(id, error))
}

fn unreadable_connection(id: i64, error: CredentialError) -> CredentialError {
    log::warn!("Account {id}: its stored connection settings cannot be read: {error}");
    error
}

/// The device name the sign-in form starts with: `Paperless-AI Desktop (<host name>)`.
#[tauri::command]
pub fn default_device_name() -> String {
    account::this_device_name()
}

/// Every Account in the order they were added, with whether it is signed in and its database could be
/// opened. While the keyring cannot be read, the last answer stands.
#[tauri::command]
pub async fn list_accounts(app: AppHandle) -> Vec<AccountEntry> {
    let entries = app.state::<Accounts>().inner().clone().list().await;
    // The keyring may have become readable since the tray was last told.
    crate::tray::refresh(&app);
    entries
}

/// Every Watched Folder with its path and the number of Local Files per state.
#[tauri::command]
pub async fn list_watched_folders(
    app: AppHandle,
    account_id: i64,
) -> Result<Vec<WatchedFolderSummary>, String> {
    let account = account(&app, account_id)?;
    watched_folders::list(&account.pool, &account.availability)
        .await
        .map_err(|error| error.to_string())
}

/// Adds a folder as a Watched Folder; new uploads from it carry `tag`. A folder that equals, lies inside or contains an existing
/// Watched Folder is refused.
#[tauri::command]
pub async fn add_watched_folder(
    app: AppHandle,
    account_id: i64,
    path: String,
    tag: Option<String>,
) -> Result<WatchedFolderSummary, AddFolderError> {
    let account =
        account(&app, account_id).map_err(|message| AddFolderError::Database { message })?;
    logging::for_account(account_id, async {
        let folder =
            watched_folders::add_on_volumes(&account.pool, &account.volumes, &path, tag.as_deref())
                .await?;
        if let Some(path) = FolderPath::parse(&folder.path) {
            if let Err(error) = account.watcher.watch(&path) {
                log::warn!("cannot watch '{path}': {error}");
            }
        }
        account.scans.request(folder.id);
        Ok(folder)
    })
    .await
}

/// Where other Accounts of the same Instance synchronize the files of `path` already; the window asks
/// the user before it adds such a folder.
#[tauri::command]
pub async fn find_shared_folders(
    app: AppHandle,
    account_id: i64,
    path: String,
) -> Result<Vec<SharedFolder>, String> {
    let target = account(&app, account_id)?;
    app.state::<Accounts>()
        .shared_folders(&target, &path)
        .await
        .map_err(|error| error.to_string())
}

/// [`find_shared_folders`] for the Watched Folders [`copy_watched_folders`] would add.
#[tauri::command]
pub async fn find_shared_folders_to_copy(
    app: AppHandle,
    account_id: i64,
    source_account_id: i64,
) -> Result<Vec<SharedFolder>, String> {
    let target = account(&app, account_id)?;
    let source = account(&app, source_account_id)?;
    app.state::<Accounts>()
        .shared_folders_to_copy(&target, &source)
        .await
        .map_err(|error| error.to_string())
}

/// Copies the Watched Folders of another Account with their Exclusion Patterns and tags and starts to
/// synchronize them. The two lists are independent afterwards.
#[tauri::command]
pub async fn copy_watched_folders(
    app: AppHandle,
    account_id: i64,
    source_account_id: i64,
) -> Result<(), String> {
    let target = account(&app, account_id)?;
    let source = account(&app, source_account_id)?;
    logging::for_account(account_id, target.copy_watched_folders(&source))
        .await
        .map_err(|error| error.to_string())
}

/// Replaces the Exclusion Patterns of a Watched Folder, forgets Local Files that are now excluded
/// (their Documents stay) and scans the folder again. Returns the patterns as stored.
#[tauri::command]
pub async fn set_exclusion_patterns(
    app: AppHandle,
    account_id: i64,
    folder_id: i64,
    patterns: Vec<String>,
) -> Result<Vec<String>, ExclusionError> {
    let account =
        account(&app, account_id).map_err(|message| ExclusionError::Database { message })?;
    watched_folders::set_exclusion_patterns(&account.pool, &account.scans, folder_id, patterns)
        .await
}

/// Changes the tag of a Watched Folder, or removes it (`None` or empty). Only later uploads carry the
/// new one. Returns the tag as stored.
#[tauri::command]
pub async fn set_folder_tag(
    app: AppHandle,
    account_id: i64,
    folder_id: i64,
    tag: Option<String>,
) -> Result<Option<String>, TagError> {
    let account = account(&app, account_id).map_err(|message| TagError::Database { message })?;
    watched_folders::tag::set(&account.pool, folder_id, tag.as_deref()).await
}

/// Removes a Watched Folder and forgets its Local Files. Files on disk and Documents stay.
#[tauri::command]
pub async fn remove_watched_folder(
    app: AppHandle,
    account_id: i64,
    id: i64,
) -> Result<bool, String> {
    let account = account(&app, account_id)?;
    if let Ok(Some(folder)) = db::folders::get_folder(&account.pool, id).await {
        if let Some(path) = folder.folder_path() {
            let _ = account.watcher.unwatch(&path);
        }
    }
    account.availability.mark(id, true);
    watched_folders::remove(&account.pool, &account.cancellations, id)
        .await
        .map_err(|error| error.to_string())
}

/// Whether Synchronization is paused.
#[tauri::command]
pub fn get_sync_paused(app: AppHandle, account_id: i64) -> Result<bool, String> {
    Ok(account(&app, account_id)?.engine.is_paused())
}

/// Pauses Synchronization: no new Local File starts; uploads already running finish. Stays
/// paused across restarts.
#[tauri::command]
pub async fn pause_sync(app: AppHandle, account_id: i64) -> Result<(), String> {
    let account = account(&app, account_id)?;
    logging::for_account(account_id, account.engine.pause())
        .await
        .map_err(|error| error.to_string())
}

/// Resumes Synchronization and lets the queue runner look for work at once.
#[tauri::command]
pub async fn resume_sync(app: AppHandle, account_id: i64) -> Result<(), String> {
    let account = account(&app, account_id)?;
    logging::for_account(account_id, account.engine.resume())
        .await
        .map_err(|error| error.to_string())
}

/// Before an update installs: pauses the Synchronization of every Account and waits for running
/// uploads (at most five minutes each). Remembers which were running, so the restarted app resumes
/// them.
#[tauri::command]
pub async fn prepare_update(app: AppHandle) -> Result<(), String> {
    let accounts = app.state::<Accounts>().inner().clone();
    accounts
        .prepare_update()
        .await
        .map_err(|error| error.to_string())
}

/// The update is downloaded and installs next, which may end the app at once: declines a held sign-in
/// and waits for the Instance to revoke its API Key. The restarted app must not send the files this
/// copy was started with a second time.
#[tauri::command]
pub async fn before_update_install(app: AppHandle) {
    let accounts = app.state::<Accounts>().inner().clone();
    accounts.decline_before_exit().await;
    let args = std::env::args_os().collect::<Vec<_>>();
    let app_pool = app.state::<AppDatabase>().0.clone();
    if let Err(error) = sent_files::remember_before_update(&app_pool, &args).await {
        log::warn!("update: cannot remember the files sent at start: {error}");
    }
    // The install can still fail; then nothing is left to answer the question with.
    let _ = app.emit(OTHER_USER_DECLINED, ());
}

/// The update did not install: resumes the Accounts `prepare_update` paused.
#[tauri::command]
pub async fn abandon_update(app: AppHandle) -> Result<(), String> {
    let app_pool = app.state::<AppDatabase>().0.clone();
    if let Err(error) = sent_files::forget_update(&app_pool).await {
        log::warn!("update: cannot forget the files sent at start: {error}");
    }
    let accounts = app.state::<Accounts>().inner().clone();
    accounts
        .abandon_update()
        .await
        .map_err(|error| error.to_string())
}

/// Every Failed Synchronization, most recent first.
#[tauri::command]
pub async fn list_failed_synchronizations(
    app: AppHandle,
    account_id: i64,
) -> Result<Vec<problems::FailedSynchronization>, String> {
    let account = account(&app, account_id)?;
    problems::list(&account.pool)
        .await
        .map_err(|error| error.to_string())
}

/// Puts the given Failed Synchronizations (all when `ids` is missing) back in the queue and lets
/// the runner start on them at once. Returns how many.
#[tauri::command]
pub async fn retry_failed_synchronizations(
    app: AppHandle,
    account_id: i64,
    ids: Option<Vec<i64>>,
) -> Result<u64, String> {
    let account = account(&app, account_id)?;
    let count = problems::retry(&account.pool, ids.as_deref())
        .await
        .map_err(|error| error.to_string())?;
    account.engine.wake();
    crate::tray::refresh_failed(&app, account_id);
    Ok(count)
}

/// The files the user sent from the file manager and the window has not seen yet. Answered once.
#[tauri::command]
pub fn take_files_to_send(app: AppHandle) -> Vec<String> {
    app.state::<FilesToSend>().take()
}

/// Queues `paths` for one Account and lets the runner start on them at once. Answers how many are
/// queued and which are not, with the reason.
#[tauri::command]
pub async fn send_files(
    app: AppHandle,
    account_id: i64,
    paths: Vec<String>,
) -> Result<SendReport, String> {
    let account = account(&app, account_id)?;
    let report = logging::for_account(account_id, sent_files::send(&account.pool, paths))
        .await
        .map_err(|error| error.to_string())?;
    account.engine.wake();
    // A Failed Synchronization may have gone back into the queue.
    crate::tray::refresh_failed(&app, account_id);
    Ok(report)
}

/// Forgets a Sent File that failed, so it is not listed any more. The file on disk stays.
#[tauri::command]
pub async fn forget_sent_file(app: AppHandle, account_id: i64, id: i64) -> Result<(), String> {
    let account = account(&app, account_id)?;
    problems::forget_sent(&account.pool, id)
        .await
        .map_err(|error| error.to_string())?;
    crate::tray::refresh_failed(&app, account_id);
    Ok(())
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
pub async fn reveal_local_file(
    app: AppHandle,
    account_id: i64,
    id: i64,
) -> Result<(), RevealError> {
    let account = account(&app, account_id).map_err(|message| RevealError::Failed { message })?;
    let target = problems::reveal_target(&account.pool, id)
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
pub async fn list_activity(
    app: AppHandle,
    account_id: i64,
) -> Result<Vec<db::activity::ActivityEntry>, String> {
    let account = account(&app, account_id)?;
    db::activity::list(&account.pool)
        .await
        .map_err(|error| error.to_string())
}

/// Opens Document `document_id` of the signed-in Instance in the browser (Paperless-AI:
/// `<Instance>/documents/<id>`, Paperless-ngx: `<Instance>/documents/<id>/details`). The address
/// and the kind come from the stored Account, never from the frontend.
#[tauri::command]
pub async fn open_document(
    app: AppHandle,
    account_id: i64,
    document_id: i64,
) -> Result<(), String> {
    let stored = account(&app, account_id)?
        .session
        .stored_account()
        .await
        .ok_or_else(|| "not signed in".to_owned())?;
    let url = document_url(&stored.connection.address, stored.kind, document_id)
        .ok_or_else(|| format!("not a web address: {}", stored.connection.address))?;
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|error| error.to_string())
}

/// The stored settings for language, theme, accent and upload parallelism.
#[tauri::command]
pub async fn get_preferences(app: AppHandle) -> preferences::Preferences {
    preferences::load(&app.state::<AppDatabase>().0).await
}

/// Stores the settings and applies what the backend owns at once: the Rust-side locale (tray) and
/// the upload parallelism (the runner reads it at the start of each run, and is woken for it).
#[tauri::command]
pub async fn set_preferences(
    app: AppHandle,
    preferences: preferences::Preferences,
) -> Result<preferences::Preferences, String> {
    let pool = &app.state::<AppDatabase>().0;
    // The login item changes first: when the system refuses, nothing is stored and the window
    // shows the previous value again.
    if preferences::load(pool).await.start_with_system != preferences.start_with_system {
        crate::autostart::apply(&app, preferences.start_with_system)?;
    }
    preferences::save(pool, &preferences)
        .await
        .map_err(|error| error.to_string())?;
    app.state::<CurrentLocale>()
        .set(locale::for_setting(preferences.language));
    app.state::<Accounts>().wake();
    Ok(preferences)
}

/// Archive mode and Paperless-AI version of the signed-in Instance, as last read from it.
#[tauri::command]
pub async fn get_instance_info(
    app: AppHandle,
    account_id: i64,
) -> Result<instance_settings::InstanceInfo, String> {
    let account = account(&app, account_id)?;
    Ok(instance_settings::info(&account.pool).await)
}

/// Stores the Account setting "Tika is enabled in Paperless-ngx" and rescans every Watched Folder,
/// so Office documents and e-mails are picked up, or forgotten locally (nothing changes on the
/// Instance).
#[tauri::command]
pub async fn set_tika_enabled(
    app: AppHandle,
    account_id: i64,
    enabled: bool,
) -> Result<(), String> {
    let account = account(&app, account_id)?;
    file_types::set_tika_enabled(&account.pool, enabled)
        .await
        .map_err(|error| error.to_string())?;
    logging::for_account(account_id, async {
        log::info!(
            "Tika in Paperless-ngx: {}",
            if enabled { "on" } else { "off" }
        );
        account.scan_all().await;
    })
    .await;
    Ok(())
}

/// The app's source repository, from `Cargo.toml`.
pub const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// The app's issue tracker on GitHub.
pub const ISSUES_URL: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues");

/// Opens the app's source repository in the browser. The address is fixed here, so the webview
/// cannot open other addresses through this command.
#[tauri::command]
pub fn open_repository() -> Result<(), String> {
    tauri_plugin_opener::open_url(REPOSITORY_URL, None::<&str>).map_err(|error| error.to_string())
}

/// Opens the app's issue tracker in the browser. The address is fixed here, so the webview
/// cannot open other addresses through this command.
#[tauri::command]
pub fn open_issues() -> Result<(), String> {
    tauri_plugin_opener::open_url(ISSUES_URL, None::<&str>).map_err(|error| error.to_string())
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
    let local_app_data = app
        .path()
        .local_data_dir()
        .map_err(|error| error.to_string())?;
    let folder = crate::store_package::visible_to_others(folder, &local_app_data);
    tauri_plugin_opener::open_path(folder, None::<&str>).map_err(|error| error.to_string())
}

/// The overall Synchronization state; changes arrive as the `sync-status` event.
#[tauri::command]
pub fn get_sync_status(app: AppHandle, account_id: i64) -> Result<SyncStatus, String> {
    Ok(account(&app, account_id)?.engine.status())
}

/// Signs an Account out: stops its running Synchronization first
/// (`SyncEngine::change_credentials`), then revokes the API
/// Key on a Paperless-AI Instance when it can be reached and removes it from the keyring. A
/// Paperless-ngx Instance is not asked at all: it has no API to revoke a token. The Account with its
/// Watched Folders and Local Files stays.
#[tauri::command]
pub async fn sign_out(app: AppHandle, account_id: i64) -> Result<(), String> {
    let accounts = app.state::<Accounts>().inner().clone();
    let result = accounts.sign_out(account_id).await;
    crate::tray::refresh(&app);
    // Reading the keyring may have found another Account signed in.
    let _ = app.emit(ACCOUNTS_CHANGED, ());
    result.map_err(|error| error.to_string())
}

/// Removes an Account: signs it out as [`sign_out`] does, then forgets it with its Watched Folders
/// and its Synchronization history. Local Files and Documents stay.
#[tauri::command]
pub async fn remove_account(app: AppHandle, account_id: i64) -> Result<(), String> {
    let accounts = app.state::<Accounts>().inner().clone();
    let result = accounts.remove(account_id).await;
    crate::tray::refresh(&app);
    // Also after an error: the Account may be signed out by then.
    let _ = app.emit(ACCOUNTS_CHANGED, ());
    result.map_err(|error| error.to_string())
}

/// Signs in with username and password. Answers `twoFactor` when a code is needed.
///
/// Here and in the other sign-in commands, `account_id` is the Account the user signs in to again;
/// without it they add one. When somebody else than its user signs in, the answer is `otherUser`,
/// and [`accept_other_user`] or [`decline_other_user`] has to follow.
#[tauri::command]
pub async fn sign_in(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    username: String,
    password: String,
    device_name: String,
) -> SignInOutcome {
    let credentials = Credentials::Password {
        username: &username,
        password: &password,
    };
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    run_sign_in(&app, account_id, &connection, &device_name, credentials).await
}

/// The second sign-in step: the two-factor code with the ticket from [`sign_in`].
#[tauri::command]
pub async fn sign_in_with_code(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    ticket: String,
    code: String,
    device_name: String,
) -> SignInOutcome {
    let credentials = Credentials::Ticket {
        ticket: &ticket,
        code: &code,
    };
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    run_sign_in(&app, account_id, &connection, &device_name, credentials).await
}

/// Opens the single sign-on in the system browser and waits until it returns to the app or the user
/// stops waiting: at a Paperless-AI Instance, or at the identity provider `provider` of a Paperless-ngx
/// Instance. After `returned`, [`finish_single_sign_on`] signs in.
///
/// For an identity provider the answer is first `confirm` with its servers, and the browser stays closed
/// until [`continue_single_sign_on`].
#[tauri::command]
pub async fn wait_for_single_sign_on(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    device_name: String,
    provider: Option<String>,
) -> BrowserAnswer {
    let sso = app.state::<SingleSignOn>().inner().clone();
    // Before the checks, so that the user can stop them, too.
    let attempt = sso.begin();
    let failed = |outcome| match outcome {
        SignInOutcome::Failed { reason, message } => BrowserAnswer::Failed { reason, message },
        _ => BrowserAnswer::Failed {
            reason: SignInFailure::Other,
            message: None,
        },
    };
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return failed(outcome),
    };
    let encrypted = connection.address.starts_with("https://");
    let provider = match provider {
        Some(id) => match ProviderSignIn::prepare(&connection, &id).await {
            Ok(provider) => Some(provider),
            Err(outcome) => return failed(outcome),
        },
        None if single_sign_on::offer(&connection.address, encrypted)
            != SingleSignOnOffer::Offered =>
        {
            return failed(SignInOutcome::failed(SignInFailure::Refused));
        }
        None => None,
    };
    let target = SignInTarget {
        account_id,
        connection,
        device_name: account::clean_device_name(&device_name, &account::this_device_name()),
        provider,
    };
    if target.provider.is_some() {
        return sso.hold(attempt, target);
    }
    sso.sign_in(attempt, target).await
}

/// After `confirm` from [`wait_for_single_sign_on`]: opens the identity provider the user has checked, and
/// waits as that command does.
#[tauri::command]
pub async fn continue_single_sign_on(app: AppHandle) -> BrowserAnswer {
    let sso = app.state::<SingleSignOn>().inner().clone();
    match sso.take_held() {
        Some((attempt, target)) => sso.sign_in(attempt, target).await,
        None => BrowserAnswer::Stopped,
    }
}

/// Opens the page of the waiting single sign-on in the browser once more; false when that fails. While
/// the sign-in is still being prepared there is nothing to open yet, which is no failure.
#[tauri::command]
pub async fn open_single_sign_on_again(app: AppHandle) -> bool {
    let sso = app.state::<SingleSignOn>().inner().clone();
    sso.open_again().await
}

/// Stops waiting for the browser. [`wait_for_single_sign_on`] then answers `stopped`.
#[tauri::command]
pub fn stop_single_sign_on(app: AppHandle) {
    app.state::<SingleSignOn>().stop();
}

/// Exchanges the code the browser returned with for an API Key or API Token and goes on as after a
/// password sign-in, at the address and with the options the sign-in started with.
#[tauri::command]
pub async fn finish_single_sign_on(app: AppHandle) -> SignInOutcome {
    let Some(Returned {
        target,
        code,
        verifier,
    }) = app.state::<SingleSignOn>().take_returned()
    else {
        return SignInOutcome::failed(SignInFailure::SsoExpired);
    };
    if let Some(provider) = &target.provider {
        let connection = &target.connection;
        let fetched =
            account::fetch_ngx_api_token_by_sso(connection, provider, &code, &verifier).await;
        return complete_fetched_token(&app, target.account_id, connection, fetched).await;
    }
    let credentials = Credentials::SingleSignOn {
        code: &code,
        verifier: &verifier,
    };
    run_sign_in(
        &app,
        target.account_id,
        &target.connection,
        &target.device_name,
        credentials,
    )
    .await
}

/// After `twoFactor` from [`finish_single_sign_on`]: sends the two-factor code to the Paperless-ngx
/// Instance.
#[tauri::command]
pub async fn confirm_single_sign_on(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    ticket: String,
    code: String,
) -> SignInOutcome {
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    let fetched = account::confirm_ngx_sso(&connection, &ticket, &code).await;
    complete_fetched_token(&app, account_id, &connection, fetched).await
}

/// The address the browser returns to after a single sign-on, which an administrator has to allow in
/// Paperless-AI or at the identity provider of Paperless-ngx.
#[tauri::command]
pub fn get_single_sign_on_address() -> &'static str {
    single_sign_on::REDIRECT_URI
}

/// Signs in with an API Key the user pasted, after checking it with an authenticated request.
#[tauri::command]
pub async fn sign_in_with_api_key(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    api_key: String,
) -> SignInOutcome {
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    let Ok(client) = HttpInstanceClient::new(&connection, Some(api_key.trim().to_owned())) else {
        return SignInOutcome::failed(SignInFailure::Refused);
    };
    let account = match account::sign_in_with_api_key(&client, &connection, &api_key).await {
        Ok(account) => account,
        Err(outcome) => return outcome,
    };
    let refresh = SignInRefresh::PaperlessAi {
        client: &client,
        issued_key: false,
    };
    complete_sign_in(&app, account_id, account, refresh).await
}

/// Signs in to a Paperless-ngx Instance with an API Token the user pasted, after checking it with
/// authenticated requests; stores the agreed API version and the Paperless-ngx version.
#[tauri::command]
pub async fn sign_in_with_api_token(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    api_token: String,
) -> SignInOutcome {
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    complete_api_token_sign_in(&app, account_id, &connection, &api_token).await
}

/// Signs in to a Paperless-ngx Instance with username and password: fetches the user's API Token
/// and goes on as with a pasted one. Answers `codeRequired` when `code` is needed; the call is then
/// repeated with it. Nothing keeps the password.
#[tauri::command]
pub async fn sign_in_with_ngx_password(
    app: AppHandle,
    account_id: Option<i64>,
    url: String,
    options: Option<EnteredOptions>,
    username: String,
    password: String,
    code: Option<String>,
) -> SignInOutcome {
    let connection = match allowed_connection(&app, &url, account_id, options).await {
        Ok(connection) => connection,
        Err(outcome) => return outcome,
    };
    let fetched =
        account::fetch_ngx_api_token(&connection, &username, &password, code.as_deref()).await;
    complete_fetched_token(&app, account_id, &connection, fetched).await
}

/// Goes on with an API Token the app fetched, as with a pasted one.
async fn complete_fetched_token(
    app: &AppHandle,
    account_id: Option<i64>,
    connection: &ConnectionSettings,
    fetched: SignInStep<String>,
) -> SignInOutcome {
    match fetched {
        Ok(api_token) => account::without_token_refusal(
            complete_api_token_sign_in(app, account_id, connection, &api_token).await,
        ),
        Err(outcome) => outcome,
    }
}

/// Checks `api_token` at the allowed `connection` and saves the Account.
async fn complete_api_token_sign_in(
    app: &AppHandle,
    account_id: Option<i64>,
    connection: &ConnectionSettings,
    api_token: &str,
) -> SignInOutcome {
    let Ok(client) = NgxInstanceClient::new(connection, api_token) else {
        return SignInOutcome::failed(SignInFailure::InvalidToken);
    };
    match account::sign_in_with_api_token(&client, connection, api_token).await {
        Ok((account, server)) => {
            complete_sign_in(
                app,
                account_id,
                account,
                SignInRefresh::PaperlessNgx(&server),
            )
            .await
        }
        Err(outcome) => outcome,
    }
}

/// Adds or reopens the Account the Instance accepted and saves its credentials; the tray then shows
/// it.
async fn complete_sign_in(
    app: &AppHandle,
    account_id: Option<i64>,
    account: StoredAccount,
    refresh: SignInRefresh<'_>,
) -> SignInOutcome {
    let accounts = app.state::<Accounts>().inner().clone();
    let outcome = match account_id {
        Some(id) => accounts.sign_in_again(id, account, refresh).await,
        None => accounts.complete_sign_in(account, refresh).await,
    };
    after_sign_in(app, &outcome);
    outcome
}

/// The tray shows the Account; once it has its credentials, the app needs no other copy of its
/// Client Certificate.
fn after_sign_in(app: &AppHandle, outcome: &SignInOutcome) {
    if matches!(
        outcome,
        SignInOutcome::SignedIn { .. } | SignInOutcome::Unavailable { .. }
    ) {
        app.state::<CheckedCertificates>().forget();
    }
    crate::tray::refresh(app);
}

/// After `otherUser`: adds the user who signed in as a new Account, or signs in to the one they
/// already have.
#[tauri::command]
pub async fn accept_other_user(app: AppHandle) -> SignInOutcome {
    let accounts = app.state::<Accounts>().inner().clone();
    let outcome = accounts.accept_other_user().await;
    after_sign_in(&app, &outcome);
    outcome
}

/// After `otherUser`: forgets that sign-in and revokes the API Key issued for it (best effort).
#[tauri::command]
pub async fn decline_other_user(app: AppHandle) {
    let accounts = app.state::<Accounts>().inner().clone();
    accounts.decline_other_user().await;
}

/// The address was checked on the connect screen; apply the HTTP policy again anyway, so no
/// password or API Key is sent where the policy forbids it. The options were checked there, too.
async fn allowed_connection(
    app: &AppHandle,
    url: &str,
    account_id: Option<i64>,
    options: Option<EnteredOptions>,
) -> Result<ConnectionSettings, SignInOutcome> {
    let refused = || SignInOutcome::failed(SignInFailure::Refused);
    let url = normalise_url(url);
    let entered = options.unwrap_or_default();
    let stored = stored_connection(app, account_id, &entered)
        .await
        .map_err(|_| SignInOutcome::failed(SignInFailure::StoredOptionsUnavailable))?;
    let checked = checked_certificate(app, &entered);
    let connection =
        entered
            .resolve(&url, stored.as_ref(), checked)
            .map_err(|error| match error {
                InvalidOptions::CertificateGone => {
                    SignInOutcome::failed(SignInFailure::CertificateGone)
                }
                InvalidOptions::ProxyHeader(_) => refused(),
            })?;
    match check_url(&url).await {
        Ok(UrlPolicy::Allowed { .. }) => Ok(connection),
        _ => Err(refused()),
    }
}

async fn run_sign_in(
    app: &AppHandle,
    account_id: Option<i64>,
    connection: &ConnectionSettings,
    device_name: &str,
    entered: Credentials<'_>,
) -> SignInOutcome {
    let Ok(client) = HttpInstanceClient::new(connection, None) else {
        return SignInOutcome::failed(SignInFailure::Refused);
    };
    let account = match account::sign_in(&client, connection, device_name, entered).await {
        Ok(account) => account,
        Err(outcome) => return outcome,
    };
    let refresh = SignInRefresh::PaperlessAi {
        client: &client,
        issued_key: true,
    };
    complete_sign_in(app, account_id, account, refresh).await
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

    #[test]
    fn repository_url_is_the_github_repository() {
        assert_eq!(
            REPOSITORY_URL,
            "https://github.com/xXRoxXeRXx/paperless-ai-desktop"
        );
        assert_eq!(
            ISSUES_URL,
            "https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues"
        );
    }
}
