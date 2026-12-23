//! The Account's credentials in the OS keyring (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux): service `paperless-ai-desktop`, entry `account`, one JSON value.
//!
//! Only the API Key (Paperless-AI Instance) or API Token (Paperless-ngx Instance) is stored. There is no password field anywhere, so the
//! user's password cannot be written by this module.

use crate::db::accounts::Identity;
use crate::instance::InstanceKind;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Mutex;

pub const SERVICE: &str = "paperless-ai-desktop";
pub const ENTRY: &str = "account";

/// What the client keeps about the signed-in Account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAccount {
    /// The kind of Instance. An entry written by v1 has none and belongs to a Paperless-AI Instance.
    #[serde(default)]
    pub kind: InstanceKind,
    pub instance_url: String,
    /// The API Key of a Paperless-AI Instance or the API Token of a Paperless-ngx Instance,
    /// depending on `kind`. Stored as `api_key`, the name v1 entries already use.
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

/// Where the credentials live. The app uses [`KeyringStore`]; tests use [`MemoryStore`].
pub trait CredentialStore: Send + Sync {
    /// The stored Account, or `None` when nobody is signed in.
    fn load(&self) -> Result<Option<StoredAccount>, CredentialError>;
    /// Replaces the stored Account.
    fn save(&self, account: &StoredAccount) -> Result<(), CredentialError>;
    /// Removes the stored Account. Succeeds when there is none.
    fn delete(&self) -> Result<(), CredentialError>;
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
    fn entry(&self) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service, ENTRY).map_err(keyring_error)
    }
}

fn keyring_error(error: keyring::Error) -> CredentialError {
    // keyring errors describe the platform failure; they never contain the stored value.
    CredentialError::Keyring(error.to_string())
}

impl CredentialStore for KeyringStore {
    fn load(&self) -> Result<Option<StoredAccount>, CredentialError> {
        match self.entry()?.get_password() {
            Ok(json) => decode(&json).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keyring_error(error)),
        }
    }

    fn save(&self, account: &StoredAccount) -> Result<(), CredentialError> {
        self.entry()?
            .set_password(&encode(account))
            .map_err(keyring_error)
    }

    fn delete(&self) -> Result<(), CredentialError> {
        match self.entry()?.delete_password() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keyring_error(error)),
        }
    }
}

/// An in-memory store that keeps the same JSON the keyring would hold.
#[derive(Default)]
pub struct MemoryStore {
    json: Mutex<Option<String>>,
}

impl MemoryStore {
    /// A store holding `json` as if the keyring entry contained it.
    pub fn with_raw(json: &str) -> Self {
        MemoryStore {
            json: Mutex::new(Some(json.to_owned())),
        }
    }

    /// The JSON currently stored.
    pub fn raw(&self) -> Option<String> {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.json
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl CredentialStore for MemoryStore {
    fn load(&self) -> Result<Option<StoredAccount>, CredentialError> {
        self.lock().as_deref().map(decode).transpose()
    }

    fn save(&self, account: &StoredAccount) -> Result<(), CredentialError> {
        *self.lock() = Some(encode(account));
        Ok(())
    }

    fn delete(&self) -> Result<(), CredentialError> {
        *self.lock() = None;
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
        assert!(MemoryStore::default().load().unwrap().is_none());
    }

    #[test]
    fn save_load_replace_delete() {
        let store = MemoryStore::default();
        store.save(&account()).unwrap();
        assert_eq!(store.load().unwrap(), Some(account()));

        let other = StoredAccount {
            credential: "pai_other".into(),
            display_name: None,
            ..account()
        };
        store.save(&other).unwrap();
        assert_eq!(store.load().unwrap(), Some(other));

        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
        store.delete().expect("deleting nothing succeeds");
    }

    #[test]
    fn stores_exactly_the_five_fields_and_no_password() {
        let store = MemoryStore::default();
        store.save(&account()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&store.raw().unwrap()).unwrap();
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
        assert!(!store.raw().unwrap().contains("password"));
    }

    #[test]
    fn unreadable_entry_is_corrupt() {
        let store = MemoryStore::with_raw("{not json");
        assert!(matches!(store.load(), Err(CredentialError::Corrupt)));
        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn reads_an_entry_without_display_name() {
        let store = MemoryStore::with_raw(
            r#"{"instance_url":"http://nas:3000","api_key":"k","user_id":"1"}"#,
        );
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded.display_name, None);
        assert_eq!(loaded.instance_url, "http://nas:3000");
    }

    #[test]
    fn a_v1_entry_without_kind_reads_as_paperless_ai() {
        let store = MemoryStore::with_raw(
            r#"{"instance_url":"https://paperless.example","api_key":"pai_secret","user_id":"3","display_name":"Anna"}"#,
        );
        assert_eq!(store.load().unwrap(), Some(account()));
    }

    #[test]
    fn keeps_the_kind_and_the_api_token_of_a_paperless_ngx_account() {
        let store = MemoryStore::default();
        let ngx = StoredAccount {
            kind: InstanceKind::PaperlessNgx,
            credential: "0123456789abcdef".into(),
            ..account()
        };
        store.save(&ngx).unwrap();
        assert!(store.raw().unwrap().contains(r#""kind":"paperlessNgx""#));
        assert_eq!(store.load().unwrap(), Some(ngx));
    }

    #[test]
    fn an_entry_written_before_the_rename_loads_and_is_written_back_unchanged() {
        // The JSON an earlier version wrote for a Paperless-ngx Account.
        let raw = r#"{"kind":"paperlessNgx","instance_url":"https://ngx.example","api_key":"0123456789abcdef","user_id":"3","display_name":"Anna"}"#;
        let loaded = MemoryStore::with_raw(raw).load().unwrap().unwrap();
        assert_eq!(loaded.kind, InstanceKind::PaperlessNgx);
        assert_eq!(loaded.credential, "0123456789abcdef");

        let store = MemoryStore::default();
        store.save(&loaded).unwrap();
        assert_eq!(store.raw().unwrap(), raw);
    }

    #[test]
    fn debug_output_hides_the_credential() {
        let debug = format!("{:?}", account());
        assert!(!debug.contains("pai_secret"), "{debug}");
    }

    #[test]
    fn works_behind_a_trait_object() {
        let store: Box<dyn CredentialStore> = Box::new(MemoryStore::default());
        store.save(&account()).unwrap();
        assert!(store.load().unwrap().is_some());
    }

    /// Talks to the real OS keyring under a separate service name; run with `--ignored`.
    #[test]
    #[ignore = "uses the OS keyring"]
    fn real_keyring_round_trip() {
        let store = KeyringStore {
            service: format!("{SERVICE}-test"),
        };
        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
        store.save(&account()).unwrap();
        assert_eq!(store.load().unwrap(), Some(account()));
        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
    }
}
