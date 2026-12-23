//! The Accounts of the client at run time: each one works on its own database file with its own
//! session, sync engine and folder watching (ADR-0006).
//!
//! The window shows one Account so far: the *current* one, whose credentials are in the keyring.
//! Every other Account is loaded too but signed out, so it sends nothing.

use crate::account::{self, AccountStatus, AccountSummary, SignInFailure, SignInOutcome};
use crate::credentials::{CredentialError, StoredAccount};
use crate::db::{
    self, accounts,
    accounts::{Account, Identity},
    DbError,
};
use crate::hashing::Hasher;
use crate::instance_session::{self, InstanceSession, SharedCredentialStore, SignInRefresh};
use crate::remote_index::RemoteIndex;
use crate::removable::{self, ActiveRemovableVolumes, RemovableVolumeCoordinator};
use crate::scanner;
use crate::sync::progress::{ProgressSink, SyncProgress};
use crate::sync::{self, SyncEngine, SyncStatus};
use crate::update::{self, UpdateError};
use crate::watched_folders::availability::{self, ChangeListener, FolderAvailability};
use crate::watched_folders::cancel::FolderCancellations;
use crate::watched_folders::scan_requests::ScanRequests;
use crate::watcher::{self, FolderWatch, FolderWatcher};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::async_runtime::spawn;

/// Something changed in an Account that the window or the tray may show.
#[derive(Debug, Clone, PartialEq)]
pub enum AccountEvent {
    Status(SyncStatus),
    Progress(SyncProgress),
    /// A Watched Folder became available or unavailable, or moved to another drive letter.
    WatchedFoldersChanged,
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
    /// One limit of parallel hashes for the whole app.
    pub hasher: Hasher,
    pub events: EventSink,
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
}

impl AccountRuntime {
    /// Opens the Account's database and starts its background work, which runs for the life of the
    /// app. Synchronization waits for [`Self::start_sync`] or [`Self::refresh_at_start`].
    async fn start(account: Account, shared: &Shared) -> Result<Self, StartError> {
        let id = account.id;
        let pool = db::open_account(&db::account_database_path(&shared.data_dir, id)).await?;
        // A sync paused only to install an update resumes now; any other pause survives.
        if let Err(error) = update::resume_after_restart(&pool).await {
            log::warn!("Account {id}: resume after update: {error}");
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
            session: InstanceSession::new(account, pool.clone(), shared.credentials.clone()),
            pool,
            engine,
            cancellations: FolderCancellations::default(),
            scans,
            watcher,
            availability: FolderAvailability::default(),
            volumes: ActiveRemovableVolumes::default(),
            remote_index: RemoteIndex::default(),
        };
        spawn(watch_pipeline);
        runtime.spawn_background_work(id, shared);
        Ok(runtime)
    }

    fn spawn_background_work(&self, id: i64, shared: &Shared) {
        // The remote checksum index: refreshed before each full scan (`start_sync`) and every 10
        // minutes while the app runs.
        let session = self.session.clone();
        spawn(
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
        spawn(availability::run(
            self.pool.clone(),
            self.availability.clone(),
            watch.clone(),
            self.scans.clone(),
            on_change.clone(),
        ));
        spawn(removable::run(RemovableVolumeCoordinator::new(
            self.pool.clone(),
            watch,
            self.scans.clone(),
            self.availability.clone(),
            self.volumes.clone(),
            on_change,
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
        let session = self.session.clone();
        spawn(sync::queue_runner::run_service(service, move || {
            let session = session.clone();
            async move { session.sync_client().await }
        }));
        spawn(scanner::run(
            self.pool.clone(),
            self.scans.clone(),
            self.cancellations.clone(),
        ));
    }

    /// At start: re-reads what the Instance allows, then synchronizes if the Account is signed in.
    /// Offline, the values from the last run stay. The queue runner's first run waits for it.
    async fn refresh_at_start(&self) {
        let signed_in = self.session.refresh_at_start().await;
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
        let runtime = self.clone();
        spawn(async move {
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
}

/// Every Account, shared as Tauri state. Cheap to clone.
#[derive(Clone)]
pub struct Accounts {
    shared: Shared,
    entries: Arc<Mutex<Vec<Entry>>>,
    /// The id of the current Account, as last read from the keyring.
    current: Arc<Mutex<Option<i64>>>,
    /// Held while an Account is added, so two sign-ins do not add it twice.
    adding: Arc<tokio::sync::Mutex<()>>,
}

impl Accounts {
    /// Starts every Account of the Account list. One whose database cannot be opened is logged and
    /// kept as unavailable; the others start normally.
    pub async fn load(shared: Shared) -> Result<Self, sqlx::Error> {
        let mut entries = Vec::new();
        for account in accounts::list(&shared.app_pool).await? {
            entries.push(start(account, &shared).await);
        }
        let accounts = Self {
            shared,
            entries: Arc::new(Mutex::new(entries)),
            current: Arc::default(),
            adding: Arc::default(),
        };
        accounts.refresh_current();
        Ok(accounts)
    }

    /// Whether `id` is the Account the window shows.
    pub fn is_current(&self, id: i64) -> bool {
        *lock(&self.current) == Some(id)
    }

    /// The Account the window shows; `None` when nobody is signed in or its database cannot be
    /// opened.
    pub fn current(&self) -> Option<AccountRuntime> {
        self.current_entry()?.runtime
    }

    /// Which Account is signed in, read from the keyring. While the keyring cannot be read, the last
    /// answer stands. The tray has to follow ([`crate::tray::show_current`]).
    pub fn status(&self) -> AccountStatus {
        self.refresh_current();
        self.last_status()
    }

    /// Which Account is signed in, as last read from the keyring.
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

    /// At start, in the background: every signed-in Account asks its Instance what it allows and
    /// begins to synchronize.
    pub fn refresh_at_start(&self) {
        for runtime in self.runtimes() {
            spawn(async move { runtime.refresh_at_start().await });
        }
    }

    /// The stored credentials when they belong to no Account of the Account list (`app.db` was
    /// deleted, or an earlier build wrote them). Read them before a sign-in, which replaces them,
    /// and hand them to [`Self::complete_sign_in`].
    pub fn orphaned_credentials(&self) -> Option<StoredAccount> {
        let stored = self.shared.credentials.load().ok()??;
        self.find(stored.identity()).is_none().then_some(stored)
    }

    /// Finishes a sign-in step: when it succeeded, adds the Account if it is new, stores what the
    /// Instance allows and starts its Synchronization. When the Account cannot be added, the saved
    /// credentials are removed again and an API Key issued for this sign-in is revoked.
    ///
    /// `orphaned` are the credentials the sign-in replaced ([`Self::orphaned_credentials`]). Nobody
    /// could sign out of them any more, so they are revoked in the background.
    pub async fn complete_sign_in(
        &self,
        outcome: SignInOutcome,
        refresh: SignInRefresh<'_>,
        orphaned: Option<StoredAccount>,
    ) -> SignInOutcome {
        let SignInOutcome::SignedIn { account } = outcome else {
            return outcome;
        };
        if let Some(orphaned) = orphaned {
            // The user may have pasted the same key again: then it stays valid.
            let saved = self.shared.credentials.load();
            if matches!(saved, Ok(Some(saved)) if saved.credential != orphaned.credential) {
                spawn(async move { instance_session::revoke(&orphaned).await });
            }
        }
        let runtime = match self.open_for_sign_in(&account).await {
            Ok(runtime) => runtime,
            Err(error) => {
                log::error!("the Account cannot be added: {error}");
                let issued = match refresh {
                    SignInRefresh::PaperlessAi {
                        client,
                        issued_key: true,
                    } => Some(client),
                    _ => None,
                };
                let removed = account::sign_out(issued, self.shared.credentials.as_ref()).await;
                self.credentials_removed(&removed);
                return SignInOutcome::failed(SignInFailure::Other);
            }
        };
        *lock(&self.current) = self.find(account.identity());
        match runtime {
            Some(runtime) => {
                runtime.session.refresh_after_sign_in(refresh).await;
                runtime.start_sync().await;
                SignInOutcome::SignedIn { account }
            }
            None => SignInOutcome::Unavailable { account },
        }
    }

    /// Signs the current Account out: stops its running Synchronization first
    /// ([`SyncEngine::sign_out`]), then revokes the API Key where possible and removes the
    /// credentials. The Account and its local state stay.
    pub async fn sign_out(&self) -> Result<(), CredentialError> {
        let result = match self.current() {
            Some(runtime) => runtime.engine.sign_out(runtime.session.sign_out()).await,
            None => instance_session::sign_out(self.shared.credentials.as_ref()).await,
        };
        self.credentials_removed(&result);
        result
    }

    /// Lets every Account's queue runner look for work now.
    pub fn wake(&self) {
        for runtime in self.runtimes() {
            runtime.engine.wake();
        }
    }

    /// Before an update installs: pauses every Account and waits for running uploads.
    pub async fn prepare_update(&self) -> Result<(), UpdateError> {
        for runtime in self.runtimes() {
            runtime.engine.prepare_update().await?;
        }
        Ok(())
    }

    /// The update did not install: resumes every Account [`Self::prepare_update`] paused.
    pub async fn abandon_update(&self) -> Result<(), UpdateError> {
        let mut result = Ok(());
        for runtime in self.runtimes() {
            if let Err(error) = runtime.engine.abandon_update().await {
                result = Err(error);
            }
        }
        result
    }

    /// The Account of a sign-in: the existing one, or a new entry in the Account list with an empty
    /// database. `None` when its database cannot be opened.
    async fn open_for_sign_in(
        &self,
        summary: &AccountSummary,
    ) -> Result<Option<AccountRuntime>, DbError> {
        let _adding = self.adding.lock().await;
        let known = lock(&self.entries)
            .iter()
            .find(|entry| entry.account.identity() == summary.identity())
            .cloned();
        let entry = match known {
            Some(mut entry) => {
                if entry.account.display_name != summary.display_name {
                    accounts::set_display_name(
                        &self.shared.app_pool,
                        entry.account.id,
                        &summary.display_name,
                    )
                    .await?;
                    entry.account.display_name = summary.display_name.clone();
                }
                if entry.runtime.is_none() {
                    entry = start(entry.account, &self.shared).await;
                }
                entry
            }
            None => start(self.insert(summary).await?, &self.shared).await,
        };
        let mut entries = lock(&self.entries);
        match entries
            .iter_mut()
            .find(|other| other.account.id == entry.account.id)
        {
            Some(other) => *other = entry.clone(),
            None => entries.push(entry.clone()),
        }
        Ok(entry.runtime)
    }

    /// Adds the Account to the Account list. A database file that already has its id belongs to a
    /// lost Account list (`app.db` was deleted): it is removed, because the state of one Account must
    /// never become another's.
    async fn insert(&self, summary: &AccountSummary) -> Result<Account, DbError> {
        let mut tx = self.shared.app_pool.begin().await?;
        let account = accounts::insert(&mut tx, summary.identity(), &summary.display_name).await?;
        db::delete_files(&db::account_database_path(
            &self.shared.data_dir,
            account.id,
        ))?;
        tx.commit().await?;
        log::info!("Account {} added", account.id);
        Ok(account)
    }

    /// Reads from the keyring which Account is current. A keyring that is not available says
    /// nothing about it, so the current Account stays.
    fn refresh_current(&self) {
        let id = match self.shared.credentials.load() {
            Ok(stored) => stored.and_then(|stored| self.find(stored.identity())),
            Err(CredentialError::Corrupt) => None,
            Err(error @ CredentialError::Keyring(_)) => {
                log::warn!("cannot read which Account is signed in: {error}");
                return;
            }
        };
        *lock(&self.current) = id;
    }

    /// After removing the credentials: nobody is signed in, unless that failed.
    fn credentials_removed(&self, result: &Result<(), CredentialError>) {
        match result {
            Ok(()) => *lock(&self.current) = None,
            Err(_) => self.refresh_current(),
        }
    }

    /// The id of the Account `identity`, if it is in the Account list.
    fn find(&self, identity: Identity<'_>) -> Option<i64> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.account.identity() == identity)
            .map(|entry| entry.account.id)
    }

    fn current_entry(&self) -> Option<Entry> {
        let id = (*lock(&self.current))?;
        lock(&self.entries)
            .iter()
            .find(|entry| entry.account.id == id)
            .cloned()
    }

    fn runtimes(&self) -> Vec<AccountRuntime> {
        lock(&self.entries)
            .iter()
            .filter_map(|entry| entry.runtime.clone())
            .collect()
    }
}

async fn start(account: Account, shared: &Shared) -> Entry {
    let runtime = match AccountRuntime::start(account.clone(), shared).await {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            log::error!("Account {} cannot be opened: {error}", account.id);
            None
        }
    };
    Entry { account, runtime }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Credentials;
    use crate::credentials::{CredentialStore, MemoryStore, StoredAccount};
    use crate::db::{folders, sync_state};
    use crate::instance::fake::CallKind;
    use crate::instance::fake::FAKE_PASSWORD;
    use crate::instance::{FakeInstance, InstanceKind};
    use crate::instance_settings;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Nothing listens there, so the background work never reaches an Instance.
    const URL: &str = "http://127.0.0.1:9";

    fn summary(user_id: &str) -> AccountSummary {
        AccountSummary {
            kind: InstanceKind::PaperlessAi,
            instance_url: URL.into(),
            user_id: user_id.into(),
            display_name: format!("User {user_id}"),
        }
    }

    fn credentials(user_id: &str) -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            instance_url: URL.into(),
            credential: format!("pai_{user_id}"),
            user_id: user_id.into(),
            display_name: Some(format!("User {user_id}")),
        }
    }

    fn signed_in_with(client: &FakeInstance, issued_key: bool) -> SignInRefresh<'_> {
        SignInRefresh::PaperlessAi { client, issued_key }
    }

    /// A store whose keyring can be made unavailable.
    #[derive(Default)]
    struct LockableStore {
        store: MemoryStore,
        locked: AtomicBool,
    }

    impl CredentialStore for LockableStore {
        fn load(&self) -> Result<Option<StoredAccount>, CredentialError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(CredentialError::Keyring("locked".into()));
            }
            self.store.load()
        }

        fn save(&self, account: &StoredAccount) -> Result<(), CredentialError> {
            self.store.save(account)
        }

        fn delete(&self) -> Result<(), CredentialError> {
            self.store.delete()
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
            Accounts::load(Shared {
                data_dir: self.path().to_owned(),
                app_pool: db::open_app(&db::app_database_path(self.path()))
                    .await
                    .unwrap(),
                credentials,
                hasher: Hasher::default(),
                events: Arc::new(|_, _| {}),
            })
            .await
            .unwrap()
        }

        /// Signs in as `user_id`, as if the Instance had just accepted it.
        async fn sign_in(&self, accounts: &Accounts, user_id: &str) -> SignInOutcome {
            self.store.save(&credentials(user_id)).unwrap();
            let outcome = SignInOutcome::SignedIn {
                account: summary(user_id),
            };
            accounts
                .complete_sign_in(
                    outcome,
                    signed_in_with(&FakeInstance::builtin(), true),
                    None,
                )
                .await
        }
    }

    /// Ends an app run: its pools let go of the files.
    async fn quit(accounts: Accounts) {
        for runtime in accounts.runtimes() {
            runtime.pool.close().await;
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
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
        assert!(accounts.current().is_none());

        let fake = FakeInstance::builtin().signed_out();
        let outcome = account::sign_in(
            &fake,
            app.store.as_ref(),
            URL,
            "My Laptop",
            Credentials::Password {
                username: "anna",
                password: FAKE_PASSWORD,
            },
        )
        .await;
        let outcome = accounts
            .complete_sign_in(outcome, signed_in_with(&fake, true), None)
            .await;

        let SignInOutcome::SignedIn { account } = outcome else {
            panic!("signed in, not {outcome:?}");
        };
        assert_eq!(accounts.status(), AccountStatus::SignedIn { account });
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
        accounts.sign_out().await.unwrap();
        assert_eq!(accounts.status(), AccountStatus::SignedOut);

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
        assert!(accounts.is_current(2), "the keyring still holds the second");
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
    async fn an_account_database_that_cannot_be_opened_leaves_the_others_running() {
        let app = App::new();
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        app.sign_in(&accounts, "2").await;
        quit(accounts).await;
        let broken = db::account_database_path(app.path(), 2);
        db::delete_files(&broken).unwrap();
        std::fs::write(&broken, vec![b'x'; 8192]).unwrap();

        let accounts = app.start().await;
        assert_eq!(
            accounts.status(),
            AccountStatus::Unavailable {
                account: summary("2")
            }
        );
        assert!(accounts.current().is_none());
        assert_eq!(accounts.runtimes().len(), 1);
        assert_eq!(
            app.sign_in(&accounts, "2").await,
            SignInOutcome::Unavailable {
                account: summary("2")
            },
            "still broken"
        );

        accounts.sign_out().await.unwrap();
        assert!(app.store.load().unwrap().is_none());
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

        let accounts = app.start().await;
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
        app.sign_in(&accounts, "2").await;
        let runtime = accounts.current().unwrap();
        assert!(folders::get_folders(&runtime.pool)
            .await
            .unwrap()
            .is_empty());
        quit(accounts).await;
    }

    #[tokio::test]
    async fn credentials_without_an_account_in_the_list_count_as_signed_out() {
        let app = App::new();
        app.store.save(&credentials("1")).unwrap();
        let accounts = app.start().await;
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
        assert!(accounts.runtimes().is_empty());
    }

    #[tokio::test]
    async fn an_account_that_cannot_be_added_does_not_stay_signed_in() {
        let app = App::new();
        let accounts = app.start().await;
        accounts.shared.app_pool.close().await;
        assert_eq!(
            app.sign_in(&accounts, "1").await,
            SignInOutcome::failed(SignInFailure::Other)
        );
        assert!(app.store.load().unwrap().is_none());
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
    }

    #[tokio::test]
    async fn an_issued_key_is_revoked_when_the_account_cannot_be_added() {
        for (issued_key, revoked) in [(true, 1), (false, 0)] {
            let app = App::new();
            let accounts = app.start().await;
            accounts.shared.app_pool.close().await;
            app.store.save(&credentials("1")).unwrap();
            let fake = FakeInstance::builtin();
            let outcome = SignInOutcome::SignedIn {
                account: summary("1"),
            };
            let outcome = accounts
                .complete_sign_in(outcome, signed_in_with(&fake, issued_key), None)
                .await;
            assert_eq!(outcome, SignInOutcome::failed(SignInFailure::Other));
            assert_eq!(fake.call_count(CallKind::SignOut), revoked);
            assert!(app.store.load().unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn an_unavailable_keyring_does_not_change_the_current_account() {
        let app = App::new();
        let store = Arc::new(LockableStore::default());
        let accounts = app.start().await;
        app.sign_in(&accounts, "1").await;
        quit(accounts).await;
        store.save(&credentials("1")).unwrap();

        store.locked.store(true, Ordering::SeqCst);
        let accounts = app.start_with(store.clone()).await;
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
        store.locked.store(false, Ordering::SeqCst);
        let signed_in = AccountStatus::SignedIn {
            account: summary("1"),
        };
        assert_eq!(accounts.status(), signed_in);
        store.locked.store(true, Ordering::SeqCst);
        assert_eq!(accounts.status(), signed_in, "the last answer stands");
        assert!(accounts.is_current(1));
        accounts.sign_out().await.unwrap();
        assert_eq!(accounts.status(), AccountStatus::SignedOut);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn a_sign_in_revokes_the_orphaned_key_it_replaces() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/auth/token"))
            .and(header("x-api-key", "pai_old"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let app = App::new();
        let old = StoredAccount {
            instance_url: server.uri(),
            credential: "pai_old".into(),
            ..credentials("9")
        };
        app.store.save(&old).unwrap();
        let accounts = app.start().await;
        assert_eq!(accounts.orphaned_credentials(), Some(old.clone()));

        // The same key pasted again stays valid.
        let fake = FakeInstance::builtin();
        let sign_in = |key: &str, orphaned| {
            app.store
                .save(&StoredAccount {
                    credential: key.into(),
                    ..credentials("1")
                })
                .unwrap();
            let outcome = SignInOutcome::SignedIn {
                account: summary("1"),
            };
            accounts.complete_sign_in(outcome, signed_in_with(&fake, false), orphaned)
        };
        sign_in("pai_old", Some(old.clone())).await;
        assert_eq!(accounts.orphaned_credentials(), None, "it has an Account");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(server.received_requests().await.unwrap().is_empty());

        sign_in("pai_new", Some(old)).await;
        for _ in 0..100 {
            if !server.received_requests().await.unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        quit(accounts).await;
    }

    #[tokio::test]
    async fn outcomes_other_than_signed_in_pass_through() {
        let app = App::new();
        let accounts = app.start().await;
        let failed = SignInOutcome::failed(SignInFailure::WrongCredentials);
        assert_eq!(
            accounts
                .complete_sign_in(
                    failed.clone(),
                    signed_in_with(&FakeInstance::builtin(), true),
                    None,
                )
                .await,
            failed
        );
        assert!(accounts.runtimes().is_empty());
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
        let second = accounts.current().unwrap();
        assert!(!sync_state::get(&second.pool).await.unwrap().paused);
        quit(accounts).await;
    }
}
