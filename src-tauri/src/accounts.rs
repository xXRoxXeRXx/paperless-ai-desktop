//! The Accounts of the client at run time: each one works on its own database file with its own
//! session, sync engine and folder watching (ADR-0006).
//!
//! Every Account synchronizes at the same time as the others and holds only its own parts, from its
//! start (with the app, or when it is added) until [`AccountRuntime::stop`].
//!
//! An Account is signed in while the keyring holds its credentials; any number can be. The window
//! and the tray show all of them. The *current* one is the one signed in last. An Account that is
//! signed out is loaded too but sends nothing.

use crate::account::{
    self, AccountEntry, AccountState, AccountSummary, SignInFailure, SignInOutcome,
};
use crate::background::BackgroundWork;
use crate::credentials::{self, on_keyring, CredentialError, StoredAccount};
use crate::db::{self, accounts, accounts::Account, accounts::Identity, DbError};
use crate::hashing::Hasher;
use crate::instance::ngx::NgxServer;
use crate::instance::{ConnectionSettings, PaperlessAiClient};
use crate::instance_session::{
    self, InstanceConnector, InstanceSession, SharedCredentialStore, SignInRefresh,
};
use crate::instance_settings;
use crate::logging;
use crate::remote_index::RemoteIndex;
use crate::removable::{self, ActiveRemovableVolumes, RemovableVolumeCoordinator};
use crate::scanner;
use crate::sync::progress::{ProgressSink, SyncProgress};
use crate::sync::{self, SyncEngine, SyncStatus, SIGN_OUT_WAIT};
use crate::update::{self, UpdateError};
use crate::watched_folders;
use crate::watched_folders::availability::{self, ChangeListener, FolderAvailability};
use crate::watched_folders::cancel::FolderCancellations;
use crate::watched_folders::paths::FolderPath;
use crate::watched_folders::scan_requests::ScanRequests;
use crate::watched_folders::SharedFolder;
use crate::watcher::{self, FolderWatch, FolderWatcher};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::async_runtime::spawn;

/// Something changed in an Account that the window or the tray may show.
#[derive(Debug, Clone, PartialEq)]
pub enum AccountEvent {
    Status(SyncStatus),
    Progress(SyncProgress),
    /// A Watched Folder became available or unavailable, or moved to another drive letter, or a scan
    /// changed its Local Files.
    WatchedFoldersChanged,
    /// The Account can read its credentials; sent before each run of the queue runner. The keyring
    /// may have been locked before ([`Accounts::credentials_found`]).
    CredentialsFound,
    /// The Account has no credentials (any more), or they are damaged; sent instead of
    /// [`Self::CredentialsFound`]. Not sent while the keyring is only locked
    /// ([`Accounts::credentials_lost`]).
    CredentialsLost,
}

/// Receives the events of every Account, with the Account's id.
pub type EventSink = Arc<dyn Fn(i64, AccountEvent) + Send + Sync>;

/// What all Accounts share.
#[derive(Clone)]
pub struct Shared {
    /// The app data directory with the database files.
    pub data_dir: PathBuf,
    /// The app database.
    pub app_pool: SqlitePool,
    pub credentials: SharedCredentialStore,
    pub connector: Arc<dyn InstanceConnector>,
    /// One limit of parallel hashes for the whole app.
    pub hasher: Hasher,
    pub events: EventSink,
}

/// Why an Account could not be added, signed in or removed.
#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Credentials(#[from] CredentialError),
}

impl From<sqlx::Error> for ChangeError {
    fn from(error: sqlx::Error) -> Self {
        ChangeError::Database(error.into())
    }
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Open(#[from] DbError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("the file watcher cannot start: {0}")]
    Watcher(#[from] notify::Error),
}

/// The working parts of one Account. Cheap to clone.
#[derive(Clone)]
pub struct AccountRuntime {
    /// The Account's id.
    pub id: i64,
    /// The Account's database.
    pub pool: SqlitePool,
    pub session: InstanceSession,
    pub engine: SyncEngine,
    pub cancellations: FolderCancellations,
    pub scans: ScanRequests,
    pub watcher: FolderWatcher,
    pub availability: FolderAvailability,
    pub volumes: ActiveRemovableVolumes,
    remote_index: RemoteIndex,
    background: BackgroundWork,
    /// The Account had no readable credentials at start, so [`Self::start_sync`] is still due.
    start_due: Arc<AtomicBool>,
    /// The last scan ran without knowing what the Instance allows, so another one is due once it is
    /// known.
    rescan_due: Arc<AtomicBool>,
}

impl AccountRuntime {
    /// Opens the Account's database and starts its background work, which runs until
    /// [`Self::stop`]. Synchronization waits for [`Self::start_sync`] or [`Self::refresh_at_start`].
    async fn start(account: Account, shared: &Shared) -> Result<Self, StartError> {
        let id = account.id;
        let pool = db::open_account(&db::account_database_path(&shared.data_dir, id)).await?;
        // A sync paused only to install an update resumes now; any other pause survives.
        if let Err(error) = update::resume_after_restart(&pool).await {
            log::warn!("resume after update: {error}");
        }
        let events = shared.events.clone();
        let engine = SyncEngine::load(
            pool.clone(),
            Arc::new(move |status| events(id, AccountEvent::Status(status))),
        )
        .await?;
        let scans = ScanRequests::default();
        let (watcher, watch_pipeline) = watcher::start(pool.clone(), scans.clone())?;
        let runtime = Self {
            id,
            session: InstanceSession::new(
                account,
                pool.clone(),
                shared.credentials.clone(),
                shared.connector.clone(),
            ),
            pool,
            engine,
            cancellations: FolderCancellations::default(),
            scans,
            watcher,
            availability: FolderAvailability::default(),
            volumes: ActiveRemovableVolumes::default(),
            remote_index: RemoteIndex::default(),
            background: BackgroundWork::new(id),
            start_due: Arc::default(),
            rescan_due: Arc::default(),
        };
        runtime.background.spawn(watch_pipeline);
        runtime.spawn_background_work(id, shared);
        Ok(runtime)
    }

    /// Ends everything that works for this Account and closes its database, so its file can be
    /// deleted. Nothing is sent to its Instance any more; a Local File whose upload is running gets
    /// [`SIGN_OUT_WAIT`] to finish. For good: the Account needs a new runtime to
    /// synchronize again.
    pub async fn stop(&self) {
        self.stop_within(SIGN_OUT_WAIT).await;
    }

    /// [`Self::stop`], but running uploads get only `wait` to finish.
    async fn stop_within(&self, wait: Duration) {
        logging::for_account(self.id, self.end_work(wait)).await;
    }

    async fn end_work(&self, wait: Duration) {
        // Hashing and scanning end early; only uploads are worth waiting for.
        self.cancellations.cancel_all();
        let _no_new_run = self.engine.stop_run_within(wait).await;
        // Before the tasks end: one that is ended while it takes a connection drops it without waiting
        // until SQLite has closed the file.
        self.pool.close().await;
        self.background.stop().await;
        self.watcher.unwatch_all();
        // A connection returned just as the pool closed may still be idle in it.
        self.pool.close().await;
        log::info!("stopped");
    }

    fn spawn_background_work(&self, id: i64, shared: &Shared) {
        // The remote checksum index of a Paperless-AI Instance: refreshed before each full scan
        // (`start_sync`) and every 10 minutes while the app runs. That of a Paperless-ngx Instance
        // refreshes itself while many files are looked up.
        let session = self.session.clone();
        self.background
            .spawn(
                self.remote_index
                    .clone()
                    .run_periodic(self.pool.clone(), move || {
                        let session = session.clone();
                        async move { session.paperless_ai_client().await }
                    }),
            );
        let events = shared.events.clone();
        let on_change: ChangeListener =
            Arc::new(move || events(id, AccountEvent::WatchedFoldersChanged));
        let watch: Arc<dyn FolderWatch> = Arc::new(self.watcher.clone());
        self.background.spawn(availability::run(
            self.pool.clone(),
            self.availability.clone(),
            watch.clone(),
            self.scans.clone(),
            on_change.clone(),
        ));
        self.background
            .spawn(removable::run(RemovableVolumeCoordinator::new(
                self.pool.clone(),
                watch,
                self.scans.clone(),
                self.availability.clone(),
                self.volumes.clone(),
                on_change.clone(),
            )));
        // Queued Synchronization: works through the pending Local Files while signed in.
        let events = shared.events.clone();
        let progress: ProgressSink =
            Arc::new(move |event| events(id, AccountEvent::Progress(event)));
        let service = self.engine.service_context(
            shared.app_pool.clone(),
            shared.hasher.clone(),
            self.cancellations.clone(),
            self.availability.clone(),
            progress,
        );
        let events = shared.events.clone();
        let runtime = self.clone();
        self.background
            .spawn(sync::queue_runner::run_service(service, move || {
                let (runtime, events) = (runtime.clone(), events.clone());
                async move {
                    let stored = match runtime.session.read_account().await {
                        Ok(Some(stored)) => stored,
                        Ok(None) | Err(CredentialError::Corrupt) => {
                            events(id, AccountEvent::CredentialsLost);
                            return None;
                        }
                        // Not available right now; the next run asks again.
                        Err(CredentialError::Keyring(_) | CredentialError::File(_)) => return None,
                    };
                    let client = runtime.session.sync_client_for(&stored).await?;
                    events(id, AccountEvent::CredentialsFound);
                    if !runtime.start_due.swap(false, Ordering::SeqCst) {
                        runtime.rescan_if_due().await;
                        return Some(client);
                    }
                    // The late start: no run before the Instance said what it allows now. The
                    // keyring may be locked again by then, so the credentials are read anew.
                    runtime.refresh_at_start().await;
                    runtime.session.sync_client().await
                }
            }));
        self.background.spawn(scanner::run(
            self.pool.clone(),
            self.scans.clone(),
            self.cancellations.clone(),
            on_change,
        ));
    }

    /// [`Self::refresh_at_start`] in the background.
    fn start_in_background(&self) {
        let runtime = self.clone();
        self.background
            .spawn(async move { runtime.refresh_at_start().await });
    }

    /// At start: re-reads what the Instance allows, then synchronizes if the Account is signed in.
    /// Offline, the values from the last run stay. The queue runner's first run waits for it. When
    /// the credentials cannot be read yet, the queue runner calls it again once they can.
    async fn refresh_at_start(&self) {
        let signed_in = self.session.refresh_at_start().await;
        self.start_due.store(!signed_in, Ordering::SeqCst);
        self.engine.start_refresh_finished();
        if signed_in {
            self.start_sync().await;
        }
    }

    /// Signed in, with the Instance settings stored: watches every Watched Folder, then, in the
    /// background, refreshes the remote checksum index and asks the scanner to scan each folder (a
    /// full scan). The index comes first, so the files the scan finds are compared against the
    /// current archive.
    async fn start_sync(&self) {
        self.engine.start_refresh_finished();
        // Signed in (again): a 401 that stopped the queue no longer holds.
        self.engine.after_sign_in();
        if let Err(error) = self.watcher.watch_all(&self.pool).await {
            log::warn!("cannot watch the watched folders: {error}");
        }
        self.rescan_due.store(
            instance_settings::archive_mode_unknown(&self.pool).await,
            Ordering::SeqCst,
        );
        self.scan_in_background();
    }

    /// The queue runner learned what the Instance allows after the sign-in: refreshes the index and
    /// scans again, now with the file types the Instance accepts.
    async fn rescan_if_due(&self) {
        if self.rescan_due.load(Ordering::SeqCst)
            && !instance_settings::archive_mode_unknown(&self.pool).await
            && self.rescan_due.swap(false, Ordering::SeqCst)
        {
            self.scan_in_background();
        }
    }

    /// Refreshes the remote checksum index, then scans every Watched Folder.
    fn scan_in_background(&self) {
        let runtime = self.clone();
        self.background.spawn(async move {
            if let Some(client) = runtime.session.paperless_ai_client().await {
                if let Err(error) = runtime
                    .remote_index
                    .refresh(&runtime.pool, client.as_ref())
                    .await
                {
                    log::warn!("cannot refresh the remote checksum index: {error}");
                }
            }
            runtime.scan_all().await;
        });
    }

    /// Takes over the Watched Folders of `source` with their Exclusion Patterns, then watches and
    /// scans them. They are stored complete before that, so no excluded file is ever queued.
    pub async fn copy_watched_folders(&self, source: &Self) -> Result<(), sqlx::Error> {
        let added = watched_folders::copy(&source.pool, &self.pool).await?;
        log::info!(
            "{} Watched Folders copied from Account {}",
            added.len(),
            source.id
        );
        // The folders are stored; a rescan at the next start makes up for what fails from here.
        if let Err(error) = self.watcher.watch_all(&self.pool).await {
            log::warn!("cannot watch the watched folders: {error}");
        }
        for id in added {
            self.scans.request(id);
        }
        Ok(())
    }

    /// Asks the scanner to scan every Watched Folder.
    pub async fn scan_all(&self) {
        if let Err(error) = scanner::request_all(&self.pool, &self.scans).await {
            log::warn!("cannot request a scan of the watched folders: {error}");
        }
    }
}

/// One Account; without a runtime when its database cannot be opened.
#[derive(Clone)]
struct Entry {
    account: Account,
    runtime: Option<AccountRuntime>,
    /// Whether the keyring held its credentials when it was last read.
    signed_in: bool,
    /// Its credentials are being removed, so they do not keep a shared API Key in use.
    signing_out: bool,
    /// Held while the Account is signed in again, signed out or removed. That can take long (running
    /// uploads, an Instance that does not answer) and must not hold up the other Accounts.
    busy: Arc<tokio::sync::Mutex<()>>,
}

/// The Account of a sign-in, with its credentials saved.
struct Opened {
    account: AccountSummary,
    /// `None` when its database cannot be opened.
    runtime: Option<AccountRuntime>,
    /// The Account is new in the Account list.
    added: bool,
    /// The credentials the keyring held under this id before.
    replaced: Option<StoredAccount>,
}

/// A sign-in the Instance accepted for another user than the one expected. It is only in memory
/// until the user decides what to do with it.
struct HeldSignIn {
    credentials: StoredAccount,
    refresh: HeldRefresh,
}

/// [`SignInRefresh`] without a borrowed client.
enum HeldRefresh {
    PaperlessAi { issued_key: bool },
    PaperlessNgx(NgxServer),
}

/// Every Account, shared as Tauri state. Cheap to clone.
#[derive(Clone)]
pub struct Accounts {
    shared: Shared,
    entries: Arc<Mutex<Vec<Entry>>>,
    /// The id of the current Account: the one signed in last, or at start the first one that is
    /// signed in.
    current: Arc<Mutex<Option<i64>>>,
    /// Held while the Account list or the keyring changes, so two sign-ins do not add an Account twice,
    /// and while the keyring is read, so an older answer does not undo such a change. Never held while
    /// waiting for uploads or an Instance; an Account's `busy` is taken before it, never after.
    changing: Arc<tokio::sync::Mutex<()>>,
    /// The sign-in that waits for the user's answer; at most one.
    held: Arc<Mutex<Option<HeldSignIn>>>,
}

impl Accounts {
    /// Starts every Account of the Account list. One whose database cannot be opened is logged and
    /// kept as unavailable; the others start normally. Databases that a removal left behind are
    /// deleted.
    pub async fn load(shared: Shared) -> Result<Self, sqlx::Error> {
        let mut entries = Vec::new();
        let listed = accounts::list(&shared.app_pool).await?;
        let ids: Vec<i64> = listed.iter().map(|account| account.id).collect();
        db::delete_unlisted_accounts(&shared.data_dir, &ids);
        credentials::delete_unlisted_connections(&shared.data_dir, &ids);
        for account in listed {
            entries.push(start(account, &shared).await);
        }
        let accounts = Self {
            shared,
            entries: Arc::new(Mutex::new(entries)),
            current: Arc::default(),
            changing: Arc::default(),
            held: Arc::default(),
        };
        accounts.refresh().await;
        Ok(accounts)
    }

    /// The Account `id`; `None` when there is none or its database cannot be opened.
    pub fn get(&self, id: i64) -> Option<AccountRuntime> {
        self.entry(id)?.runtime
    }

    /// The current Account; `None` when no Account is signed in or its database cannot be
    /// opened.
    pub fn current(&self) -> Option<AccountRuntime> {
        self.current_entry()?.runtime
    }

    /// How the Account `id` reaches its Instance; `None` while it is signed out or when its
    /// credentials are lost. An error says that they cannot be read right now: then nobody may act
    /// as if there were none.
    pub async fn stored_connection(
        &self,
        id: i64,
    ) -> Result<Option<ConnectionSettings>, CredentialError> {
        match on_keyring(&self.shared.credentials, move |store| store.load(id)).await {
            Ok(stored) => Ok(stored.map(|stored| stored.connection)),
            Err(CredentialError::Corrupt) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Every Account in the order they were added, with its state read from the keyring. While the
    /// keyring cannot be read, the last answer stands. The tray has to follow
    /// ([`crate::tray::refresh`]).
    pub async fn list(&self) -> Vec<AccountEntry> {
        let _changing = self.changing.lock().await;
        self.refresh().await;
        self.last_list()
    }

    /// [`Self::list`] as last read from the keyring.
    pub fn last_list(&self) -> Vec<AccountEntry> {
        lock(&self.entries)
            .iter()
            .map(|entry| AccountEntry {
                account: AccountSummary::from(&entry.account),
                state: match (&entry.runtime, entry.signed_in) {
                    (None, _) => AccountState::Unavailable,
                    (Some(_), true) => AccountState::SignedIn,
                    (Some(_), false) => AccountState::SignedOut,
                },
                signed_in: entry.signed_in,
            })
            .collect()
    }

    /// The Account `id` can read its credentials. Returns whether it counted as signed out so far,
    /// because the keyring was not available at start: then the tray and the window have to follow.
    pub async fn credentials_found(&self, id: i64) -> bool {
        self.signed_in_changed_to(id, true).await
    }

    /// The Account `id` has no readable credentials. Returns whether it counted as signed in so far,
    /// because they were lost while the app runs: then the tray and the window have to follow, so
    /// the user can sign in again.
    pub async fn credentials_lost(&self, id: i64) -> bool {
        self.signed_in_changed_to(id, false).await
    }

    /// Whether the Account `id` counted as the opposite of `signed_in` and the keyring now says
    /// `signed_in`.
    async fn signed_in_changed_to(&self, id: i64, signed_in: bool) -> bool {
        // A sign-in or sign-out in progress marks its Account itself; the next run asks again.
        let Ok(_changing) = self.changing.try_lock() else {
            return false;
        };
        let is_due = |due: bool| {
            self.entry(id)
                .is_some_and(|entry| (entry.signed_in == signed_in) == due)
        };
        if !is_due(false) {
            return false;
        }
        self.refresh().await;
        is_due(true)
    }

    /// At start, in the background: every signed-in Account asks its Instance what it allows and
    /// begins to synchronize.
    pub fn refresh_at_start(&self) {
        for runtime in self.runtimes() {
            runtime.start_in_background();
        }
    }

    /// Completes a sign-in the Instance accepted: adds the Account if it is new, saves its
    /// credentials, stores what the Instance allows and starts its Synchronization. When the Account
    /// cannot be added or its credentials cannot be saved, no Account is added, credentials saved
    /// earlier stay, and an API Key issued for this sign-in is revoked.
    ///
    /// Credentials the keyring held for this Account before are replaced. Nobody could sign out of
    /// them any more, so they are revoked in the background. A sign-in still held for the user's
    /// answer is declined.
    pub async fn complete_sign_in(
        &self,
        credentials: StoredAccount,
        refresh: SignInRefresh<'_>,
    ) -> SignInOutcome {
        self.decline_other_user().await;
        let connection = credentials.connection.clone();
        let opened = match self.open_for_sign_in(&credentials).await {
            Ok(opened) => opened,
            Err(error) => {
                log::error!("the sign-in cannot be completed: {error}");
                if let SignInRefresh::PaperlessAi {
                    client,
                    issued_key: true,
                } = refresh
                {
                    account::revoke(client).await;
                }
                return match error {
                    ChangeError::Database(_) => SignInOutcome::failed(SignInFailure::Other),
                    ChangeError::Credentials(error) => SignInOutcome::Failed {
                        reason: SignInFailure::KeyringUnavailable,
                        message: Some(error.to_string()),
                    },
                };
            }
        };
        if let Some(mut replaced) = opened.replaced {
            // The settings of this sign-in just reached the Instance. The old ones may be the reason
            // for it, e.g. a Proxy Header the proxy does not accept any more.
            if replaced.connection.address == connection.address {
                replaced.connection = connection;
            }
            // The user may have pasted the same key again, or it was left over from a lost Account
            // list and another Account uses it by now: then it stays valid.
            if !self.is_in_use(&replaced, None).await {
                let id = opened.account.id;
                spawn(logging::for_account(id, async move {
                    instance_session::revoke(&replaced).await;
                }));
            }
        }
        let Opened { account, added, .. } = opened;
        match opened.runtime {
            Some(runtime) => {
                logging::for_account(runtime.id, async {
                    runtime.session.refresh_after_sign_in(refresh).await;
                    runtime.start_sync().await;
                })
                .await;
                SignInOutcome::SignedIn { account, added }
            }
            None => SignInOutcome::Unavailable { account, added },
        }
    }

    /// Completes a sign-in that was meant for the Account `id`. When the Instance accepted another
    /// user, nothing is changed: the sign-in is held until [`Self::accept_other_user`] or
    /// [`Self::decline_other_user`].
    pub async fn sign_in_again(
        &self,
        id: i64,
        credentials: StoredAccount,
        refresh: SignInRefresh<'_>,
    ) -> SignInOutcome {
        // The window went away before it answered the last question.
        self.decline_other_user().await;
        let expected = self
            .entry(id)
            .is_some_and(|entry| entry.account.identity() == credentials.identity());
        if expected {
            return self.complete_sign_in(credentials, refresh).await;
        }
        log::info!("Account {id}: another user signed in; nothing is changed");
        let existing = self
            .find(credentials.identity())
            .map(|entry| Box::new(AccountSummary::from(&entry.account)));
        let display_name = credentials.display_name.clone().unwrap_or_default();
        let refresh = match refresh {
            SignInRefresh::PaperlessAi { issued_key, .. } => {
                HeldRefresh::PaperlessAi { issued_key }
            }
            SignInRefresh::PaperlessNgx(server) => HeldRefresh::PaperlessNgx(server.clone()),
        };
        *lock(&self.held) = Some(HeldSignIn {
            credentials,
            refresh,
        });
        SignInOutcome::OtherUser {
            display_name,
            existing,
        }
    }

    /// The user wants the held sign-in: completes it for the Account of the user who signed in, which
    /// is added if it is new.
    pub async fn accept_other_user(&self) -> SignInOutcome {
        let held = lock(&self.held).take();
        let Some(HeldSignIn {
            credentials,
            refresh,
        }) = held
        else {
            return SignInOutcome::failed(SignInFailure::Other);
        };
        match refresh {
            HeldRefresh::PaperlessAi { issued_key } => {
                let Some(client) = self.shared.connector.paperless_ai(&credentials) else {
                    return SignInOutcome::failed(SignInFailure::Refused);
                };
                let refresh = SignInRefresh::PaperlessAi {
                    client: client.as_ref(),
                    issued_key,
                };
                self.complete_sign_in(credentials, refresh).await
            }
            HeldRefresh::PaperlessNgx(server) => {
                self.complete_sign_in(credentials, SignInRefresh::PaperlessNgx(&server))
                    .await
            }
        }
    }

    /// The user does not want the held sign-in: forgets it. An API Key issued for it is revoked in the
    /// background, unless an Account uses it; one the user pasted stays valid.
    pub async fn decline_other_user(&self) {
        if let Some(client) = self.take_unwanted_key().await {
            spawn(async move { account::revoke(client.as_ref()).await });
        }
    }

    /// Before the app exits: like [`Self::decline_other_user`], but waits for the Instance, at most
    /// [`account::SIGN_OUT_TIMEOUT`]. The held API Key is only in memory, so nobody could revoke it
    /// from here later. Also right before an update installs: on Windows the installer ends the app
    /// without its exit event.
    pub async fn decline_before_exit(&self) {
        let decline = async {
            if let Some(client) = self.take_unwanted_key().await {
                account::revoke(client.as_ref()).await;
            }
        };
        if tokio::time::timeout(account::SIGN_OUT_TIMEOUT, decline)
            .await
            .is_err()
        {
            log::warn!("the app exits before the held API Key is revoked");
        }
    }

    /// Forgets the held sign-in. Answers the client to revoke its API Key with, if the key was
    /// issued for it and no Account uses it.
    async fn take_unwanted_key(&self) -> Option<Arc<dyn PaperlessAiClient>> {
        let HeldSignIn {
            credentials,
            refresh: HeldRefresh::PaperlessAi { issued_key: true },
        } = lock(&self.held).take()?
        else {
            return None;
        };
        if self.is_in_use(&credentials, None).await {
            return None;
        }
        self.shared.connector.paperless_ai(&credentials)
    }

    /// Changes the Account Name of `id`; an empty one becomes the display name. `None` when there is
    /// no such Account. The tray has to follow ([`crate::tray::refresh`]).
    pub async fn rename(&self, id: i64, name: &str) -> Result<Option<AccountSummary>, sqlx::Error> {
        let _changing = self.changing.lock().await;
        let Some(name) = accounts::set_name(&self.shared.app_pool, id, name).await? else {
            return Ok(None);
        };
        self.update_entry(id, |entry| entry.account.name = name);
        Ok(self
            .entry(id)
            .map(|entry| AccountSummary::from(&entry.account)))
    }

    /// Signs the Account `id` out: stops its running Synchronization first
    /// ([`SyncEngine::change_credentials`]), then revokes the API Key where possible and removes the
    /// credentials. The Account and its local state stay. Every other Account stays signed in; if
    /// `id` was the current one, the first of them becomes current. This may find another Account
    /// signed in whose credentials could not be read before, so the window has to ask for the list
    /// again, also after an error.
    pub async fn sign_out(&self, id: i64) -> Result<(), CredentialError> {
        // A sign-in meanwhile would save credentials that this then removes.
        let Some((_account, entry)) = self.lock_account(id).await else {
            return Ok(());
        };
        self.remove_credentials(&entry).await
    }

    /// Removes the Account `id`: signs it out as [`Self::sign_out`] does, then forgets it with its
    /// Watched Folders and its Synchronization history. Local Files and Documents stay.
    ///
    /// The credentials go first and the database file last. When the credentials or the entry in the
    /// Account list cannot be removed, the Account stays and can be removed again. A file that cannot
    /// be deleted, or is not because the app ends here, goes at the next start
    /// ([`db::delete_unlisted_accounts`]).
    pub async fn remove(&self, id: i64) -> Result<(), ChangeError> {
        let Some((_account, entry)) = self.lock_account(id).await else {
            return Ok(());
        };
        self.forget(&entry).await?;
        if let Some(runtime) = entry.runtime {
            // Signing out has waited for the running uploads already.
            runtime.stop_within(Duration::ZERO).await;
        }
        let database = db::account_database_path(&self.shared.data_dir, id);
        if let Err(error) = db::delete_files(&database) {
            log::warn!("Account {id}: its database is deleted at the next start: {error}");
        }
        log::info!("Account {id} removed");
        Ok(())
    }

    /// Waits until nothing else signs the Account `id` in or out or removes it, and keeps it so until
    /// the guard is dropped. `None` when there is no such Account (any more). Never called while
    /// `changing` is held.
    async fn lock_account(&self, id: i64) -> Option<(tokio::sync::OwnedMutexGuard<()>, Entry)> {
        let guard = self.entry(id)?.busy.lock_owned().await;
        Some((guard, self.entry(id)?))
    }

    /// Removes the credentials of `entry` and its place in the Account list. The caller holds the
    /// Account ([`Self::lock_account`]).
    async fn forget(&self, entry: &Entry) -> Result<(), ChangeError> {
        let id = entry.account.id;
        self.remove_credentials(entry).await?;
        let _changing = self.changing.lock().await;
        accounts::delete(&self.shared.app_pool, id).await?;
        // From here on no command finds the Account.
        lock(&self.entries).retain(|other| other.account.id != id);
        self.refresh().await;
        Ok(())
    }

    /// Stops the running Synchronization of `entry`, revokes its API Key where possible and removes
    /// its credentials. A key that another Account uses, too, stays valid: the user can paste the same
    /// one for two addresses of an Instance. The caller holds the Account ([`Self::lock_account`]).
    async fn remove_credentials(&self, entry: &Entry) -> Result<(), CredentialError> {
        logging::for_account(entry.account.id, async {
            let change = self.revoke_and_delete(entry);
            match &entry.runtime {
                Some(runtime) => runtime.engine.change_credentials(change).await,
                None => change.await,
            }
        })
        .await
    }

    /// The part of [`Self::remove_credentials`] once nothing runs any more. `changing` is free while
    /// the Instance is asked.
    async fn revoke_and_delete(&self, entry: &Entry) -> Result<(), CredentialError> {
        let id = entry.account.id;
        let unused = {
            let _changing = self.changing.lock().await;
            // First, so of two Accounts that share a key and sign out together the second revokes it.
            self.update_entry(id, |entry| entry.signing_out = true);
            match on_keyring(&self.shared.credentials, move |store| store.load(id)).await {
                Ok(Some(stored)) if !self.is_in_use(&stored, Some(id)).await => Some(stored),
                _ => None,
            }
        };
        if let Some(stored) = unused {
            instance_session::revoke(&stored).await;
        }
        let _changing = self.changing.lock().await;
        // Revoked above, so only the keyring entry goes.
        let result = match &entry.runtime {
            Some(runtime) => runtime.session.sign_out(false).await,
            None => instance_session::sign_out(&self.shared.credentials, id, false).await,
        };
        self.update_entry(id, |entry| {
            entry.signing_out = false;
            if result.is_ok() {
                // Also when the keyring cannot be read any more.
                entry.signed_in = false;
            }
        });
        self.refresh().await;
        result
    }

    /// Where other Accounts of the same Instance synchronize the files of the folder at `path`
    /// already, before `target` adds it. That is allowed, but the user should know. Empty for a
    /// folder that cannot be added: adding it says why.
    pub async fn shared_folders(
        &self,
        target: &AccountRuntime,
        path: &str,
    ) -> Result<Vec<SharedFolder>, sqlx::Error> {
        match watched_folders::resolve(path).await {
            Ok(path) => self.shared_with_others(target, vec![path]).await,
            Err(_) => Ok(Vec::new()),
        }
    }

    /// [`Self::shared_folders`] for the Watched Folders `target` would copy from `source`.
    pub async fn shared_folders_to_copy(
        &self,
        target: &AccountRuntime,
        source: &AccountRuntime,
    ) -> Result<Vec<SharedFolder>, sqlx::Error> {
        let folders = db::folders::get_folders(&source.pool).await?;
        let paths = folders.iter().filter_map(|folder| folder.folder_path());
        self.shared_with_others(target, paths.collect()).await
    }

    async fn shared_with_others(
        &self,
        target: &AccountRuntime,
        mut candidates: Vec<FolderPath>,
    ) -> Result<Vec<SharedFolder>, sqlx::Error> {
        let Some(Entry { account, .. }) = self.entry(target.id) else {
            return Ok(Vec::new());
        };
        // What overlaps within the Account is not added at all.
        let own: Vec<String> = db::folders::get_folders(&target.pool)
            .await?
            .into_iter()
            .map(|folder| folder.path)
            .collect();
        candidates.retain(|path| watched_folders::check_overlap(path, &own).is_ok());

        // Also the signed-out ones: their Documents are on the Instance.
        let others: Vec<(String, AccountRuntime)> = lock(&self.entries)
            .iter()
            .filter(|other| {
                other.account.id != account.id
                    && other.account.kind == account.kind
                    && other.account.instance_url == account.instance_url
            })
            .filter_map(|other| Some((other.account.name.clone(), other.runtime.clone()?)))
            .collect();
        let mut shared = Vec::new();
        for (account_name, runtime) in others {
            let folders = match db::folders::get_folders(&runtime.pool).await {
                Ok(folders) => folders,
                Err(error) => {
                    // Trouble with another Account must not keep this one from adding folders.
                    log::warn!("Account {}: cannot read its folders: {error}", runtime.id);
                    continue;
                }
            };
            for folder in folders {
                let Some(existing) = folder.folder_path() else {
                    continue;
                };
                for path in &candidates {
                    if path.overlap_with(&existing).is_some() {
                        shared.push(SharedFolder {
                            path: path.to_string(),
                            account_name: account_name.clone(),
                            existing_path: folder.path.clone(),
                        });
                    }
                }
            }
        }
        Ok(shared)
    }

    /// Lets every Account's queue runner look for work now.
    pub fn wake(&self) {
        for runtime in self.runtimes() {
            runtime.engine.wake();
        }
    }

    /// Whether every signed-in Account is paused; `None` when there is none that could be.
    pub fn all_paused(&self) -> Option<bool> {
        let runtimes = self.signed_in_runtimes();
        (!runtimes.is_empty()).then(|| runtimes.iter().all(|runtime| runtime.engine.is_paused()))
    }

    /// Pauses every signed-in Account, or resumes them if all are paused.
    pub async fn toggle_pause_all(&self) {
        let resume = self.all_paused() == Some(true);
        for runtime in self.signed_in_runtimes() {
            let result = logging::for_account(runtime.id, async {
                if resume {
                    runtime.engine.resume().await
                } else {
                    runtime.engine.pause().await
                }
            })
            .await;
            if let Err(error) = result {
                log::warn!("Account {}: pause/resume failed: {error}", runtime.id);
            }
        }
    }

    /// Before an update installs: pauses every Account at once and waits for running uploads. Also
    /// when one fails, it returns only after the others, so none pauses after
    /// [`Self::abandon_update`]. A held sign-in stays, since the download can still fail.
    pub async fn prepare_update(&self) -> Result<(), UpdateError> {
        let mut preparing = tokio::task::JoinSet::new();
        for runtime in self.runtimes() {
            preparing.spawn(logging::for_account(runtime.id, async move {
                runtime.engine.prepare_update().await
            }));
        }
        let mut result = Ok(());
        while let Some(prepared) = preparing.join_next().await {
            result = result.and(prepared.expect("preparing an update does not panic"));
        }
        result
    }

    /// The update did not install: resumes every Account [`Self::prepare_update`] paused.
    pub async fn abandon_update(&self) -> Result<(), UpdateError> {
        let mut result = Ok(());
        for runtime in self.runtimes() {
            if let Err(error) =
                logging::for_account(runtime.id, runtime.engine.abandon_update()).await
            {
                result = Err(error);
            }
        }
        result
    }

    /// The Account of a sign-in, with `credentials` saved: the existing one, or a new entry in the
    /// Account list with an empty database. It becomes the current Account.
    async fn open_for_sign_in(&self, credentials: &StoredAccount) -> Result<Opened, ChangeError> {
        loop {
            if let Some(known) = self.find(credentials.identity()) {
                // Gone when it was removed while this waited: then the sign-in adds it anew.
                if let Some((_account, entry)) = self.lock_account(known.account.id).await {
                    return self.reopen(entry, credentials).await;
                }
                continue;
            }
            let _changing = self.changing.lock().await;
            // Another sign-in may have added it while this waited.
            if self.find(credentials.identity()).is_none() {
                return self.open_new(credentials).await;
            }
        }
    }

    /// Adds the Account of `credentials`. The caller holds `changing`.
    async fn open_new(&self, credentials: &StoredAccount) -> Result<Opened, ChangeError> {
        let display_name = credentials.display_name.as_deref().unwrap_or_default();
        let (account, replaced) = self.insert(credentials, display_name).await?;
        let entry = Entry {
            signed_in: true,
            ..start(account, &self.shared).await
        };
        lock(&self.entries).push(entry.clone());
        *lock(&self.current) = Some(entry.account.id);
        Ok(Opened {
            account: AccountSummary::from(&entry.account),
            runtime: entry.runtime,
            added: true,
            replaced,
        })
    }

    /// Saves new `credentials` for the known Account `entry`; a run that still works with the old ones
    /// stops first. The caller holds the Account ([`Self::lock_account`]).
    async fn reopen(
        &self,
        entry: Entry,
        credentials: &StoredAccount,
    ) -> Result<Opened, ChangeError> {
        logging::for_account(entry.account.id, async {
            let change = self.save_for_known(&entry, credentials);
            match &entry.runtime {
                Some(runtime) => runtime.engine.change_credentials(change).await,
                None => change.await,
            }
        })
        .await
    }

    /// The part of [`Self::reopen`] once nothing runs any more. Changes only its own fields of the
    /// entry: the Account may have been renamed since `entry` was read.
    async fn save_for_known(
        &self,
        entry: &Entry,
        credentials: &StoredAccount,
    ) -> Result<Opened, ChangeError> {
        let id = entry.account.id;
        let display_name = credentials.display_name.as_deref().unwrap_or_default();
        let _changing = self.changing.lock().await;
        if entry.account.display_name != display_name {
            accounts::set_display_name(&self.shared.app_pool, id, display_name).await?;
            self.update_entry(id, |entry| {
                entry.account.display_name = display_name.to_owned();
            });
        }
        let replaced = self.replace_credentials(id, credentials).await?;
        let mut account = entry.account.clone();
        if let Some(current) = self.entry(id) {
            account = current.account;
        }
        let runtime = match &entry.runtime {
            Some(runtime) => {
                runtime.start_due.store(false, Ordering::SeqCst);
                Some(runtime.clone())
            }
            None => start(account.clone(), &self.shared).await.runtime,
        };
        self.update_entry(id, |entry| {
            entry.runtime = runtime.clone();
            entry.signed_in = true;
        });
        *lock(&self.current) = Some(id);
        Ok(Opened {
            account: AccountSummary::from(&account),
            runtime,
            added: false,
            replaced,
        })
    }

    /// Adds the Account to the Account list and saves its credentials: both or neither. A database
    /// file or keyring entry that already has its id belongs to a lost Account list (`app.db` was
    /// deleted). The file is removed, because the state of one Account must never become another's;
    /// the entry is replaced and answered.
    async fn insert(
        &self,
        credentials: &StoredAccount,
        display_name: &str,
    ) -> Result<(Account, Option<StoredAccount>), ChangeError> {
        let mut tx = self.shared.app_pool.begin().await?;
        let account = accounts::insert(&mut tx, credentials.identity(), display_name).await?;
        db::delete_files(&db::account_database_path(
            &self.shared.data_dir,
            account.id,
        ))
        .map_err(DbError::from)?;
        tx.commit().await?;
        // After the commit: the keyring may ask the user to unlock it, and nothing else could use the
        // app database meanwhile.
        match self.replace_credentials(account.id, credentials).await {
            Ok(replaced) => {
                log::info!("Account {} added", account.id);
                Ok((account, replaced))
            }
            Err(error) => {
                if let Err(error) = accounts::delete(&self.shared.app_pool, account.id).await {
                    log::error!("Account {} cannot be removed again: {error}", account.id);
                }
                Err(error)
            }
        }
    }

    /// Saves the credentials of the Account `id`; answers those that were stored before.
    async fn replace_credentials(
        &self,
        id: i64,
        credentials: &StoredAccount,
    ) -> Result<Option<StoredAccount>, ChangeError> {
        let credentials = credentials.clone();
        let replaced = on_keyring(&self.shared.credentials, move |store| {
            let replaced = store.load(id).ok().flatten();
            store.save(id, &credentials).map(|()| replaced)
        })
        .await?;
        Ok(replaced)
    }

    /// Whether the keyring holds the API Key or API Token of `credentials` for any Account other than
    /// `except` that is not being signed out.
    async fn is_in_use(&self, credentials: &StoredAccount, except: Option<i64>) -> bool {
        let ids: Vec<i64> = lock(&self.entries)
            .iter()
            .filter(|entry| !entry.signing_out && Some(entry.account.id) != except)
            .map(|entry| entry.account.id)
            .collect();
        let credential = credentials.credential.clone();
        on_keyring(&self.shared.credentials, move |store| {
            // An Account that lost the rest of its credentials still needs its key to sign in again.
            ids.into_iter().any(|id| match store.load_credential(id) {
                Ok(stored) => stored.is_some_and(|stored| stored == credential),
                Err(CredentialError::Corrupt) => false,
                // Unknown: rather leave a key valid than revoke one that is needed.
                Err(CredentialError::Keyring(_) | CredentialError::File(_)) => true,
            })
        })
        .await
    }

    /// Reads from the keyring which Accounts are signed in. A keyring that is not available says
    /// nothing about an Account, so its last answer stands. When the current Account is not signed
    /// in any more, the first one that is becomes current. One whose database cannot be opened is
    /// current only while no other is signed in, so it does not hide them. The caller holds
    /// `changing` (or has the only copy).
    async fn refresh(&self) {
        let entries: Vec<Entry> = lock(&self.entries).clone();
        for Entry { account, .. } in &entries {
            if let Some(signed_in) = self.signed_in(account).await {
                self.update_entry(account.id, |entry| entry.signed_in = signed_in);
            }
        }
        let entries = lock(&self.entries);
        let mut current = lock(&self.current);
        // In the order of preference: those that can be opened, the current one first.
        *current = entries
            .iter()
            .filter(|entry| entry.signed_in)
            .map(|entry| (entry.runtime.is_none(), entry.account.id))
            .min_by_key(|(unavailable, id)| (*unavailable, Some(*id) != *current))
            .map(|(_, id)| id);
    }

    fn update_entry(&self, id: i64, change: impl FnOnce(&mut Entry)) {
        if let Some(entry) = lock(&self.entries)
            .iter_mut()
            .find(|entry| entry.account.id == id)
        {
            change(entry);
        }
    }

    /// Whether the keyring holds the credentials of `account`; an entry that cannot be read does not
    /// count. `None` when the keyring is not available.
    async fn signed_in(&self, account: &Account) -> Option<bool> {
        match instance_session::stored_account(&self.shared.credentials, account).await {
            Ok(stored) => Some(stored.is_some()),
            Err(error @ CredentialError::Corrupt) => {
                log::warn!("Account {}: {error}", account.id);
                Some(false)
            }
            Err(error @ (CredentialError::Keyring(_) | CredentialError::File(_))) => {
                log::warn!("Account {}: {error}", account.id);
                None
            }
        }
    }

    fn current_entry(&self) -> Option<Entry> {
        let id = (*lock(&self.current))?;
        self.entry(id)
    }

    fn entry(&self, id: i64) -> Option<Entry> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.account.id == id)
            .cloned()
    }

    fn find(&self, identity: Identity<'_>) -> Option<Entry> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.account.identity() == identity)
            .cloned()
    }

    fn signed_in_runtimes(&self) -> Vec<AccountRuntime> {
        lock(&self.entries)
            .iter()
            .filter(|entry| entry.signed_in)
            .filter_map(|entry| entry.runtime.clone())
            .collect()
    }

    fn runtimes(&self) -> Vec<AccountRuntime> {
        lock(&self.entries)
            .iter()
            .filter_map(|entry| entry.runtime.clone())
            .collect()
    }
}

async fn start(account: Account, shared: &Shared) -> Entry {
    let runtime = match logging::for_account(
        account.id,
        AccountRuntime::start(account.clone(), shared),
    )
    .await
    {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            log::error!("Account {} cannot be opened: {error}", account.id);
            None
        }
    };
    Entry {
        account,
        runtime,
        signed_in: false,
        signing_out: false,
        busy: Arc::default(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod sync_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Credentials;
    use crate::credentials::{CredentialStore, MemoryStore, StoredAccount};
    use crate::db::{folders, sync_state};
    use crate::instance::fake::CallKind;
    use crate::instance::fake::FAKE_PASSWORD;
    use crate::instance::{ConnectionSettings, ProxyHeader};
    use crate::instance::{FakeInstance, InstanceKind};
    use crate::instance_session::HttpConnector;
    use std::path::Path;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Nothing listens there, so the background work never reaches an Instance.
    const URL: &str = "http://127.0.0.1:9";

    fn summary(id: i64, user_id: &str) -> AccountSummary {
        AccountSummary {
            id,
            kind: InstanceKind::PaperlessAi,
            instance_url: URL.into(),
            user_id: user_id.into(),
            display_name: format!("User {user_id}"),
            name: format!("User {user_id}"),
        }
    }

    /// The current Account.
    #[derive(Debug, Clone, PartialEq, Eq)]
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

    impl Accounts {
        /// Whether `id` is the current Account.
        pub fn is_current(&self, id: i64) -> bool {
            *lock(&self.current) == Some(id)
        }

        /// The current Account, as last read from the keyring.
        pub fn last_status(&self) -> AccountStatus {
            match self.current_entry() {
                None => AccountStatus::SignedOut,
                Some(entry) => {
                    let account = AccountSummary::from(&entry.account);
                    match entry.runtime {
                        Some(_) => AccountStatus::SignedIn { account },
                        None => AccountStatus::Unavailable { account },
                    }
                }
            }
        }

        /// The current Account, read from the keyring.
        async fn status(&self) -> AccountStatus {
            self.list().await;
            self.last_status()
        }

        /// The state of each Account, in the order they were added.
        async fn states(&self) -> Vec<AccountState> {
            let entries = self.list().await;
            entries.into_iter().map(|entry| entry.state).collect()
        }
    }

    fn credentials(user_id: &str) -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            connection: URL.into(),
            credential: format!("pai_{user_id}"),
            user_id: user_id.into(),
            display_name: Some(format!("User {user_id}")),
        }
    }

    fn signed_in_with(client: &FakeInstance, issued_key: bool) -> SignInRefresh<'_> {
        SignInRefresh::PaperlessAi { client, issued_key }
    }

    /// A store whose keyring can be made unavailable for reading and saving, or refuse to delete.
    #[derive(Default)]
    pub(super) struct LockableStore {
        store: MemoryStore,
        pub(super) locked: AtomicBool,
        keeps_entries: AtomicBool,
    }

    impl LockableStore {
        fn check(&self) -> Result<(), CredentialError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(CredentialError::Keyring("locked".into()));
            }
            Ok(())
        }
    }

    impl CredentialStore for LockableStore {
        fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
            self.check()?;
            self.store.load(id)
        }

        fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
            self.check()?;
            self.store.save(id, account)
        }

        fn delete(&self, id: i64) -> Result<(), CredentialError> {
            if self.keeps_entries.load(Ordering::SeqCst) {
                return Err(CredentialError::Keyring("refused".into()));
            }
            self.store.delete(id)
        }
    }

    /// The app on one data directory; `start` again plays a restart.
    struct App {
        dir: tempfile::TempDir,
        store: Arc<MemoryStore>,
    }

    impl App {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                store: Arc::default(),
            }
        }

        fn path(&self) -> &Path {
            self.dir.path()
        }

        async fn start(&self) -> Accounts {
            self.start_with(self.store.clone()).await
        }

        async fn start_with(&self, credentials: SharedCredentialStore) -> Accounts {
            self.start_reporting(credentials, Arc::new(|_, _| {})).await
        }

        async fn start_reporting(
            &self,
            credentials: SharedCredentialStore,
            events: EventSink,
        ) -> Accounts {
            Accounts::load(Shared {
                data_dir: self.path().to_owned(),
                app_pool: db::open_app(&db::app_database_path(self.path()))
                    .await
                    .unwrap(),
                credentials,
                connector: Arc::new(HttpConnector),
                hasher: Hasher::default(),
                events,
            })
            .await
            .unwrap()
        }

        /// Signs in as `user_id`, as if the Instance had just accepted it.
        async fn sign_in(&self, accounts: &Accounts, user_id: &str) -> SignInOutcome {
            accounts
                .complete_sign_in(
                    credentials(user_id),
                    signed_in_with(&FakeInstance::builtin(), true),
                )
                .await
        }
    }

    /// Signs the current Account out, as the window does.
    async fn sign_out_current(accounts: &Accounts) -> Result<(), CredentialError> {
        match accounts.current_entry() {
            Some(entry) => accounts.sign_out(entry.account.id).await,
            None => Ok(()),
        }
    }

    /// Waits until `done`, at most five seconds.
    async fn wait_for(what: &str, done: impl Fn() -> bool) {
        for _ in 0..250 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{what} did not happen");
    }

    /// Ends an app run: its pools let go of the files.
    async fn quit(accounts: Accounts) {
        for runtime in accounts.runtimes() {
            runtime.stop().await;
        }
        accounts.shared.app_pool.close().await;
    }

    #[tokio::test]
    async fn the_first_sign_in_adds_the_account_with_its_own_database() {
        let app = App::new();
        // Earlier builds kept everything in this file.
        let old = app.path().join("paperless-ai-desktop.db");
        std::fs::write(&old, "old").unwrap();
        let accounts = app.start().await;
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        assert!(accounts.current().is_none());

        let fake = FakeInstance::builtin().signed_out();
        let accepted = account::sign_in(
            &fake,
            &URL.into(),
            "My Laptop",
            Credentials::Password {
                username: "anna",
                password: FAKE_PASSWORD,
            },
        )
        .await
        .unwrap();
        let outcome = accounts
            .complete_sign_in(accepted, signed_in_with(&fake, true))
            .await;

        let SignInOutcome::SignedIn { account, added } = outcome else {
            panic!("signed in, not {outcome:?}");
        };
        assert!(added);
        assert_eq!(accounts.status().await, AccountStatus::SignedIn { account });
        assert!(db::account_database_path(app.path(), 1).exists());
        let runtime = accounts.current().unwrap();
        assert_eq!(
            instance_settings::kind(&runtime.pool).await,
            Some(InstanceKind::PaperlessAi)
        );
        assert_eq!(std::fs::read(&old).unwrap(), b"old", "left alone");
    }

    #[tokio::test]
    async fn each_account_keeps_its_own_state_across_sign_ins_and_restarts() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let first = accounts.current().unwrap();
        folders::add_folder(&first.pool, "/scans", None)
            .await
            .unwrap();
        first.engine.pause().await.unwrap();
        sign_out_current(&accounts).await.unwrap();
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);

        app.sign_in(&accounts, "2").await;
        let second = accounts.current().unwrap();
        assert!(accounts.is_current(2) && !accounts.is_current(1));
        assert!(folders::get_folders(&second.pool).await.unwrap().is_empty());
        assert!(!second.engine.is_paused());
        assert!(
            first.session.sync_client().await.is_none(),
            "the first Account sends nothing with the second one's credentials"
        );
        quit(accounts).await;

        let accounts = app.start().await;
        assert!(accounts.is_current(2), "only the second is signed in");
        app.sign_in(&accounts, "1").await;
        assert!(accounts.is_current(1));
        let first = accounts.current().unwrap();
        assert_eq!(folders::get_folders(&first.pool).await.unwrap().len(), 1);
        assert!(first.engine.is_paused());
        assert_eq!(
            accounts::list(&accounts.shared.app_pool)
                .await
                .unwrap()
                .len(),
            2,
            "signing in again adds nothing"
        );
        quit(accounts).await;
    }

    #[tokio::test]
    async fn folders_another_account_of_the_instance_watches_are_reported_before_adding() {
        let app = App::new();
        let accounts = app.start().await;
        let scans = app.path().join("scans");
        std::fs::create_dir_all(scans.join("2026")).unwrap();
        std::fs::create_dir(app.path().join("other")).unwrap();
        let text = |path: &Path| path.to_str().unwrap().to_owned();

        app.sign_in(&accounts, "1").await;
        let first = accounts.current().unwrap();
        let watched = watched_folders::add(&first.pool, &text(&scans))
            .await
            .unwrap()
            .path;
        accounts.rename(first.id, "Private").await.unwrap();
        // Signed out, its Documents are still on the Instance.
        sign_out_current(&accounts).await.unwrap();

        app.sign_in(&accounts, "2").await;
        let second = accounts.current().unwrap();
        for (path, overlaps) in [
            (scans.clone(), true),
            (scans.join("2026"), true),
            (app.path().to_owned(), true),
            (app.path().join("other"), false),
            (app.path().join("missing"), false),
        ] {
            let shared = accounts.shared_folders(&second, &text(&path)).await;
            let expected = match watched_folders::resolve(&text(&path)).await {
                Ok(path) if overlaps => vec![SharedFolder {
                    path: path.to_string(),
                    account_name: "Private".into(),
                    existing_path: watched.clone(),
                }],
                _ => Vec::new(),
            };
            assert_eq!(shared.unwrap(), expected, "{}", path.display());
        }
        let own = accounts.shared_folders(&first, &text(&scans)).await;
        assert!(own.unwrap().is_empty(), "adding it is refused");

        // Copying asks as well, until the folder is there. Across Accounts it may be added.
        let to_copy = accounts.shared_folders_to_copy(&second, &first).await;
        assert_eq!(to_copy.unwrap().len(), 1);
        second.copy_watched_folders(&first).await.unwrap();
        assert_eq!(folders::get_folders(&second.pool).await.unwrap().len(), 1);
        let to_copy = accounts.shared_folders_to_copy(&second, &first).await;
        assert!(to_copy.unwrap().is_empty());

        // Another address or another kind is another Instance.
        for (kind, instance_url) in [
            (InstanceKind::PaperlessAi, "http://127.0.0.1:10"),
            (InstanceKind::PaperlessNgx, URL),
        ] {
            let elsewhere = StoredAccount {
                kind,
                connection: instance_url.into(),
                ..credentials("3")
            };
            let fake = FakeInstance::builtin();
            accounts
                .complete_sign_in(elsewhere, signed_in_with(&fake, false))
                .await;
            let third = accounts.current().unwrap();
            assert!(third.id > second.id);
            let shared = accounts.shared_folders(&third, &text(&scans)).await;
            assert!(shared.unwrap().is_empty(), "{kind:?} {instance_url}");
        }
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_account_database_that_cannot_be_opened_leaves_the_others_running() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        sign_out_current(&accounts).await.unwrap();
        app.sign_in(&accounts, "2").await;
        quit(accounts).await;
        let broken = db::account_database_path(app.path(), 2);
        db::delete_files(&broken).unwrap();
        std::fs::write(&broken, vec![b'x'; 8192]).unwrap();

        let accounts = app.start().await;
        assert_eq!(
            accounts.status().await,
            AccountStatus::Unavailable {
                account: summary(2, "2")
            }
        );
        assert!(accounts.current().is_none());
        assert_eq!(accounts.runtimes().len(), 1);
        assert_eq!(
            accounts.states().await,
            [AccountState::SignedOut, AccountState::Unavailable]
        );
        assert_eq!(
            app.sign_in(&accounts, "2").await,
            SignInOutcome::Unavailable {
                account: summary(2, "2"),
                added: false
            },
            "still broken"
        );

        assert!(accounts.list().await[1].signed_in);
        sign_out_current(&accounts).await.unwrap();
        assert!(app.store.load(2).unwrap().is_none());
        assert!(!accounts.list().await[1].signed_in, "still unavailable");
        assert!(matches!(
            app.sign_in(&accounts, "1").await,
            SignInOutcome::SignedIn { .. }
        ));

        // Repaired while the app runs: the next sign-in opens it.
        db::delete_files(&broken).unwrap();
        assert!(matches!(
            app.sign_in(&accounts, "2").await,
            SignInOutcome::SignedIn { .. }
        ));
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_account_database_that_cannot_be_opened_does_not_hide_another_account() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        quit(accounts).await;
        let broken = db::account_database_path(app.path(), 1);
        db::delete_files(&broken).unwrap();
        std::fs::write(&broken, vec![b'x'; 8192]).unwrap();

        let accounts = app.start().await;
        let second = AccountStatus::SignedIn {
            account: summary(2, "2"),
        };
        assert_eq!(accounts.status().await, second);
        accounts.sign_out(2).await.unwrap();
        assert_eq!(
            accounts.status().await,
            AccountStatus::Unavailable {
                account: summary(1, "1")
            },
            "no other is signed in"
        );
        app.sign_in(&accounts, "2").await;
        assert_eq!(accounts.status().await, second);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_new_account_never_takes_over_a_left_over_database() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let runtime = accounts.current().unwrap();
        folders::add_folder(&runtime.pool, "/private", None)
            .await
            .unwrap();
        quit(accounts).await;
        // The Account list is lost, so ids start at 1 again.
        db::delete_files(&db::app_database_path(app.path())).unwrap();
        let database = db::account_database_path(app.path(), 1);
        let left_over = std::fs::read(&database).unwrap();

        let accounts = app.start().await;
        // As if the start could not delete it.
        std::fs::write(&database, left_over).unwrap();
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        app.sign_in(&accounts, "2").await;
        let runtime = accounts.current().unwrap();
        assert!(folders::get_folders(&runtime.pool)
            .await
            .unwrap()
            .is_empty());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_entry_without_an_account_counts_as_signed_out() {
        let app = App::new();
        app.store.save(1, &credentials("1")).unwrap();
        let accounts = app.start().await;
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        assert!(accounts.runtimes().is_empty());
    }

    #[tokio::test]
    async fn each_account_keeps_its_own_credentials() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        assert_eq!(app.store.load(1).unwrap(), Some(credentials("1")));
        assert_eq!(app.store.load(2).unwrap(), Some(credentials("2")));
        assert!(accounts.is_current(2), "the one signed in last");
        for runtime in accounts.runtimes() {
            assert!(runtime.session.sync_client().await.is_some());
        }

        sign_out_current(&accounts).await.unwrap();
        assert!(app.store.load(2).unwrap().is_none());
        assert_eq!(app.store.load(1).unwrap(), Some(credentials("1")));
        assert!(accounts.is_current(1), "still signed in");
        sign_out_current(&accounts).await.unwrap();
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        accounts
            .sign_out(9)
            .await
            .expect("there is no such Account");
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_missing_or_unreadable_entry_signs_out_only_its_account() {
        for unreadable in [false, true] {
            let app = App::new();
            let accounts = app.start().await;
            for user_id in ["1", "2", "3"] {
                app.sign_in(&accounts, user_id).await;
            }
            quit(accounts).await;
            app.store.delete(1).unwrap();
            if unreadable {
                app.store.set_raw(1, "{not json");
            }

            let accounts = app.start().await;
            assert_eq!(
                accounts.status().await,
                AccountStatus::SignedIn {
                    account: summary(2, "2")
                }
            );
            let mut signed_in = Vec::new();
            for runtime in accounts.runtimes() {
                signed_in.push(runtime.session.sync_client().await.is_some());
            }
            assert_eq!(signed_in, [false, true, true]);
            let (signed_in, signed_out) = (AccountState::SignedIn, AccountState::SignedOut);
            assert_eq!(accounts.states().await, [signed_out, signed_in, signed_in]);

            // The current Account loses its entry while the app runs.
            app.store.delete(2).unwrap();
            assert_eq!(
                accounts.status().await,
                AccountStatus::SignedIn {
                    account: summary(3, "3")
                }
            );
            quit(accounts).await;
        }
    }

    /// The outcome of signing in as user 1 with an API Key, and how often it was revoked.
    async fn sign_in_revoking(accounts: &Accounts, issued_key: bool) -> (SignInOutcome, usize) {
        let fake = FakeInstance::builtin();
        let outcome = accounts
            .complete_sign_in(credentials("1"), signed_in_with(&fake, issued_key))
            .await;
        (outcome, fake.call_count(CallKind::SignOut))
    }

    #[tokio::test]
    async fn an_account_that_cannot_be_added_is_not_signed_in_and_only_an_issued_key_is_revoked() {
        for (issued_key, revoked) in [(true, 1), (false, 0)] {
            let app = App::new();
            let accounts = app.start().await;
            accounts.shared.app_pool.close().await;
            assert_eq!(
                sign_in_revoking(&accounts, issued_key).await,
                (SignInOutcome::failed(SignInFailure::Other), revoked)
            );
            assert!(app.store.load(1).unwrap().is_none());
            assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        }
    }

    #[tokio::test]
    async fn credentials_that_cannot_be_saved_add_no_account_and_only_an_issued_key_is_revoked() {
        for (issued_key, revoked) in [(true, 1), (false, 0)] {
            let app = App::new();
            let store = Arc::new(LockableStore::default());
            let accounts = app.start_with(store.clone()).await;
            store.locked.store(true, Ordering::SeqCst);
            let (outcome, revocations) = sign_in_revoking(&accounts, issued_key).await;
            assert!(
                matches!(
                    outcome,
                    SignInOutcome::Failed {
                        reason: SignInFailure::KeyringUnavailable,
                        message: Some(_)
                    }
                ),
                "{outcome:?}"
            );
            assert_eq!(revocations, revoked);
            quit(accounts).await;

            let accounts = app.start_with(store).await;
            assert!(accounts.runtimes().is_empty());
            quit(accounts).await;
        }
    }

    #[tokio::test]
    async fn an_unavailable_keyring_does_not_change_the_current_account() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        let accounts = app.start_with(store.clone()).await;
        sign_in_revoking(&accounts, true).await;
        quit(accounts).await;

        store.locked.store(true, Ordering::SeqCst);
        let accounts = app.start_with(store.clone()).await;
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        store.locked.store(false, Ordering::SeqCst);
        let signed_in = AccountStatus::SignedIn {
            account: summary(1, "1"),
        };
        assert_eq!(accounts.status().await, signed_in);
        store.locked.store(true, Ordering::SeqCst);
        assert_eq!(accounts.status().await, signed_in, "the last answer stands");
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        assert!(accounts.is_current(1));
        sign_out_current(&accounts).await.unwrap();
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        assert_eq!(accounts.states().await, [AccountState::SignedOut]);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_sign_in_revokes_the_key_it_replaces() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .and(header("x-api-key", "pai_old"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let app = App::new();
        // Left over from a lost Account list, under the id the next Account gets.
        let old = StoredAccount {
            connection: ConnectionSettings::new(server.uri()),
            credential: "pai_old".into(),
            ..credentials("9")
        };
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        let sign_in = |key: &str| {
            app.store.save(1, &old).unwrap();
            let entered = StoredAccount {
                credential: key.into(),
                ..credentials("1")
            };
            accounts.complete_sign_in(entered, signed_in_with(&fake, false))
        };

        // The same key pasted again stays valid.
        sign_in("pai_old").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(server.received_requests().await.unwrap().is_empty());

        sign_in("pai_new").await;
        for _ in 0..100 {
            if !server.received_requests().await.unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert_eq!(app.store.load(1).unwrap().unwrap().credential, "pai_new");

        // Another left-over entry holds the key Account 1 uses by now.
        let in_use = StoredAccount {
            credential: "pai_new".into(),
            ..old.clone()
        };
        app.store.save(2, &in_use).unwrap();
        app.sign_in(&accounts, "2").await;
        assert!(accounts.is_current(2));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn signing_in_as_a_known_account_adds_nothing_and_revokes_its_old_key() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .and(header("x-api-key", "pai_old"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let app = App::new();
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        let sign_in = |user_id: &str, key: &str| {
            let entered = StoredAccount {
                connection: ConnectionSettings::new(server.uri()),
                credential: key.into(),
                ..credentials(user_id)
            };
            accounts.complete_sign_in(entered, signed_in_with(&fake, false))
        };
        let outcome = sign_in("1", "pai_old").await;
        assert!(matches!(
            outcome,
            SignInOutcome::SignedIn { added: true, .. }
        ));
        sign_in("2", "pai_other").await;
        accounts.rename(1, "Private").await.unwrap();

        for key in ["pai_old", "pai_new"] {
            match sign_in("1", key).await {
                SignInOutcome::SignedIn { account, added } => {
                    assert!(!added);
                    assert_eq!((account.id, account.name.as_str()), (1, "Private"));
                }
                outcome => panic!("signed in, not {outcome:?}"),
            }
            assert_eq!(app.store.load(1).unwrap().unwrap().credential, key);
        }
        assert_eq!(accounts.list().await.len(), 2);
        let revocations = async || {
            let requests = server.received_requests().await.unwrap();
            let deletes = requests
                .iter()
                .filter(|request| request.method.as_str() == "DELETE");
            deletes.count()
        };
        for _ in 0..100 {
            if revocations().await > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            revocations().await,
            1,
            "once, for the key that was replaced by another"
        );
        quit(accounts).await;
    }

    /// An Instance that accepts every revocation, and the API Keys it was asked to revoke.
    async fn revoking_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn a_replaced_key_is_revoked_with_the_proxy_headers_of_the_new_sign_in() {
        let server = revoking_server().await;
        let app = App::new();
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        for (key, value) in [("pai_old", "old"), ("pai_new", "new")] {
            let mut entered = at(&server, "1", key);
            entered.connection.secrets.proxy_headers = vec![ProxyHeader {
                name: "X-Proxy-Auth".into(),
                value: value.into(),
            }];
            accounts
                .complete_sign_in(entered, signed_in_with(&fake, false))
                .await;
        }
        assert_eq!(revoked_keys(&server).await, ["pai_old"]);
        let requests = server.received_requests().await.unwrap();
        let revocation = requests
            .iter()
            .find(|request| request.method.as_str() == "DELETE")
            .unwrap();
        assert_eq!(revocation.headers["x-proxy-auth"], "new");
        quit(accounts).await;
    }

    #[tokio::test]
    async fn stored_settings_that_cannot_be_read_now_are_not_missing_ones() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        store.save(1, &credentials("1")).unwrap();
        let accounts = app.start_with(store.clone()).await;
        let stored = accounts.stored_connection(1).await.unwrap();
        assert_eq!(stored, Some(credentials("1").connection));
        assert_eq!(accounts.stored_connection(2).await.unwrap(), None);

        store.locked.store(true, Ordering::SeqCst);
        assert!(accounts.stored_connection(1).await.is_err());
        quit(accounts).await;
    }

    async fn revoked_keys(server: &MockServer) -> Vec<String> {
        // Revoking runs in the background.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let requests = server.received_requests().await.unwrap();
        requests
            .iter()
            .filter(|request| request.method.as_str() == "DELETE")
            .map(|request| request.headers["x-api-key"].to_str().unwrap().to_owned())
            .collect()
    }

    fn at(server: &MockServer, user_id: &str, key: &str) -> StoredAccount {
        StoredAccount {
            connection: ConnectionSettings::new(server.uri()),
            credential: key.into(),
            ..credentials(user_id)
        }
    }

    #[tokio::test]
    async fn signing_in_again_as_the_same_user_continues_with_the_kept_state() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let pool = accounts.get(1).unwrap().pool;
        folders::add_folder(&pool, "/scans", None).await.unwrap();
        accounts.sign_out(1).await.unwrap();
        assert_eq!(accounts.states().await, [AccountState::SignedOut]);

        let fake = FakeInstance::builtin();
        let outcome = accounts
            .sign_in_again(1, credentials("1"), signed_in_with(&fake, true))
            .await;
        assert_eq!(
            outcome,
            SignInOutcome::SignedIn {
                account: summary(1, "1"),
                added: false
            }
        );
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        let pool = accounts.get(1).unwrap().pool;
        assert_eq!(folders::get_folders(&pool).await.unwrap().len(), 1);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn another_user_changes_nothing_until_the_user_adds_them() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        accounts.sign_out(1).await.unwrap();
        let fake = FakeInstance::builtin();
        let outcome = accounts
            .sign_in_again(1, credentials("2"), signed_in_with(&fake, true))
            .await;
        assert_eq!(
            outcome,
            SignInOutcome::OtherUser {
                display_name: "User 2".into(),
                existing: None
            }
        );
        assert_eq!(accounts.states().await, [AccountState::SignedOut]);
        assert!(app.store.load(1).unwrap().is_none());

        assert_eq!(
            accounts.accept_other_user().await,
            SignInOutcome::SignedIn {
                account: summary(2, "2"),
                added: true
            }
        );
        assert_eq!(
            accounts.states().await,
            [AccountState::SignedOut, AccountState::SignedIn]
        );
        assert!(app.store.load(1).unwrap().is_none());
        assert_eq!(app.store.load(2).unwrap(), Some(credentials("2")));
        assert_eq!(
            accounts.accept_other_user().await,
            SignInOutcome::failed(SignInFailure::Other),
            "only once"
        );
        quit(accounts).await;
    }

    #[tokio::test]
    async fn another_user_with_an_account_can_use_that_one() {
        let server = revoking_server().await;
        let app = App::new();
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        for (user_id, key) in [("1", "pai_1"), ("2", "pai_2")] {
            accounts
                .complete_sign_in(at(&server, user_id, key), signed_in_with(&fake, true))
                .await;
        }
        let outcome = accounts
            .sign_in_again(1, at(&server, "2", "pai_new"), signed_in_with(&fake, true))
            .await;
        let SignInOutcome::OtherUser {
            existing: Some(existing),
            ..
        } = outcome
        else {
            panic!("another user, not {outcome:?}");
        };
        assert_eq!(existing.id, 2);
        assert_eq!(app.store.load(2).unwrap().unwrap().credential, "pai_2");

        let outcome = accounts.accept_other_user().await;
        assert!(matches!(
            outcome,
            SignInOutcome::SignedIn { account, added: false } if account.id == 2
        ));
        assert_eq!(app.store.load(1).unwrap().unwrap().credential, "pai_1");
        assert_eq!(app.store.load(2).unwrap().unwrap().credential, "pai_new");
        assert_eq!(revoked_keys(&server).await, ["pai_2"]);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn declining_another_user_revokes_only_an_issued_key_no_account_uses() {
        for (key, issued_key, revoked) in [
            ("pai_new", true, true),
            ("pai_new", false, false),
            ("pai_2", true, false),
        ] {
            let server = revoking_server().await;
            let app = App::new();
            let accounts = app.start().await;
            let fake = FakeInstance::builtin();
            for (user_id, used) in [("1", "pai_1"), ("2", "pai_2")] {
                accounts
                    .complete_sign_in(at(&server, user_id, used), signed_in_with(&fake, true))
                    .await;
            }
            accounts
                .sign_in_again(1, at(&server, "2", key), signed_in_with(&fake, issued_key))
                .await;
            assert!(revoked_keys(&server).await.is_empty(), "not decided yet");
            accounts.decline_other_user().await;
            let expected: &[&str] = if revoked { &[key] } else { &[] };
            assert_eq!(revoked_keys(&server).await, expected);
            for (id, used) in [(1, "pai_1"), (2, "pai_2")] {
                assert_eq!(app.store.load(id).unwrap().unwrap().credential, used);
            }
            quit(accounts).await;
        }
    }

    #[tokio::test]
    async fn a_held_key_is_revoked_when_another_sign_in_or_the_exit_ends_the_question() {
        for ended_by in ["sign-in", "exit"] {
            let server = revoking_server().await;
            let app = App::new();
            let accounts = app.start().await;
            app.sign_in(&accounts, "1").await;
            let fake = FakeInstance::builtin();
            accounts
                .sign_in_again(1, at(&server, "2", "pai_held"), signed_in_with(&fake, true))
                .await;
            match ended_by {
                "sign-in" => {
                    app.sign_in(&accounts, "3").await;
                }
                _ => {
                    accounts.decline_before_exit().await;
                    let requests = server.received_requests().await.unwrap();
                    assert_eq!(requests.len(), 1, "revoked before the app goes on to exit");
                }
            }
            assert_eq!(revoked_keys(&server).await, ["pai_held"], "{ended_by}");
            assert_eq!(
                accounts.accept_other_user().await,
                SignInOutcome::failed(SignInFailure::Other),
                "{ended_by}: nothing is held any more"
            );
            quit(accounts).await;
        }
    }

    #[tokio::test]
    async fn a_held_sign_in_survives_an_update_that_does_not_install() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let fake = FakeInstance::builtin();
        accounts
            .sign_in_again(1, credentials("2"), signed_in_with(&fake, true))
            .await;
        accounts.prepare_update().await.unwrap();
        accounts.abandon_update().await.unwrap();
        assert!(matches!(
            accounts.accept_other_user().await,
            SignInOutcome::SignedIn { added: true, .. }
        ));
        quit(accounts).await;
    }

    /// One Account that waits for an upload while it is signed out or removed does not hold up the
    /// others, nor the list.
    #[tokio::test]
    async fn ending_one_account_does_not_hold_up_the_others() {
        for remove in [true, false] {
            let app = App::new();
            let accounts = app.start().await;
            app.sign_in(&accounts, "1").await;
            app.sign_in(&accounts, "2").await;
            let upload = accounts.get(1).unwrap().engine.track_file();
            let ending = tokio::spawn({
                let accounts = accounts.clone();
                async move {
                    match remove {
                        true => accounts.remove(1).await.unwrap(),
                        false => accounts.sign_out(1).await.unwrap(),
                    }
                }
            });
            tokio::time::sleep(Duration::from_millis(100)).await;

            tokio::time::timeout(Duration::from_secs(5), async {
                accounts.rename(2, "Company").await.unwrap().unwrap();
                accounts.rename(1, "Private").await.unwrap().unwrap();
                assert_eq!(accounts.list().await.len(), 2);
                accounts.sign_out(2).await.unwrap();
                app.sign_in(&accounts, "2").await;
                app.sign_in(&accounts, "3").await;
            })
            .await
            .expect("the others go on");
            assert!(!ending.is_finished(), "the upload is still running");
            drop(upload);
            ending.await.unwrap();

            let names: Vec<_> = accounts
                .list()
                .await
                .into_iter()
                .map(|e| e.account.name)
                .collect();
            let expected: &[&str] = match remove {
                true => &["Company", "User 3"],
                false => &["Private", "Company", "User 3"],
            };
            assert_eq!(names, expected);
            quit(accounts).await;
        }
    }

    #[tokio::test]
    async fn a_sign_in_during_the_removal_of_its_account_adds_it_anew() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let upload = accounts.get(1).unwrap().engine.track_file();
        let removing = tokio::spawn({
            let accounts = accounts.clone();
            async move { accounts.remove(1).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let signing_in = tokio::spawn({
            let accounts = accounts.clone();
            async move { sign_in_revoking(&accounts, true).await.0 }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!signing_in.is_finished(), "waits for the removal");
        drop(upload);
        removing.await.unwrap().unwrap();
        assert_eq!(
            signing_in.await.unwrap(),
            SignInOutcome::SignedIn {
                account: summary(2, "1"),
                added: true
            }
        );
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        assert!(app.store.raw(1).is_none());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn two_sign_ins_of_a_new_user_add_one_account() {
        let app = App::new();
        let accounts = app.start().await;
        let (first, second) =
            tokio::join!(app.sign_in(&accounts, "1"), app.sign_in(&accounts, "1"));
        let added = [first, second]
            .iter()
            .filter(|outcome| matches!(outcome, SignInOutcome::SignedIn { added: true, .. }))
            .count();
        assert_eq!(added, 1);
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_shared_key_is_revoked_once_when_both_accounts_sign_out_together() {
        let server = revoking_server().await;
        let app = App::new();
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        for user_id in ["1", "2"] {
            accounts
                .complete_sign_in(
                    at(&server, user_id, "pai_shared"),
                    signed_in_with(&fake, false),
                )
                .await;
        }
        let (first, second) = tokio::join!(accounts.sign_out(1), accounts.sign_out(2));
        first.unwrap();
        second.unwrap();
        assert_eq!(revoked_keys(&server).await, ["pai_shared"]);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn the_account_name_survives_sign_ins_and_restarts() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let renamed = accounts.rename(1, " Private ").await.unwrap().unwrap();
        assert_eq!(renamed.name, "Private");
        assert_eq!(accounts.rename(9, "Other").await.unwrap(), None);
        app.sign_in(&accounts, "1").await;
        quit(accounts).await;

        let accounts = app.start().await;
        assert_eq!(accounts.list().await[0].account.name, "Private");
        let renamed = accounts.rename(1, "").await.unwrap().unwrap();
        assert_eq!(renamed.name, "User 1");
        quit(accounts).await;
    }

    #[tokio::test]
    async fn signing_out_another_account_leaves_the_current_one() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        accounts.sign_out(1).await.unwrap();
        assert!(app.store.load(1).unwrap().is_none());
        assert!(accounts.is_current(2));
        assert!(
            accounts.get(1).is_some(),
            "signed out, but still an Account"
        );
        assert!(accounts.get(3).is_none());
        quit(accounts).await;
    }

    /// The files of the Account databases.
    fn database_files(app: &App) -> Vec<String> {
        let mut files: Vec<_> = std::fs::read_dir(app.path().join("accounts"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        files
    }

    #[tokio::test]
    async fn removing_an_account_revokes_its_key_and_forgets_all_of_it() {
        let server = revoking_server().await;
        let app = App::new();
        let accounts = app.start().await;
        let fake = FakeInstance::builtin();
        for (user_id, key) in [("1", "pai_1"), ("2", "pai_2")] {
            accounts
                .complete_sign_in(at(&server, user_id, key), signed_in_with(&fake, true))
                .await;
        }
        let removed = accounts.get(2).unwrap();
        accounts.remove(2).await.unwrap();

        assert_eq!(revoked_keys(&server).await, ["pai_2"]);
        assert!(app.store.raw(2).is_none());
        assert!(accounts.get(2).is_none());
        assert!(removed.pool.is_closed());
        assert!(accounts.is_current(1), "one that is left");
        assert!(!database_files(&app)
            .iter()
            .any(|file| file.starts_with("2.")));
        assert!(app.store.raw(1).is_some());
        accounts.remove(2).await.expect("already gone");
        quit(accounts).await;

        let accounts = app.start().await;
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        let outcome = app.sign_in(&accounts, "2").await;
        assert!(
            matches!(&outcome, SignInOutcome::SignedIn { account, added: true } if account.id == 3),
            "a new Account, not {outcome:?}"
        );
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_key_two_accounts_share_is_revoked_only_with_the_last_of_them() {
        for remove in [true, false] {
            let server = revoking_server().await;
            let app = App::new();
            let accounts = app.start().await;
            let fake = FakeInstance::builtin();
            // The same user and key at two addresses of one Instance.
            let lan = at(&server, "1", "pai_shared");
            let public = StoredAccount {
                connection: ConnectionSettings::new(server.uri().replace("127.0.0.1", "localhost")),
                ..lan.clone()
            };
            for credentials in [lan, public] {
                accounts
                    .complete_sign_in(credentials, signed_in_with(&fake, false))
                    .await;
            }
            let end = |id| {
                let accounts = accounts.clone();
                async move {
                    match remove {
                        true => accounts.remove(id).await.unwrap(),
                        false => accounts.sign_out(id).await.unwrap(),
                    }
                }
            };
            end(2).await;
            assert!(app.store.raw(2).is_none());
            assert!(revoked_keys(&server).await.is_empty(), "still in use");
            end(1).await;
            assert_eq!(revoked_keys(&server).await, ["pai_shared"]);
            quit(accounts).await;
        }
    }

    #[tokio::test]
    async fn the_tray_pauses_every_signed_in_account_and_resumes_only_when_all_are_paused() {
        let app = App::new();
        let accounts = app.start().await;
        assert_eq!(accounts.all_paused(), None);
        for user_id in ["1", "2", "3"] {
            app.sign_in(&accounts, user_id).await;
        }
        accounts.sign_out(3).await.unwrap();
        let paused = || [1, 2, 3].map(|id| accounts.get(id).unwrap().engine.is_paused());

        accounts.get(1).unwrap().engine.pause().await.unwrap();
        assert_eq!(accounts.all_paused(), Some(false));
        accounts.toggle_pause_all().await;
        assert_eq!(paused(), [true, true, false], "signed out: left alone");
        assert_eq!(accounts.all_paused(), Some(true));
        accounts.toggle_pause_all().await;
        assert_eq!(paused(), [false; 3]);
        quit(accounts).await;
    }

    /// Nothing answers at [`URL`].
    #[tokio::test]
    async fn accounts_can_be_removed_offline_signed_out_or_with_a_broken_database() {
        let app = App::new();
        let accounts = app.start().await;
        for user_id in ["1", "2", "3"] {
            app.sign_in(&accounts, user_id).await;
        }
        accounts.sign_out(2).await.unwrap();
        quit(accounts).await;
        let broken = db::account_database_path(app.path(), 3);
        db::delete_files(&broken).unwrap();
        std::fs::write(&broken, vec![b'x'; 8192]).unwrap();

        let accounts = app.start().await;
        assert!(accounts.get(3).is_none(), "cannot be opened");
        for id in [1, 2, 3] {
            accounts.remove(id).await.unwrap();
            assert!(app.store.raw(id).is_none());
        }
        assert!(accounts.list().await.is_empty());
        assert_eq!(accounts.status().await, AccountStatus::SignedOut);
        quit(accounts).await;
        // Whatever still had a file open lets go of it with the app.
        let accounts = app.start().await;
        assert!(database_files(&app).is_empty());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_removal_waits_for_running_uploads_before_it_takes_the_credentials() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let upload = accounts.get(1).unwrap().engine.track_file();
        let removing = tokio::spawn({
            let accounts = accounts.clone();
            async move { accounts.remove(1).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(app.store.raw(1).is_some());
        drop(upload);
        removing.await.unwrap().unwrap();
        assert!(app.store.raw(1).is_none());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_account_whose_credentials_cannot_be_removed_stays() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        let accounts = app.start_with(store.clone()).await;
        app.sign_in(&accounts, "1").await;
        store.keeps_entries.store(true, Ordering::SeqCst);
        assert!(accounts.remove(1).await.is_err());
        store.keeps_entries.store(false, Ordering::SeqCst);
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        let pool = accounts.get(1).unwrap().pool;
        assert!(folders::get_folders(&pool).await.is_ok(), "still works");

        accounts.remove(1).await.unwrap();
        assert!(accounts.list().await.is_empty());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn the_next_start_finishes_a_removal_that_was_cut_short() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        accounts::delete(&accounts.shared.app_pool, 1)
            .await
            .unwrap();
        quit(accounts).await;
        assert!(db::account_database_path(app.path(), 1).exists());

        let accounts = app.start().await;
        assert_eq!(accounts.states().await, [AccountState::SignedIn]);
        assert!(database_files(&app)
            .iter()
            .all(|file| file.starts_with("2.")));
        quit(accounts).await;
    }

    #[tokio::test]
    async fn signing_in_again_replaces_the_credentials_once_running_files_have_finished() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        let upload = accounts.get(1).unwrap().engine.track_file();

        let signing_in = tokio::spawn({
            let accounts = accounts.clone();
            async move {
                let again = StoredAccount {
                    credential: "pai_again".into(),
                    ..credentials("1")
                };
                accounts
                    .complete_sign_in(again, signed_in_with(&FakeInstance::builtin(), true))
                    .await
            }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(app.store.load(1).unwrap(), Some(credentials("1")));
        drop(upload);
        signing_in.await.unwrap();
        assert_eq!(app.store.load(1).unwrap().unwrap().credential, "pai_again");
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_account_starts_once_the_keyring_is_unlocked() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        let accounts = app.start_with(store.clone()).await;
        sign_in_revoking(&accounts, true).await;
        quit(accounts).await;

        store.locked.store(true, Ordering::SeqCst);
        let found = Arc::new(AtomicBool::new(false));
        let events = found.clone();
        let accounts = app
            .start_reporting(
                store.clone(),
                Arc::new(move |_, event| {
                    if event == AccountEvent::CredentialsFound {
                        events.store(true, Ordering::SeqCst);
                    }
                }),
            )
            .await;
        accounts.refresh_at_start();
        let runtime = accounts.get(1).unwrap();
        wait_for("the start without credentials", || {
            runtime.start_due.load(Ordering::SeqCst)
        })
        .await;
        assert!(!accounts.credentials_found(1).await, "still locked");
        assert!(!found.load(Ordering::SeqCst));

        store.locked.store(false, Ordering::SeqCst);
        accounts.wake();
        wait_for("finding the credentials", || found.load(Ordering::SeqCst)).await;
        assert!(accounts.credentials_found(1).await);
        assert!(accounts.is_current(1));
        assert!(!accounts.credentials_found(1).await, "only once");
        wait_for("the late start", || {
            !runtime.start_due.load(Ordering::SeqCst)
        })
        .await;
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_account_that_loses_its_credentials_while_the_app_runs_is_signed_out() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        let lost = Arc::new(Mutex::new(Vec::new()));
        let events = lost.clone();
        let accounts = app
            .start_reporting(
                store.clone(),
                Arc::new(move |id, event| {
                    if event == AccountEvent::CredentialsLost {
                        lock(&events).push(id);
                    }
                }),
            )
            .await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        for runtime in accounts.runtimes() {
            runtime.engine.start_refresh_finished();
        }
        assert!(!accounts.credentials_lost(1).await, "still there");

        // A locked keyring says nothing about the credentials.
        lock(&lost).clear();
        store.locked.store(true, Ordering::SeqCst);
        accounts.wake();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(lock(&lost).is_empty());
        assert!(!accounts.credentials_lost(1).await);

        store.store.set_raw(1, "{damaged");
        store.locked.store(false, Ordering::SeqCst);
        accounts.wake();
        wait_for("losing the credentials", || lock(&lost).contains(&1)).await;
        assert!(accounts.credentials_lost(1).await);
        assert!(!accounts.credentials_lost(1).await, "only once");
        assert!(!lock(&lost).contains(&2));
        let states: Vec<_> = accounts.last_list().iter().map(|a| a.state).collect();
        assert_eq!(states, [AccountState::SignedOut, AccountState::SignedIn]);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_update_pauses_all_accounts_before_it_waits_for_uploads() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        let upload = accounts.get(1).unwrap().engine.track_file();
        let preparing = tokio::spawn({
            let accounts = accounts.clone();
            async move { accounts.prepare_update().await }
        });
        let second = accounts.get(2).unwrap().engine;
        wait_for("the pause of the second Account", || second.is_paused()).await;
        assert!(!preparing.is_finished(), "an upload is still running");
        drop(upload);
        preparing.await.unwrap().unwrap();
        quit(accounts).await;
    }

    /// Saving waits until the test goes on, as the system's prompt to unlock the keyring does.
    struct PromptingStore {
        prompted: std::sync::mpsc::Sender<()>,
        answer: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl CredentialStore for PromptingStore {
        fn load(&self, _: i64) -> Result<Option<StoredAccount>, CredentialError> {
            Ok(None)
        }

        fn save(&self, _: i64, _: &StoredAccount) -> Result<(), CredentialError> {
            self.prompted.send(()).unwrap();
            let _ = lock(&self.answer).recv_timeout(Duration::from_secs(10));
            Ok(())
        }

        fn delete(&self, _: i64) -> Result<(), CredentialError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_app_settings_stay_readable_while_the_keyring_asks_to_be_unlocked() {
        let app = App::new();
        let (prompted, prompts) = std::sync::mpsc::channel();
        let (answer, answers) = std::sync::mpsc::channel();
        let store = PromptingStore {
            prompted,
            answer: Mutex::new(answers),
        };
        let accounts = app.start_with(Arc::new(store)).await;
        let signing_in = tokio::spawn({
            let accounts = accounts.clone();
            async move { sign_in_revoking(&accounts, true).await }
        });
        wait_for("the prompt", || prompts.try_recv().is_ok()).await;
        tokio::time::timeout(
            Duration::from_secs(2),
            accounts::list(&accounts.shared.app_pool),
        )
        .await
        .expect("the app database is free")
        .unwrap();
        answer.send(()).unwrap();
        signing_in.await.unwrap();
        quit(accounts).await;
    }

    /// Loading waits, too, once `slow` is set.
    #[derive(Default)]
    struct SlowStore {
        store: MemoryStore,
        slow: AtomicBool,
    }

    impl CredentialStore for SlowStore {
        fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
            if self.slow.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
            }
            self.store.load(id)
        }

        fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
            self.store.save(id, account)
        }

        fn delete(&self, id: i64) -> Result<(), CredentialError> {
            self.store.delete(id)
        }
    }

    /// The test has one thread, so a read on it would hold up everything else.
    #[tokio::test]
    async fn reading_the_keyring_holds_up_nothing_else() {
        let app = App::new();
        let store = Arc::new(SlowStore::default());
        let accounts = app.start_with(store.clone()).await;
        app.sign_in(&accounts, "1").await;
        let runtime = accounts.get(1).unwrap();
        store.slow.store(true, Ordering::SeqCst);
        for read in 0..3 {
            let (accounts, runtime) = (accounts.clone(), runtime.clone());
            let reading = tokio::spawn(async move {
                match read {
                    0 => drop(accounts.list().await),
                    1 => drop(runtime.session.sync_client().await),
                    _ => drop(accounts.sign_out(1).await),
                }
            });
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!reading.is_finished(), "read {read} held up the test");
            reading.await.unwrap();
        }
        store.slow.store(false, Ordering::SeqCst);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn an_update_pauses_every_account_and_resumes_those_that_were_running() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        accounts.current().unwrap().engine.pause().await.unwrap();
        app.sign_in(&accounts, "2").await;
        let paused = |accounts: &Accounts| -> Vec<bool> {
            accounts
                .runtimes()
                .iter()
                .map(|runtime| runtime.engine.is_paused())
                .collect()
        };

        accounts.prepare_update().await.unwrap();
        assert_eq!(paused(&accounts), [true, true]);
        accounts.abandon_update().await.unwrap();
        assert_eq!(paused(&accounts), [true, false]);

        accounts.prepare_update().await.unwrap();
        quit(accounts).await;
        let accounts = app.start().await;
        assert_eq!(paused(&accounts), [true, false]);
        let second = &accounts.runtimes()[1];
        assert!(!sync_state::get(&second.pool).await.unwrap().paused);
        quit(accounts).await;
    }
}
