//! Instance clients and sign-in session orchestration.
//!
//! Centralizes:
//! - Building clients for one Account (matching [`InstanceKind`] in one place),
//! - Caching the Account's Paperless-ngx client (without global `static` state),
//! - Refreshing Instance settings at start and after a sign-in.

use crate::account;
pub use crate::credentials::SharedCredentialStore;
use crate::credentials::{on_keyring, CredentialError, StoredAccount};
use crate::db::accounts::Account;
use crate::instance::ngx::NgxServer;
use crate::instance::{
    ConnectionSettings, HttpInstanceClient, InstanceClient, InstanceKind, NgxInstanceClient,
    PaperlessAiClient, PaperlessNgxClient,
};
use crate::instance_settings;
use crate::remote_index::{PaperlessAiInstance, PaperlessNgxInstance};
use sqlx::SqlitePool;
use std::sync::{Arc, Mutex};

/// Builds the client that talks to an Instance with stored credentials: the seam that lets whole
/// Accounts run against `FakeInstance`s in tests. `None` when the address or the credential cannot be
/// used.
pub trait InstanceConnector: Send + Sync {
    fn paperless_ai(&self, stored: &StoredAccount) -> Option<Arc<dyn PaperlessAiClient>>;

    /// `api_version` is the one agreed on earlier, if any.
    fn paperless_ngx(
        &self,
        stored: &StoredAccount,
        api_version: Option<u32>,
    ) -> Option<Arc<dyn PaperlessNgxClient>>;
}

/// The connector of the app: HTTP.
pub struct HttpConnector;

impl InstanceConnector for HttpConnector {
    fn paperless_ai(&self, stored: &StoredAccount) -> Option<Arc<dyn PaperlessAiClient>> {
        Some(Arc::new(paperless_ai_http_client(stored)?))
    }

    fn paperless_ngx(
        &self,
        stored: &StoredAccount,
        api_version: Option<u32>,
    ) -> Option<Arc<dyn PaperlessNgxClient>> {
        let mut client = NgxInstanceClient::new(&stored.connection, &stored.credential).ok()?;
        if let Some(api_version) = api_version {
            client = client.with_api_version(api_version);
        }
        Some(Arc::new(client))
    }
}

type CachedNgx = Option<(ConnectionSettings, String, Arc<PaperlessNgxInstance>)>;

enum ConnectedClient {
    PaperlessAi(Arc<dyn PaperlessAiClient>),
    PaperlessNgx(Arc<PaperlessNgxInstance>),
}

/// What a sign-in learned about the Instance, stored for the Account ([`InstanceSession::refresh_after_sign_in`]).
pub enum SignInRefresh<'a> {
    /// Paperless-AI: read `/api/session` from the client that just signed in.
    PaperlessAi {
        client: &'a dyn PaperlessAiClient,
        /// The Instance issued the API Key for this sign-in, so the app may revoke it when the
        /// sign-in cannot be completed. `false` for a key the user pasted.
        issued_key: bool,
    },
    /// Paperless-ngx: store the server info already read during token verification.
    PaperlessNgx(&'a NgxServer),
}

/// Manages the Instance clients of one Account (including the cached Paperless-ngx client) on top of
/// the credential store and the Account's database. Cheap to clone.
#[derive(Clone)]
pub struct InstanceSession {
    account: Arc<Account>,
    pool: SqlitePool,
    credentials: SharedCredentialStore,
    connector: Arc<dyn InstanceConnector>,
    ngx_cache: Arc<Mutex<CachedNgx>>,
}

impl InstanceSession {
    /// The session of `account`; `pool` is that Account's database.
    pub fn new(
        account: Account,
        pool: SqlitePool,
        credentials: SharedCredentialStore,
        connector: Arc<dyn InstanceConnector>,
    ) -> Self {
        Self {
            account: Arc::new(account),
            pool,
            credentials,
            connector,
            ngx_cache: Arc::new(Mutex::new(None)),
        }
    }

    /// This Account's stored credentials; `None` while it is signed out. An entry that cannot be
    /// read counts as signed out.
    pub async fn stored_account(&self) -> Option<StoredAccount> {
        self.read_account().await.ok().flatten()
    }

    /// [`Self::stored_account`], or why the credentials cannot be read.
    pub async fn read_account(&self) -> Result<Option<StoredAccount>, CredentialError> {
        stored_account(&self.credentials, &self.account).await
    }

    /// The client the sync engine uses for this Account, of either kind of Instance.
    /// Its checksum lookups are answered from the local remote checksum index: always for a
    /// Paperless-AI Instance ([`PaperlessAiInstance`]), while many files are looked up for a
    /// Paperless-ngx Instance ([`PaperlessNgxInstance`]).
    pub async fn sync_client(&self) -> Option<Arc<dyn InstanceClient>> {
        self.sync_client_for(&self.stored_account().await?).await
    }

    /// [`Self::sync_client`] for credentials that were just read.
    pub async fn sync_client_for(&self, stored: &StoredAccount) -> Option<Arc<dyn InstanceClient>> {
        match self.build_client(stored).await? {
            ConnectedClient::PaperlessAi(client) => Some(Arc::new(PaperlessAiInstance::new(
                client,
                self.pool.clone(),
            ))),
            ConnectedClient::PaperlessNgx(client) => Some(client),
        }
    }

    /// A Paperless-AI client for this Account. `None` for a Paperless-ngx Account: nothing may
    /// send Paperless-AI requests with its token.
    pub async fn paperless_ai_client(&self) -> Option<Arc<dyn PaperlessAiClient>> {
        let stored = self.stored_account().await?;
        match self.build_client(&stored).await? {
            ConnectedClient::PaperlessAi(client) => Some(client),
            ConnectedClient::PaperlessNgx(_) => None,
        }
    }

    /// Signs this Account out (see [`sign_out`]) and drops its cached Paperless-ngx client.
    pub async fn sign_out(&self, revoke: bool) -> Result<(), CredentialError> {
        let result = sign_out(&self.credentials, self.account.id, revoke).await;
        self.clear_ngx_cache();
        result
    }

    /// Re-reads what the Instance allows for `stored` (archive mode, version, Office files / API
    /// version). Offline, the values from the last run stay.
    pub async fn refresh_settings(&self, stored: &StoredAccount) {
        match self.build_client(stored).await {
            Some(ConnectedClient::PaperlessAi(client)) => {
                instance_settings::refresh(&self.pool, client.as_ref()).await;
            }
            Some(ConnectedClient::PaperlessNgx(client)) => match client.api().connect().await {
                Ok(server) => instance_settings::store_ngx(&self.pool, &server).await,
                Err(error) => log::warn!("cannot read the Paperless-ngx version: {error}"),
            },
            None => {}
        }
    }

    /// At start: re-reads what the Instance allows. Returns whether the Account is signed in, so a
    /// full scan should run.
    pub async fn refresh_at_start(&self) -> bool {
        let Some(stored) = self.stored_account().await else {
            return false;
        };
        self.refresh_settings(&stored).await;
        true
    }

    /// After a sign-in: stores what the Instance allows.
    pub async fn refresh_after_sign_in(&self, refresh: SignInRefresh<'_>) {
        match refresh {
            SignInRefresh::PaperlessAi { client, .. } => {
                instance_settings::refresh(&self.pool, client).await
            }
            SignInRefresh::PaperlessNgx(server) => {
                instance_settings::store_ngx(&self.pool, server).await
            }
        }
    }

    /// The single place where [`InstanceKind`] is matched to construct an Instance client.
    async fn build_client(&self, stored: &StoredAccount) -> Option<ConnectedClient> {
        match stored.kind {
            InstanceKind::PaperlessAi => self
                .connector
                .paperless_ai(stored)
                .map(ConnectedClient::PaperlessAi),
            InstanceKind::PaperlessNgx => {
                let api_version = instance_settings::api_version(&self.pool).await;
                self.cached_ngx_client(stored, api_version)
                    .map(ConnectedClient::PaperlessNgx)
            }
        }
    }

    /// One Paperless-ngx client per Account, kept between runs so the version is negotiated once and
    /// the age of the remote checksum index is known.
    fn cached_ngx_client(
        &self,
        stored: &StoredAccount,
        api_version: Option<u32>,
    ) -> Option<Arc<PaperlessNgxInstance>> {
        let mut cached = self
            .ngx_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((connection, token, client)) = cached.as_ref() {
            if *connection == stored.connection && *token == stored.credential {
                return Some(client.clone());
            }
        }
        let client = Arc::new(PaperlessNgxInstance::new(
            self.connector.paperless_ngx(stored, api_version)?,
            self.pool.clone(),
        ));
        *cached = Some((
            stored.connection.clone(),
            stored.credential.clone(),
            client.clone(),
        ));
        Some(client)
    }

    fn clear_ngx_cache(&self) {
        let mut cached = self
            .ngx_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *cached = None;
    }
}

/// The credentials `store` holds for `account`. An entry left over from another Account that had the
/// same id (`app.db` was deleted) does not count, so nothing of `account` can be sent with it.
pub async fn stored_account(
    store: &SharedCredentialStore,
    account: &Account,
) -> Result<Option<StoredAccount>, CredentialError> {
    let id = account.id;
    let stored = on_keyring(store, move |store| store.load(id)).await?;
    Ok(stored.filter(|stored| stored.identity() == account.identity()))
}

/// Signs the Account `id` out: revokes the API Key on a Paperless-AI Instance when reachable, unless
/// `revoke` is off because another Account uses it, and removes the credentials from the store.
/// Local state stays.
pub async fn sign_out(
    credentials: &SharedCredentialStore,
    id: i64,
    revoke: bool,
) -> Result<(), CredentialError> {
    let client = on_keyring(credentials, move |store| store.load(id))
        .await
        .ok()
        .flatten()
        .filter(|_| revoke)
        .and_then(|stored| revoking_client(&stored));
    let client = client
        .as_ref()
        .map(|client| client as &dyn PaperlessAiClient);
    account::sign_out(client, credentials, id).await
}

/// Revokes credentials that are no longer stored, best effort. Does nothing for a Paperless-ngx
/// Instance.
pub async fn revoke(stored: &StoredAccount) {
    if let Some(client) = revoking_client(stored) {
        account::revoke(&client).await;
    }
}

/// The client that revokes the stored credentials at sign-out: only a Paperless-AI Instance can
/// revoke its API Key. Paperless-ngx has no API to revoke a token, so it is not asked at all.
fn revoking_client(stored: &StoredAccount) -> Option<HttpInstanceClient> {
    match stored.kind {
        InstanceKind::PaperlessAi => paperless_ai_http_client(stored),
        InstanceKind::PaperlessNgx => None,
    }
}

fn paperless_ai_http_client(stored: &StoredAccount) -> Option<HttpInstanceClient> {
    HttpInstanceClient::new(&stored.connection, Some(stored.credential.clone())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::MemoryStore;
    use crate::db::{folders, local_files, test_pool};
    use crate::instance::{ArchiveMode, FakeInstance};

    const URL: &str = "https://paperless.example";

    fn stored(kind: InstanceKind, user_id: &str, token: &str) -> StoredAccount {
        StoredAccount {
            kind,
            connection: URL.into(),
            credential: token.into(),
            user_id: user_id.into(),
            display_name: Some("Anna".into()),
        }
    }

    fn account(kind: InstanceKind, user_id: &str) -> Account {
        Account {
            id: 1,
            kind,
            instance_url: URL.into(),
            user_id: user_id.into(),
            display_name: "Anna".into(),
            name: "Anna".into(),
            added_at: 1,
        }
    }

    fn http_session(
        account: Account,
        pool: SqlitePool,
        store: SharedCredentialStore,
    ) -> InstanceSession {
        InstanceSession::new(account, pool, store, Arc::new(HttpConnector))
    }

    #[tokio::test]
    async fn credentials_of_another_account_give_no_client() {
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let session = http_session(
            account(InstanceKind::PaperlessAi, "1"),
            test_pool().await,
            store.clone(),
        );
        assert!(session.sync_client().await.is_none(), "signed out");

        let mine = stored(InstanceKind::PaperlessAi, "1", "key-1");
        for other in [
            stored(InstanceKind::PaperlessAi, "2", "key-2"),
            stored(InstanceKind::PaperlessNgx, "1", "tok-1"),
            StoredAccount {
                connection: "https://other.example".into(),
                ..mine.clone()
            },
        ] {
            store.save(1, &other).unwrap();
            assert!(session.stored_account().await.is_none());
            assert!(session.sync_client().await.is_none());
            assert!(session.paperless_ai_client().await.is_none());
            assert!(!session.refresh_at_start().await);
        }

        store.save(1, &mine).unwrap();
        assert!(session.sync_client().await.is_some());
        assert!(session.paperless_ai_client().await.is_some());
    }

    #[tokio::test]
    async fn a_sign_in_stores_what_the_instance_allows() {
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let pool = test_pool().await;
        let session = http_session(
            account(InstanceKind::PaperlessAi, "1"),
            pool.clone(),
            store.clone(),
        );
        session
            .refresh_after_sign_in(SignInRefresh::PaperlessAi {
                client: &FakeInstance::builtin(),
                issued_key: true,
            })
            .await;
        let info = instance_settings::info(&pool).await;
        assert_eq!(info.kind, Some(InstanceKind::PaperlessAi));
        assert_eq!(info.archive_mode, Some(ArchiveMode::Builtin));

        let pool = test_pool().await;
        let session = http_session(
            account(InstanceKind::PaperlessNgx, "7"),
            pool.clone(),
            store,
        );
        let server = NgxServer {
            api_version: 9,
            server_api_version: 9,
            version: Some("2.16.3".into()),
        };
        session
            .refresh_after_sign_in(SignInRefresh::PaperlessNgx(&server))
            .await;
        let info = instance_settings::info(&pool).await;
        assert_eq!(info.kind, Some(InstanceKind::PaperlessNgx));
        assert_eq!(info.version.as_deref(), Some("2.16.3"));
        assert_eq!(info.archive_mode, None);
        assert_eq!(instance_settings::api_version(&pool).await, Some(9));
    }

    #[test]
    fn only_paperless_ai_is_asked_to_revoke() {
        assert!(revoking_client(&stored(InstanceKind::PaperlessAi, "3", "secret")).is_some());
        assert!(
            revoking_client(&stored(InstanceKind::PaperlessNgx, "3", "secret")).is_none(),
            "no request may go to Paperless-ngx at sign-out"
        );
    }

    #[tokio::test]
    async fn signing_out_of_paperless_ngx_keeps_the_local_state() {
        let pool = test_pool().await;
        let folder = folders::add_folder(&pool, "/scans", None).await.unwrap();
        local_files::upsert_discovered(&pool, folder, "a.pdf", 1, 1)
            .await
            .unwrap();
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        store
            .save(1, &stored(InstanceKind::PaperlessNgx, "3", "secret"))
            .unwrap();
        let session = http_session(
            account(InstanceKind::PaperlessNgx, "3"),
            pool.clone(),
            store.clone(),
        );

        session.sign_out(true).await.unwrap();

        assert!(store.load(1).unwrap().is_none());
        assert_eq!(folders::get_folders(&pool).await.unwrap().len(), 1);
        assert_eq!(
            local_files::list_for_folder(&pool, folder)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn the_ngx_client_is_cached_until_the_token_changes_or_the_account_signs_out() {
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let session = http_session(
            account(InstanceKind::PaperlessNgx, "1"),
            test_pool().await,
            store.clone(),
        );

        store
            .save(1, &stored(InstanceKind::PaperlessNgx, "1", "tok-1"))
            .unwrap();
        let first = session.sync_client().await.expect("ngx sync client");
        let second = session.sync_client().await.expect("cached ngx client");
        assert!(Arc::ptr_eq(&first, &second));
        assert!(
            session.paperless_ai_client().await.is_none(),
            "Paperless-ngx never builds a PaperlessAiClient"
        );

        // Token change invalidates the cache.
        let ngx_two = stored(InstanceKind::PaperlessNgx, "1", "tok-2");
        store.save(1, &ngx_two).unwrap();
        let third = session.sync_client().await.expect("new ngx sync client");
        assert!(!Arc::ptr_eq(&first, &third));

        // Sign-out clears the cache.
        session.sign_out(true).await.unwrap();
        store.save(1, &ngx_two).unwrap();
        let fourth = session.sync_client().await.expect("rebuilt after sign-out");
        assert!(!Arc::ptr_eq(&third, &fourth));
    }
}
