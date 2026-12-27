//! The credentials of each Account in the OS keyring (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux): service `paperless-ai-desktop` (in the Microsoft Store package
//! `paperless-ai-desktop-store`, ADR-0013), one entry `account-<id>` per Account,
//! one JSON value each. The secrets of its [`ConnectionSettings`] are in an encrypted file, whose key
//! is in that entry (ADR-0008).
//!
//! Only the API Key (Paperless-AI Instance) or API Token (Paperless-ngx Instance) is stored as the
//! credential. There is no password field anywhere, so the user's password cannot be written by this module.

use crate::db::accounts::Identity;
use crate::instance::{ConnectionSecrets, ConnectionSettings, InstanceKind};
use aws_lc_rs::aead::{Aad, Nonce, RandomizedNonceKey, AES_256_GCM, NONCE_LEN};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const SERVICE: &str = "paperless-ai-desktop";
/// The Account ids of the two copies are unrelated, so they must not share entries.
const STORE_SERVICE: &str = "paperless-ai-desktop-store";

fn service(store: bool) -> &'static str {
    if store {
        STORE_SERVICE
    } else {
        SERVICE
    }
}

/// The keyring entry of the Account `id`.
fn entry_name(id: i64) -> String {
    format!("account-{id}")
}

/// What the client keeps about one signed-in Account.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredAccount {
    pub kind: InstanceKind,
    pub connection: ConnectionSettings,
    /// The API Key of a Paperless-AI Instance or the API Token of a Paperless-ngx Instance,
    /// depending on `kind`.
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
            instance_url: &self.connection.address,
            user_id: &self.user_id,
        }
    }
}

impl fmt::Debug for StoredAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredAccount")
            .field("kind", &self.kind)
            .field("connection", &self.connection)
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
    /// The file with the connection settings cannot be read or written right now.
    #[error("the stored connection settings are not available: {0}")]
    File(String),
    /// Signing in again is the only way out.
    #[error("the stored credentials cannot be read")]
    Corrupt,
}

/// Where the credentials of every Account live, by Account id. The app uses [`KeyringStore`]; tests use [`MemoryStore`].
pub trait CredentialStore: Send + Sync {
    /// The credentials of the Account `id`, or `None` when it is signed out.
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError>;
    /// Only the API Key or API Token of the Account `id`. Also answers it when the rest of the
    /// credentials is lost, where [`Self::load`] fails.
    fn load_credential(&self, id: i64) -> Result<Option<String>, CredentialError> {
        Ok(self.load(id)?.map(|stored| stored.credential))
    }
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

/// The JSON in the keyring entry of an Account.
#[derive(Serialize, Deserialize)]
struct KeyringEntry {
    kind: InstanceKind,
    instance_url: String,
    /// The API Key or API Token.
    api_key: String,
    user_id: String,
    display_name: Option<String>,
    /// Missing when the connection has no secrets, as in entries of version 0.5 and older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connection_file: Option<ConnectionFile>,
}

/// Names the encrypted file of an Account and holds its key, both in hexadecimal.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConnectionFile {
    id: String,
    key: String,
}

fn encode(account: &StoredAccount, connection_file: Option<ConnectionFile>) -> String {
    let entry = KeyringEntry {
        kind: account.kind,
        instance_url: account.connection.address.clone(),
        api_key: account.credential.clone(),
        user_id: account.user_id.clone(),
        display_name: account.display_name.clone(),
        connection_file,
    };
    serde_json::to_string(&entry).expect("a KeyringEntry serializes")
}

fn decode(
    json: &str,
    read_secrets: impl FnOnce(&ConnectionFile) -> Result<ConnectionSecrets, CredentialError>,
) -> Result<StoredAccount, CredentialError> {
    let entry: KeyringEntry = serde_json::from_str(json).map_err(|_| CredentialError::Corrupt)?;
    let secrets = match &entry.connection_file {
        Some(file) => read_secrets(file)?,
        None => ConnectionSecrets::default(),
    };
    Ok(StoredAccount {
        kind: entry.kind,
        connection: ConnectionSettings {
            address: entry.instance_url,
            secrets,
        },
        credential: entry.api_key,
        user_id: entry.user_id,
        display_name: entry.display_name,
    })
}

/// The encrypted files with the secrets of each Account's connection: `<Account id>-<file id>.bin`.
///
/// A file is never changed: every save writes a new one with a new key.
struct ConnectionFiles {
    folder: PathBuf,
}

fn connections_folder(data_dir: &Path) -> PathBuf {
    data_dir.join("connections")
}

/// Deletes the connection files of every Account whose id is not in `known`: a removal or a sign-in
/// that was cut short left them behind, and ids are never used again. Other files stay. What cannot
/// be deleted is logged and tried again at the next start.
pub fn delete_unlisted_connections(data_dir: &Path, known: &[i64]) {
    let files = match std::fs::read_dir(connections_folder(data_dir)) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("cannot look for left over connection settings: {error}");
            return;
        }
    };
    for file in files.flatten() {
        let Some(id) = file.file_name().to_str().and_then(account_id_of) else {
            continue;
        };
        if known.contains(&id) {
            continue;
        }
        match std::fs::remove_file(file.path()) {
            Ok(()) => log::info!("Account {id}: left over connection settings deleted"),
            Err(error) => {
                log::warn!("Account {id}: cannot delete left over connection settings: {error}")
            }
        }
    }
}

/// The Account a file in the folder belongs to; `None` when it is not a file of ours.
fn account_id_of(file_name: &str) -> Option<i64> {
    let (id, file) = file_name.strip_suffix(".bin")?.split_once('-')?;
    from_hex::<8>(file)?;
    id.parse().ok()
}

/// Starts every file and names its format.
const FILE_HEADER: &[u8] = b"PAIDCON1";
const KEY_LEN: usize = 32;

impl ConnectionFiles {
    fn path(&self, id: i64, file: &str) -> PathBuf {
        self.folder.join(format!("{id}-{file}.bin"))
    }

    /// Writes `secrets` to a new file, down to the disk.
    fn write(
        &self,
        id: i64,
        secrets: &ConnectionSecrets,
    ) -> Result<ConnectionFile, CredentialError> {
        let key: [u8; KEY_LEN] = random()?;
        let file = ConnectionFile {
            id: to_hex(&random::<8>()?),
            key: to_hex(&key),
        };
        let mut content = serde_json::to_vec(secrets).expect("ConnectionSecrets serialize");
        let nonce = RandomizedNonceKey::new(&AES_256_GCM, &key)
            .and_then(|key| key.seal_in_place_append_tag(Aad::from(FILE_HEADER), &mut content))
            .map_err(|_| CredentialError::File("encryption failed".into()))?;
        let path = self.path(id, &file.id);
        self.write_new(&path, &[FILE_HEADER, nonce.as_ref(), &content])
            .map_err(|error| {
                let _ = std::fs::remove_file(&path);
                CredentialError::File(error.to_string())
            })?;
        Ok(file)
    }

    fn write_new(&self, path: &Path, parts: &[&[u8]]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        for part in parts {
            file.write_all(part)?;
        }
        file.sync_all()?;
        // On Unix the name of a new file is safe only once its folder is written, and the name of a
        // new folder once its parent is.
        #[cfg(unix)]
        for folder in [Some(self.folder.as_path()), self.folder.parent()]
            .into_iter()
            .flatten()
        {
            // Some network file systems cannot do this. The file itself is written, so go on.
            if let Err(error) = std::fs::File::open(folder).and_then(|folder| folder.sync_all()) {
                log::warn!("cannot sync the folder of the connection settings: {error}");
            }
        }
        Ok(())
    }

    /// A file that is missing or does not fit its key is [`CredentialError::Corrupt`].
    fn read(&self, id: i64, file: &ConnectionFile) -> Result<ConnectionSecrets, CredentialError> {
        let key: [u8; KEY_LEN] = from_hex(&file.key).ok_or(CredentialError::Corrupt)?;
        // Only ever a name written above, never a path.
        from_hex::<8>(&file.id).ok_or(CredentialError::Corrupt)?;
        let content = match std::fs::read(self.path(id, &file.id)) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(CredentialError::Corrupt)
            }
            Err(error) => return Err(CredentialError::File(error.to_string())),
        };
        decrypt(&key, &content).ok_or(CredentialError::Corrupt)
    }

    /// Deletes the files of the Account `id` except `keep`. One that cannot be deleted is only
    /// logged: its key is gone, and the next save, sign-out or start
    /// ([`delete_unlisted_connections`]) tries again.
    fn delete_except(&self, id: i64, keep: Option<&ConnectionFile>) {
        let files = match std::fs::read_dir(&self.folder) {
            Ok(files) => files,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("cannot look for old connection settings: {error}");
                }
                return;
            }
        };
        let keep = keep.map(|file| self.path(id, &file.id));
        for path in files.flatten().map(|file| file.path()) {
            let ours = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(account_id_of)
                == Some(id);
            if ours && Some(&path) != keep.as_ref() {
                if let Err(error) = std::fs::remove_file(&path) {
                    log::warn!("cannot delete old connection settings: {error}");
                }
            }
        }
    }
}

fn decrypt(key: &[u8; KEY_LEN], content: &[u8]) -> Option<ConnectionSecrets> {
    let (nonce, sealed) = content
        .strip_prefix(FILE_HEADER)?
        .split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut sealed = sealed.to_vec();
    let json = RandomizedNonceKey::new(&AES_256_GCM, key)
        .ok()?
        .open_in_place(nonce, Aad::from(FILE_HEADER), &mut sealed)
        .ok()?;
    serde_json::from_slice(json).ok()
}

fn random<const N: usize>() -> Result<[u8; N], CredentialError> {
    let mut bytes = [0; N];
    aws_lc_rs::rand::fill(&mut bytes)
        .map_err(|_| CredentialError::File("no random numbers".into()))?;
    Ok(bytes)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
    }
    Some(bytes)
}

/// The keyring as [`SecureStore`] uses it: one text per Account id.
pub trait Keyring: Send + Sync {
    fn get(&self, id: i64) -> Result<Option<String>, CredentialError>;
    fn set(&self, id: i64, text: &str) -> Result<(), CredentialError>;
    /// Succeeds when there is no entry.
    fn delete(&self, id: i64) -> Result<(), CredentialError>;
}

/// The keyring of the operating system.
pub struct OsKeyring {
    service: String,
}

impl OsKeyring {
    fn entry(&self, id: i64) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service, &entry_name(id)).map_err(keyring_error)
    }
}

fn keyring_error(error: keyring::Error) -> CredentialError {
    // keyring errors describe the platform failure; they never contain the stored value.
    CredentialError::Keyring(error.to_string())
}

impl Keyring for OsKeyring {
    fn get(&self, id: i64) -> Result<Option<String>, CredentialError> {
        match self.entry(id)?.get_password() {
            Ok(text) => Ok(Some(text)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(keyring::Error::BadEncoding(_)) => Err(CredentialError::Corrupt),
            Err(error) => Err(keyring_error(error)),
        }
    }

    fn set(&self, id: i64, text: &str) -> Result<(), CredentialError> {
        self.entry(id)?.set_password(text).map_err(keyring_error)
    }

    fn delete(&self, id: i64) -> Result<(), CredentialError> {
        match self.entry(id)?.delete_password() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keyring_error(error)),
        }
    }
}

/// The store of the app: a keyring entry per Account, and an encrypted file for the secrets of its
/// connection.
///
/// The keyring entry decides. A save writes a new file, points the entry to it and only then
/// deletes the old file, so a crash leaves the old settings or the new ones, and at most a file
/// nothing can read any more.
pub struct SecureStore<K> {
    keyring: K,
    files: ConnectionFiles,
    /// One lock per Account: reading its entry and the file it names must not overlap a save. The
    /// keyring may wait for the user, so the Accounts do not wait for each other.
    busy: Mutex<HashMap<i64, Arc<Mutex<()>>>>,
}

/// The [`SecureStore`] on the keyring of the operating system.
pub type KeyringStore = SecureStore<OsKeyring>;

impl KeyringStore {
    /// `data_dir` is the app data directory.
    pub fn new(data_dir: &Path) -> Self {
        let service = service(crate::store_package::is_store_package()).to_owned();
        SecureStore::with_keyring(OsKeyring { service }, data_dir)
    }
}

impl<K: Keyring> SecureStore<K> {
    fn with_keyring(keyring: K, data_dir: &Path) -> Self {
        SecureStore {
            keyring,
            files: ConnectionFiles {
                folder: connections_folder(data_dir),
            },
            busy: Mutex::default(),
        }
    }

    fn lock_of(&self, id: i64) -> Arc<Mutex<()>> {
        lock(&self.busy).entry(id).or_default().clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<K: Keyring> CredentialStore for SecureStore<K> {
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
        let account = self.lock_of(id);
        let _busy = lock(&account);
        self.keyring
            .get(id)?
            .map(|json| decode(&json, |file| self.files.read(id, file)))
            .transpose()
    }

    fn load_credential(&self, id: i64) -> Result<Option<String>, CredentialError> {
        let Some(json) = self.keyring.get(id)? else {
            return Ok(None);
        };
        let entry: KeyringEntry =
            serde_json::from_str(&json).map_err(|_| CredentialError::Corrupt)?;
        Ok(Some(entry.api_key))
    }

    fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
        let busy = self.lock_of(id);
        let _busy = lock(&busy);
        let secrets = &account.connection.secrets;
        let file = if secrets.is_empty() {
            None
        } else {
            Some(self.files.write(id, secrets)?)
        };
        // When this fails, the entry may still name the old file, so no file is deleted. The new
        // one goes at the next save, sign-out or start.
        self.keyring.set(id, &encode(account, file.clone()))?;
        self.files.delete_except(id, file.as_ref());
        Ok(())
    }

    fn delete(&self, id: i64) -> Result<(), CredentialError> {
        let busy = self.lock_of(id);
        let _busy = lock(&busy);
        self.keyring.delete(id)?;
        self.files.delete_except(id, None);
        Ok(())
    }
}

/// An in-memory store that keeps the same JSON the keyring would hold, by Account id, next to the
/// secrets of the connection.
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<i64, (String, ConnectionSecrets)>>,
}

impl MemoryStore {
    /// Stores `json` as if the keyring entry of the Account `id` contained it.
    pub fn set_raw(&self, id: i64, json: &str) {
        self.lock()
            .insert(id, (json.to_owned(), ConnectionSecrets::default()));
    }

    /// The JSON currently stored for the Account `id`.
    pub fn raw(&self, id: i64) -> Option<String> {
        self.lock().get(&id).map(|(json, _)| json.clone())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i64, (String, ConnectionSecrets)>> {
        lock(&self.entries)
    }
}

impl CredentialStore for MemoryStore {
    fn load(&self, id: i64) -> Result<Option<StoredAccount>, CredentialError> {
        let entries = self.lock();
        let Some((json, secrets)) = entries.get(&id) else {
            return Ok(None);
        };
        let mut account = decode(json, |_| Err(CredentialError::Corrupt))?;
        account.connection.secrets = secrets.clone();
        Ok(Some(account))
    }

    fn save(&self, id: i64, account: &StoredAccount) -> Result<(), CredentialError> {
        let secrets = account.connection.secrets.clone();
        self.lock().insert(id, (encode(account, None), secrets));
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
    use crate::instance::ProxyHeader;

    fn account() -> StoredAccount {
        StoredAccount {
            kind: InstanceKind::PaperlessAi,
            connection: "https://paperless.example".into(),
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
        assert_eq!(loaded.connection.address, "http://nas:3000");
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

    #[derive(Default)]
    struct FakeKeyring {
        entries: Mutex<HashMap<i64, String>>,
        refuses: std::sync::atomic::AtomicBool,
    }

    impl Keyring for FakeKeyring {
        fn get(&self, id: i64) -> Result<Option<String>, CredentialError> {
            Ok(lock(&self.entries).get(&id).cloned())
        }

        fn set(&self, id: i64, text: &str) -> Result<(), CredentialError> {
            if self.refuses.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(CredentialError::Keyring("refused".into()));
            }
            lock(&self.entries).insert(id, text.to_owned());
            Ok(())
        }

        fn delete(&self, id: i64) -> Result<(), CredentialError> {
            lock(&self.entries).remove(&id);
            Ok(())
        }
    }

    fn secure_store(dir: &tempfile::TempDir) -> SecureStore<FakeKeyring> {
        SecureStore::with_keyring(FakeKeyring::default(), dir.path())
    }

    /// [`account`] with a secret of `length` characters.
    fn with_secret(letter: char, length: usize) -> StoredAccount {
        let mut account = account();
        account.connection.secrets.proxy_headers = vec![ProxyHeader {
            name: "X-Proxy-Auth".into(),
            value: letter.to_string().repeat(length),
        }];
        account
    }

    /// The files of all Accounts, sorted.
    fn files(dir: &tempfile::TempDir) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir.path().join("connections"))
            .map(|files| files.map(|file| file.unwrap().path()).collect())
            .unwrap_or_default();
        files.sort();
        files
    }

    #[test]
    fn a_large_secret_survives_and_the_keyring_entry_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        let large = with_secret('s', 256 * 1024);
        store.save(1, &large).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(large));

        // The Windows Credential Manager holds 2560 bytes of UTF-16 per entry.
        let entry = store.keyring.get(1).unwrap().unwrap();
        assert!(entry.encode_utf16().count() * 2 < 1024, "{}", entry.len());
        let file = std::fs::read(&files(&dir)[0]).unwrap();
        for plain in [&b"X-Proxy-Auth"[..], b"ssssssss"] {
            assert!(!file.windows(plain.len()).any(|part| part == plain));
        }
    }

    #[test]
    fn an_account_without_secrets_has_no_file_and_the_entry_of_older_versions() {
        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        store.save(1, &account()).unwrap();
        assert!(files(&dir).is_empty());
        let old = r#"{"kind":"paperlessAi","instance_url":"https://paperless.example","api_key":"pai_secret","user_id":"3","display_name":"Anna"}"#;
        assert_eq!(store.keyring.get(1).unwrap().as_deref(), Some(old));
        assert_eq!(store.load(1).unwrap(), Some(account()));
    }

    #[test]
    fn a_save_and_a_sign_out_delete_the_earlier_file_of_that_account_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        store.save(1, &with_secret('a', 9)).unwrap();
        // An id that starts with the same digit.
        store.save(12, &with_secret('b', 9)).unwrap();
        store.save(1, &with_secret('c', 9)).unwrap();
        assert_eq!(files(&dir).len(), 2);
        assert_eq!(store.load(1).unwrap(), Some(with_secret('c', 9)));

        store.delete(1).unwrap();
        assert_eq!(files(&dir).len(), 1);
        assert_eq!(store.load(1).unwrap(), None);
        assert_eq!(store.load(12).unwrap(), Some(with_secret('b', 9)));

        // Secrets that are taken away leave no file either.
        store.save(12, &account()).unwrap();
        assert!(files(&dir).is_empty());
    }

    #[test]
    fn a_damaged_or_missing_file_or_key_affects_only_its_account() {
        type Damage = fn(&SecureStore<FakeKeyring>, &Path);
        let damages: [(&str, Damage); 5] = [
            ("missing file", |_, file| {
                std::fs::remove_file(file).unwrap()
            }),
            ("empty file", |_, file| std::fs::write(file, b"").unwrap()),
            ("cut off", |_, file| {
                let content = std::fs::read(file).unwrap();
                std::fs::write(file, &content[..content.len() - 1]).unwrap();
            }),
            ("changed", |_, file| {
                let mut content = std::fs::read(file).unwrap();
                content[FILE_HEADER.len() + NONCE_LEN] ^= 1;
                std::fs::write(file, content).unwrap();
            }),
            ("missing key", |store, _| {
                let mut entry: serde_json::Value =
                    serde_json::from_str(&store.keyring.get(1).unwrap().unwrap()).unwrap();
                entry["connection_file"]["key"] = "".into();
                store.keyring.set(1, &entry.to_string()).unwrap();
            }),
        ];
        for (name, damage) in damages {
            let dir = tempfile::tempdir().unwrap();
            let store = secure_store(&dir);
            store.save(1, &with_secret('a', 9)).unwrap();
            let file = files(&dir).remove(0);
            store.save(2, &with_secret('b', 9)).unwrap();

            damage(&store, &file);
            assert!(
                matches!(store.load(1), Err(CredentialError::Corrupt)),
                "{name}"
            );
            // The API Key is still known, so it is not revoked while this Account may need it.
            let credential = store.load_credential(1).unwrap();
            assert_eq!(credential.as_deref(), Some("pai_secret"), "{name}");
            assert_eq!(store.load(2).unwrap(), Some(with_secret('b', 9)), "{name}");

            // Signing in again repairs it.
            store.save(1, &with_secret('c', 9)).unwrap();
            assert_eq!(store.load(1).unwrap(), Some(with_secret('c', 9)), "{name}");
            assert_eq!(files(&dir).len(), 2, "{name}");
        }
    }

    #[test]
    fn an_interrupted_save_leaves_the_old_or_the_new_settings() {
        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        store.save(1, &with_secret('a', 9)).unwrap();
        let old_file = files(&dir).remove(0);
        let old_content = std::fs::read(&old_file).unwrap();

        // Stopped after the new file, before the keyring entry.
        let refuses = &store.keyring.refuses;
        refuses.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(store.save(1, &with_secret('b', 9)).is_err());
        assert_eq!(store.load(1).unwrap(), Some(with_secret('a', 9)));

        // Stopped after the keyring entry, before the old file is deleted.
        refuses.store(false, std::sync::atomic::Ordering::SeqCst);
        store.save(1, &with_secret('b', 9)).unwrap();
        std::fs::write(&old_file, old_content).unwrap();
        assert_eq!(store.load(1).unwrap(), Some(with_secret('b', 9)));

        // The next save removes what was left behind.
        store.save(1, &with_secret('c', 9)).unwrap();
        assert_eq!(files(&dir).len(), 1);
    }

    #[test]
    fn deletes_only_the_files_of_unlisted_accounts() {
        delete_unlisted_connections(&tempfile::tempdir().unwrap().path().join("none"), &[]);

        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        store.save(1, &with_secret('a', 9)).unwrap();
        // A sign-in the keyring refused, so its Account was not kept.
        let refuses = &store.keyring.refuses;
        refuses.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(store.save(12, &with_secret('b', 9)).is_err());
        let foreign = dir.path().join("connections").join("12-notes.bin");
        std::fs::write(&foreign, b"not ours").unwrap();
        assert_eq!(files(&dir).len(), 3);

        delete_unlisted_connections(dir.path(), &[1]);
        assert_eq!(files(&dir).len(), 2);
        assert!(foreign.exists());
        assert_eq!(store.load(1).unwrap(), Some(with_secret('a', 9)));
    }

    #[test]
    fn loading_while_another_thread_saves_never_finds_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = secure_store(&dir);
        store.save(1, &with_secret('a', 9)).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..50 {
                    store.save(1, &with_secret('b', 9)).unwrap();
                }
            });
            for _ in 0..50 {
                assert!(store.load(1).unwrap().is_some());
            }
        });
    }

    #[test]
    fn debug_output_hides_the_secrets_of_the_connection() {
        let debug = format!("{:?}", with_secret('s', 9));
        assert!(debug.contains("X-Proxy-Auth"), "{debug}");
        assert!(!debug.contains("sssssssss"), "{debug}");
    }

    #[test]
    fn the_store_copy_has_keyring_entries_of_its_own() {
        // The entries of installed apps are under this name.
        assert_eq!(service(false), "paperless-ai-desktop");
        assert_ne!(service(true), service(false));
    }

    /// Talks to the real OS keyring under a separate service name; run with `--ignored`.
    #[test]
    #[ignore = "uses the OS keyring"]
    fn real_keyring_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let service = format!("{SERVICE}-test");
        let store = SecureStore::with_keyring(OsKeyring { service }, dir.path());
        store.delete(1).unwrap();
        store.delete(2).unwrap();
        assert!(store.load(1).unwrap().is_none());
        for account in [account(), with_secret('s', 256 * 1024)] {
            store.save(1, &account).unwrap();
            assert_eq!(store.load(1).unwrap(), Some(account));
        }
        assert!(store.load(2).unwrap().is_none());
        store.delete(1).unwrap();
        assert!(store.load(1).unwrap().is_none());
    }
}
