//! Instance clients and sign-in session orchestration.
//!
//! Centralizes:
//! - Building clients for the signed-in Account (matching [`InstanceKind`] in one place),
//! - Caching the Paperless-ngx client per Account (without global `static` state),
//! - Refreshing Instance settings at start,
//! - Finishing a sign-in step (refresh settings -> check binding -> delete credentials on unknown
//!   binding -> trigger scan).

use crate::account::{self, AccountSummary, SignInFailure, SignInOutcome};
use crate::binding::{self, AccountStatus};
use crate::credentials::{CredentialError, CredentialStore, StoredAccount};
use crate::instance::ngx::NgxServer;
use crate::instance::{
    HttpInstanceClient, InstanceClient, InstanceKind, NgxInstanceClient, PaperlessAiClient,
};
use crate::instance_settings;
use crate::remote_index::PaperlessAiInstance;
use sqlx::SqlitePool;
use std::future::Future;
use std::sync::{Arc, Mutex};

/// The credential store behind an `Arc`, shared with [`InstanceSession`].
pub type SharedCredentialStore = Arc<dyn CredentialStore>;

type CachedNgx = Option<(String, String, Arc<NgxInstanceClient>)>;

enum ConnectedClient {
    PaperlessAi(Arc<HttpInstanceClient>),
    PaperlessNgx(Arc<NgxInstanceClient>),
}

/// What the sign-in follow-up refreshes before checking the Account binding.
pub enum SignInRefresh<'a> {
    /// Paperless-AI: read `/api/session` from the client that just signed in.
    PaperlessAi(&'a dyn PaperlessAiClient),
    /// Paperless-ngx: store the server info already read during token verification.
    PaperlessNgx(Option<&'a NgxServer>),
}

/// Manages Instance clients (including the cached Paperless-ngx client) and Account/binding
/// queries against the credential store and database. Cheap to clone.
#[derive(Clone)]
pub struct InstanceSession {
    pool: SqlitePool,
    credentials: SharedCredentialStore,
    ngx_cache: Arc<Mutex<CachedNgx>>,
}

impl InstanceSession {
    pub fn new(pool: SqlitePool, credentials: SharedCredentialStore) -> Self {
        Self {
            pool,
            credentials,
            ngx_cache: Arc::new(Mutex::new(None)),
        }
    }

    pub fn credentials(&self) -> &SharedCredentialStore {
        &self.credentials
    }

    /// Whether an Account is stored in the credential store. An unreadable store counts as signed
    /// out.
    pub fn is_signed_in(&self) -> bool {
        matches!(self.credentials.load(), Ok(Some(_)))
    }

    /// The stored Account and whether the local state belongs to it. An unreadable store counts as
    /// signed out.
    pub async fn account_status(&self) -> Result<AccountStatus, sqlx::Error> {
        let Some(stored) = self.credentials.load().ok().flatten() else {
            return Ok(AccountStatus::SignedOut);
        };
        binding::status_for(&self.pool, AccountSummary::from(&stored)).await
    }

    /// The stored Account when the local state is bound to it; `None` when signed out or while the
    /// user has not decided about a different Account.
    pub async fn bound_account(&self) -> Option<StoredAccount> {
        let stored = self.credentials.load().ok()??;
        match binding::status_for(&self.pool, AccountSummary::from(&stored)).await {
            Ok(AccountStatus::SignedIn { .. }) => Some(stored),
            _ => None,
        }
    }

    /// The client the sync engine uses for the bound Account, of either kind of Instance.
    /// A Paperless-AI Instance is wrapped in [`PaperlessAiInstance`], which answers checksum lookups
    /// from the local remote checksum index.
    pub async fn sync_client(&self) -> Option<Arc<dyn InstanceClient>> {
        let stored = self.bound_account().await?;
        match self.build_client(&stored).await? {
            ConnectedClient::PaperlessAi(client) => Some(Arc::new(PaperlessAiInstance::new(
                client,
                self.pool.clone(),
            ))),
            ConnectedClient::PaperlessNgx(client) => Some(client),
        }
    }

    /// A Paperless-AI client for the bound Account. `None` for a Paperless-ngx Account: nothing may
    /// send Paperless-AI requests with its token.
    pub async fn paperless_ai_client(&self) -> Option<Arc<dyn PaperlessAiClient>> {
        let stored = self.bound_account().await?;
        match self.build_client(&stored).await? {
            ConnectedClient::PaperlessAi(client) => Some(client),
            ConnectedClient::PaperlessNgx(_) => None,
        }
    }

    /// The client that revokes the stored credentials at sign-out: only a Paperless-AI Instance can
    /// revoke its API Key. Paperless-ngx has no API to revoke a token, so it is not asked at all.
    pub async fn revoking_client(
        &self,
        stored: &StoredAccount,
    ) -> Option<Arc<dyn PaperlessAiClient>> {
        match self.build_client(stored).await? {
            ConnectedClient::PaperlessAi(client) => Some(client),
            ConnectedClient::PaperlessNgx(_) => None,
        }
    }

    /// Signs out (also to cancel signing in to a different Account): revokes the API Key on a
    /// Paperless-AI Instance when reachable, removes credentials from the store, and clears any
    /// cached Paperless-ngx client. Local state stays.
    pub async fn sign_out(&self) -> Result<(), CredentialError> {
        let client = match self.credentials.load().ok().flatten() {
            Some(stored) => self.revoking_client(&stored).await,
            None => None,
        };
        let result = account::sign_out(client.as_deref(), self.credentials.as_ref()).await;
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
            Some(ConnectedClient::PaperlessNgx(client)) => match client.connect().await {
                Ok(server) => instance_settings::store_ngx(&self.pool, &server).await,
                Err(error) => log::warn!("cannot read the Paperless-ngx version: {error}"),
            },
            None => {}
        }
    }

    /// At start: re-reads what the Instance allows for the stored Account. Returns `true` when the
    /// local state is bound to the stored Account and a full scan should run.
    pub async fn refresh_at_start(&self) -> bool {
        let Ok(Some(stored)) = self.credentials.load() else {
            return false;
        };
        self.refresh_settings(&stored).await;
        matches!(
            binding::status_for(&self.pool, AccountSummary::from(&stored)).await,
            Ok(AccountStatus::SignedIn { .. })
        )
    }

    /// Finishes a sign-in step using this session's pool and credential store.
    pub async fn complete_sign_in<F, Fut>(
        &self,
        outcome: SignInOutcome,
        refresh: SignInRefresh<'_>,
        scan: F,
    ) -> SignInOutcome
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = ()>,
    {
        complete_sign_in(
            &self.pool,
            self.credentials.as_ref(),
            outcome,
            refresh,
            scan,
        )
        .await
    }

    /// The single place where [`InstanceKind`] is matched to construct an Instance client.
    async fn build_client(&self, stored: &StoredAccount) -> Option<ConnectedClient> {
        match stored.kind {
            InstanceKind::PaperlessAi => {
                let client =
                    HttpInstanceClient::new(&stored.instance_url, Some(stored.credential.clone()))
                        .ok()?;
                Some(ConnectedClient::PaperlessAi(Arc::new(client)))
            }
            InstanceKind::PaperlessNgx => {
                let api_version = instance_settings::api_version(&self.pool).await;
                self.cached_ngx_client(stored, api_version)
                    .map(ConnectedClient::PaperlessNgx)
            }
        }
    }

    /// One Paperless-ngx client per Account, kept between runs so the version is negotiated once.
    fn cached_ngx_client(
        &self,
        stored: &StoredAccount,
        api_version: Option<u32>,
    ) -> Option<Arc<NgxInstanceClient>> {
        let mut cached = self
            .ngx_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((url, token, client)) = cached.as_ref() {
            if *url == stored.instance_url && *token == stored.credential {
                return Some(client.clone());
            }
        }
        let mut client = NgxInstanceClient::new(&stored.instance_url, &stored.credential).ok()?;
        if let Some(api_version) = api_version {
            client = client.with_api_version(api_version);
        }
        let client = Arc::new(client);
        *cached = Some((
            stored.instance_url.clone(),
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

/// Finishes a sign-in step: when it succeeded, refreshes Instance settings, checks the Account
/// binding, deletes the saved credentials if the binding cannot be checked, and calls `scan` when
/// the local state belongs to the signed-in Account.
pub async fn complete_sign_in<F, Fut>(
    pool: &SqlitePool,
    credentials: &dyn CredentialStore,
    outcome: SignInOutcome,
    refresh: SignInRefresh<'_>,
    scan: F,
) -> SignInOutcome
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = ()>,
{
    let SignInOutcome::SignedIn { account } = outcome else {
        return outcome;
    };
    match refresh {
        SignInRefresh::PaperlessAi(client) => instance_settings::refresh(pool, client).await,
        SignInRefresh::PaperlessNgx(Some(server)) => {
            instance_settings::store_ngx(pool, server).await
        }
        SignInRefresh::PaperlessNgx(None) => {}
    }
    match binding::status_for(pool, account).await {
        Ok(AccountStatus::AccountChanged { account }) => SignInOutcome::AccountChanged { account },
        Ok(AccountStatus::SignedIn { account }) => {
            scan().await;
            SignInOutcome::SignedIn { account }
        }
        Ok(AccountStatus::SignedOut) | Err(_) => {
            // The state cannot be checked: do not stay signed in with an unknown binding.
            let _ = credentials.delete();
            SignInOutcome::failed(SignInFailure::Other)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Credentials;
    use crate::credentials::MemoryStore;
    use crate::db::{folders, local_files, test_pool};
    use crate::instance::fake::FAKE_PASSWORD;
    use crate::instance::{ArchiveMode, FakeInstance};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn stored(kind: InstanceKind, user_id: &str, token: &str) -> StoredAccount {
        StoredAccount {
            kind,
            instance_url: "https://paperless.example".into(),
            credential: token.into(),
            user_id: user_id.into(),
            display_name: Some("Anna".into()),
        }
    }

    #[tokio::test]
    async fn sign_in_follow_up_refreshes_settings_binds_account_and_triggers_scan() {
        let pool = test_pool().await;
        let store = MemoryStore::default();
        let fake = FakeInstance::builtin().signed_out();

        let outcome = account::sign_in(
            &fake,
            &store,
            "https://paperless.example",
            "My Laptop",
            Credentials::Password {
                username: "anna",
                password: FAKE_PASSWORD,
            },
        )
        .await;

        let scanned = Arc::new(AtomicBool::new(false));
        let flag = scanned.clone();
        let finished = complete_sign_in(
            &pool,
            &store,
            outcome,
            SignInRefresh::PaperlessAi(&fake),
            move || async move {
                flag.store(true, Ordering::SeqCst);
            },
        )
        .await;

        assert!(matches!(finished, SignInOutcome::SignedIn { .. }));
        assert!(
            scanned.load(Ordering::SeqCst),
            "bound sign-in triggers scan"
        );
        let info = instance_settings::info(&pool).await;
        assert_eq!(info.kind, Some(InstanceKind::PaperlessAi));
        assert_eq!(info.archive_mode, Some(ArchiveMode::Builtin));
        assert!(store.load().unwrap().is_some());
    }

    #[tokio::test]
    async fn sign_in_follow_up_with_different_account_returns_account_changed_without_scanning() {
        let pool = test_pool().await;
        let store = MemoryStore::default();
        let fake = FakeInstance::builtin().signed_out();

        // Bind the database to a previous account first.
        let previous = AccountSummary {
            kind: InstanceKind::PaperlessAi,
            instance_url: "https://other.example".into(),
            user_id: "99".into(),
            display_name: "Other".into(),
        };
        binding::check_binding(&pool, &previous).await.unwrap();

        let outcome = account::sign_in(
            &fake,
            &store,
            "https://paperless.example",
            "My Laptop",
            Credentials::Password {
                username: "anna",
                password: FAKE_PASSWORD,
            },
        )
        .await;

        let scanned = Arc::new(AtomicBool::new(false));
        let flag = scanned.clone();
        let finished = complete_sign_in(
            &pool,
            &store,
            outcome,
            SignInRefresh::PaperlessAi(&fake),
            move || async move {
                flag.store(true, Ordering::SeqCst);
            },
        )
        .await;

        assert!(matches!(finished, SignInOutcome::AccountChanged { .. }));
        assert!(
            !scanned.load(Ordering::SeqCst),
            "must not scan before the user decides about the different account"
        );
        assert!(
            store.load().unwrap().is_some(),
            "credentials stay until the user resets or signs out"
        );
    }

    #[tokio::test]
    async fn sign_in_follow_up_deletes_credentials_when_binding_cannot_be_checked() {
        let pool = test_pool().await;
        let store = MemoryStore::default();
        let fake = FakeInstance::builtin().signed_out();

        let outcome = account::sign_in(
            &fake,
            &store,
            "https://paperless.example",
            "My Laptop",
            Credentials::Password {
                username: "anna",
                password: FAKE_PASSWORD,
            },
        )
        .await;
        assert!(store.load().unwrap().is_some());

        // Close the pool so `binding::status_for` fails.
        pool.close().await;

        let scanned = Arc::new(AtomicBool::new(false));
        let flag = scanned.clone();
        let finished = complete_sign_in(
            &pool,
            &store,
            outcome,
            SignInRefresh::PaperlessAi(&fake),
            move || async move {
                flag.store(true, Ordering::SeqCst);
            },
        )
        .await;

        assert_eq!(finished, SignInOutcome::failed(SignInFailure::Other));
        assert!(
            store.load().unwrap().is_none(),
            "credentials must be deleted when binding cannot be checked"
        );
        assert!(!scanned.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn sign_in_follow_up_passes_through_non_signed_in_outcomes() {
        let pool = test_pool().await;
        let store = MemoryStore::default();
        let fake = FakeInstance::builtin();
        let failed = SignInOutcome::failed(SignInFailure::WrongCredentials);

        let scanned = Arc::new(AtomicBool::new(false));
        let flag = scanned.clone();
        let finished = complete_sign_in(
            &pool,
            &store,
            failed.clone(),
            SignInRefresh::PaperlessAi(&fake),
            move || async move {
                flag.store(true, Ordering::SeqCst);
            },
        )
        .await;

        assert_eq!(finished, failed);
        assert!(!scanned.load(Ordering::SeqCst));
        assert_eq!(instance_settings::kind(&pool).await, None);
    }

    #[tokio::test]
    async fn sign_in_follow_up_stores_ngx_server_info_and_triggers_scan() {
        let pool = test_pool().await;
        let store = MemoryStore::default();
        let account = AccountSummary {
            kind: InstanceKind::PaperlessNgx,
            instance_url: "https://ngx.example".into(),
            user_id: "7".into(),
            display_name: "Anna".into(),
        };
        let server = NgxServer {
            api_version: 9,
            server_api_version: 9,
            version: Some("2.16.3".into()),
        };

        let scanned = Arc::new(AtomicBool::new(false));
        let flag = scanned.clone();
        let finished = complete_sign_in(
            &pool,
            &store,
            SignInOutcome::SignedIn {
                account: account.clone(),
            },
            SignInRefresh::PaperlessNgx(Some(&server)),
            move || async move {
                flag.store(true, Ordering::SeqCst);
            },
        )
        .await;

        assert_eq!(finished, SignInOutcome::SignedIn { account });
        assert!(scanned.load(Ordering::SeqCst));
        let info = instance_settings::info(&pool).await;
        assert_eq!(info.kind, Some(InstanceKind::PaperlessNgx));
        assert_eq!(info.version.as_deref(), Some("2.16.3"));
        assert_eq!(info.archive_mode, None);
        assert_eq!(instance_settings::api_version(&pool).await, Some(9));
    }

    #[tokio::test]
    async fn revoking_client_only_exists_for_paperless_ai() {
        let pool = test_pool().await;
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let session = InstanceSession::new(pool, store);

        assert!(
            session
                .revoking_client(&stored(InstanceKind::PaperlessAi, "3", "secret"))
                .await
                .is_some(),
            "Paperless-AI revokes its API Key on sign-out"
        );
        assert!(
            session
                .revoking_client(&stored(InstanceKind::PaperlessNgx, "3", "secret"))
                .await
                .is_none(),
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
            .save(&stored(InstanceKind::PaperlessNgx, "3", "secret"))
            .unwrap();
        let session = InstanceSession::new(pool.clone(), store.clone());

        session.sign_out().await.unwrap();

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

    #[tokio::test]
    async fn ngx_client_cache_is_scoped_to_session_and_invalidated_on_account_change_or_sign_out() {
        let pool = test_pool().await;
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let session = InstanceSession::new(pool.clone(), store.clone());

        // Signed out -> no clients.
        assert!(session.sync_client().await.is_none());
        assert!(session.paperless_ai_client().await.is_none());

        // Signed in to Paperless-ngx -> sync_client cached, paperless_ai_client is None.
        let ngx_one = stored(InstanceKind::PaperlessNgx, "1", "tok-1");
        store.save(&ngx_one).unwrap();
        let first = session.sync_client().await.expect("ngx sync client");
        let second = session.sync_client().await.expect("cached ngx client");
        assert!(
            Arc::ptr_eq(&first, &second),
            "same account reuses cached Paperless-ngx client"
        );
        assert!(
            session.paperless_ai_client().await.is_none(),
            "Paperless-ngx never builds a PaperlessAiClient"
        );

        // Token change invalidates the cache.
        let ngx_two = stored(InstanceKind::PaperlessNgx, "1", "tok-2");
        store.save(&ngx_two).unwrap();
        let third = session.sync_client().await.expect("new ngx sync client");
        assert!(!Arc::ptr_eq(&first, &third));

        // Sign-out clears the cache.
        session.sign_out().await.unwrap();
        store.save(&ngx_two).unwrap();
        let fourth = session.sync_client().await.expect("rebuilt after sign-out");
        assert!(!Arc::ptr_eq(&third, &fourth));
    }

    #[tokio::test]
    async fn bound_paperless_ai_account_provides_both_clients() {
        let pool = test_pool().await;
        let store: SharedCredentialStore = Arc::new(MemoryStore::default());
        let session = InstanceSession::new(pool, store.clone());

        store
            .save(&stored(InstanceKind::PaperlessAi, "1", "key-1"))
            .unwrap();
        assert!(session.sync_client().await.is_some());
        assert!(session.paperless_ai_client().await.is_some());
    }
}
