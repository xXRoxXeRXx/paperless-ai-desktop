//! The credentials of each Account in the OS keyring (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux): service `paperless-ai-desktop`, one entry `account-<id>` per Account,
//! one JSON value each.
//!
//! Only the API Key (Paperless-AI Instance) or API Token (Paperless-ngx Instance) is stored. There
//! is no password field anywhere, so the user's password cannot be written by this module.

use crate::db::accounts::Identity;
use crate::instance::InstanceKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

pub const SERVICE: &str = "paperless-ai-desktop";

/// The keyring entry of the Account `id`.
fn entry_name(id: i64) -> String {
    format!("account-{id}")
}

/// What the client keeps in the keyring about one signed-in Account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAccount {
    pub kind: InstanceKind,
    pub instance_url: String,
    /// The API Key of a Paperless-AI Instance or the API Token of a Paperless-ngx Instance,
    /// depending on `kind`. Stored as `api_key` for both.
    #[serde(rename = "api_key")]
    pub credential: String,
    /// The Instance's user id, as text.
    pub user_id: String,
    pub display_name: Option<String>,
}

impl StoredAccount {
    /// Which Account the credentials belong to.
    pub fn identity(&self) -> Identity<'_> {
        Identity {
            kind: self.kind,
            instance_url: &self.instance_url,
            user_id: &self.user_id,
        }
    }
}

impl fmt::Debug for StoredAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredAccount")
            .field("kind", &self.kind)
            .field("instance_url", &self.instance_url)
            .field("credential", &"<redacted>")
            .field("user_id", &self.user_id)
            .field("display_name", &self.display_name)
            .finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    #[error("the system keyring is not available: {0}")]
    Keyring(String),
    #[error("the stored credentials cannot be read")]
    Corrupt,
}

/// Where the credentials of every Account live, by Account id. The app uses [`KeyringStore`]; tests use [`MemoryStore`].
pub trait CredentialStore: Send + Sync {
    /// The credentials of the Account `id`, or `None` when it is signed out.
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError>;
    /// Replaces the credentials of the Account `id`.
    fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError>;
    /// Removes the credentials of the Account `id`. Succeeds when there are none.
    fn delete(&self, id: i64) -> Result<(), CredentialError>;
}

/// The credential store as the Accounts share it.
pub type SharedCredentialStore = Arc<dyn CredentialStore>;

/// Runs `work` with the store on a blocking thread: the keyring may wait for the user to unlock it,
/// and nothing else of the app may wait with it.
pub async fn on_keyring<T: Send + 'static>(
    store: &SharedCredentialStore,
    work: impl FnOnce(&dyn CredentialStore) -> T + Send + 'static,
) -> T {
    let store = store.clone();
    tokio::task::spawn_blocking(move || work(store.as_ref()))
        .await
        .expect("the credential store does not panic")
}

fn encode(account: &StoredAccount) -> String {
    serde_json::to_string(account).expect("a StoredAccount serializes")
}

fn decode(json: &str) -> Result<StoredAccount, CredentialError> {
    serde_json::from_str(json).map_err(|_| CredentialError::Corrupt)
}

/// The OS keyring.
pub struct KeyringStore {
    service: String,
}

impl Default for KeyringStore {
    fn default() -> Self {
        KeyringStore {
            service: SERVICE.to_owned(),
        }
    }
}

impl KeyringStore {
    fn entry(&self, id: i64) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service, &entry_name(id)).map_err(keyring_error)
    }
}

fn keyring_error(error: keyring::Error) -> CredentialError {
    // keyring errors describe the platform failure; they never contain the stored value.
    CredentialError::Keyring(error.to_string())
}

impl CredentialStore for KeyringStore {
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
        match self.entry(id)?.get_password() {
            Ok(json) => decode(&json).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(keyring::Error::BadEncoding(_)) => Err(CredentialError::Corrupt),
            Err(error) => Err(keyring_error(error)),
        }
    }

    fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
        self.entry(id)?
            .set_password(&encode(account))
            .map_err(keyring_error)
    }

    fn delete(&self, id: i64) -> Result<(), CredentialError> {
        match self.entry(id)?.delete_password() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keyring_error(error)),
        }
    }
}

/// An in-memory store that keeps the same JSON the keyring would hold, by Account id.
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<i64, String>>,
}

impl MemoryStore {
    /// Stores `json` as if the keyring entry of the Account `id` contained it.
    pub fn set_raw(&self, id: i64, json: &str) {
        self.lock().insert(id, json.to_owned());
    }

    /// The JSON currently stored for the Account `id`.
    pub fn raw(&self, id: i64) -> Option<String> {
        self.lock().get(&id).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, String>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl CredentialStore for MemoryStore {
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
        self.lock().get(&id).map(|json| decode(json)).transpose()
    }

    fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
        self.lock().insert(id, encode(account));
        Ok(())
    }

    fn delete(&self, id: i64) -> Result<(), CredentialError> {
        self.lock().remove(&id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            instance_url: "https://paperless.example".into(),
            credential: "pai_secret".into(),
            user_id: "3".into(),
            display_name: Some("Anna".into()),
        }
    }

    #[test]
    fn empty_store_has_no_account() {
        assert!(MemoryStore::default().load(1).unwrap().is_none());
    }

    #[test]
    fn save_load_replace_delete() {
        let store = MemoryStore::default();
        store.save(1, &account()).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(account()));

        let other = StoredAccount {
            credential: "pai_other".into(),
            display_name: None,
            ..account()
        };
        store.save(1, &other).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(other));

        store.delete(1).unwrap();
        assert!(store.load(1).unwrap().is_none());
        store.delete(1).expect("deleting nothing succeeds");
    }

    #[test]
    fn the_accounts_do_not_share_an_entry() {
        assert_eq!(entry_name(1), "account-1");
        assert_eq!(entry_name(12), "account-12");

        let store = MemoryStore::default();
        let second = StoredAccount {
            credential: "pai_second".into(),
            user_id: "4".into(),
            ..account()
        };
        store.save(1, &account()).unwrap();
        store.save(2, &second).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(account()));

        store.set_raw(1, "{not json");
        assert_eq!(store.load(2).unwrap(), Some(second.clone()));
        store.delete(1).unwrap();
        assert_eq!(store.load(2).unwrap(), Some(second));
    }

    #[test]
    fn stores_exactly_the_five_fields_and_no_password() {
        let store = MemoryStore::default();
        store.save(1, &account()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&store.raw(1).unwrap()).unwrap();
        let mut keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["api_key", "display_name", "instance_url", "kind", "user_id"]
        );
        assert!(!store.raw(1).unwrap().contains("password"));
    }

    #[test]
    fn unreadable_entry_is_corrupt() {
        let store = MemoryStore::default();
        store.set_raw(1, "{not json");
        assert!(matches!(store.load(1), Err(CredentialError::Corrupt)));
        store.delete(1).unwrap();
        assert!(store.load(1).unwrap().is_none());
    }

    #[test]
    fn reads_an_entry_without_display_name() {
        let store = MemoryStore::default();
        store.set_raw(
            1,
            r#"{"kind":"paperlessAi","instance_url":"http://nas:3000","api_key":"k","user_id":"1"}"#,
        );
        let loaded = store.load(1).unwrap().unwrap();
        assert_eq!(loaded.display_name, None);
        assert_eq!(loaded.instance_url, "http://nas:3000");
    }

    #[test]
    fn keeps_the_kind_and_the_api_token_of_a_paperless_ngx_account() {
        let store = MemoryStore::default();
        let ngx = StoredAccount {
            kind: InstanceKind::PaperlessNgx,
            credential: "0123456789abcdef".into(),
            ..account()
        };
        store.save(1, &ngx).unwrap();
        assert!(store.raw(1).unwrap().contains(r#""kind":"paperlessNgx""#));
        assert_eq!(store.load(1).unwrap(), Some(ngx));
    }

    #[test]
    fn debug_output_hides_the_credential() {
        let debug = format!("{:?}", account());
        assert!(!debug.contains("pai_secret"), "{debug}");
    }

    #[test]
    fn works_behind_a_trait_object() {
        let store: Box<dyn CredentialStore> = Box::new(MemoryStore::default());
        store.save(1, &account()).unwrap();
        assert!(store.load(1).unwrap().is_some());
    }

    /// Talks to the real OS keyring under a separate service name; run with `--ignored`.
    #[test]
    #[ignore = "uses the OS keyring"]
    fn real_keyring_round_trip() {
        let store = KeyringStore {
            service: format!("{SERVICE}-test"),
        };
        store.delete(1).unwrap();
        store.delete(2).unwrap();
        assert!(store.load(1).unwrap().is_none());
        store.save(1, &account()).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(account()));
        assert!(store.load(2).unwrap().is_none());
        store.delete(1).unwrap();
        assert!(store.load(1).unwrap().is_none());
    }
}
