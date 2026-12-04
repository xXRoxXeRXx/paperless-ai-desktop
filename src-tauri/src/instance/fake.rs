//! An in-memory Instance for tests of everything that uses an [`InstanceClient`].
//!
//! It behaves like Paperless-AI 4.9 in either archive mode:
//! - **Built-in Archive**: uploads answer `stored` or `duplicate` with a Document id, Documents
//!   carry checksums, the `Idempotency-Key` replays the first answer, Document Versions work.
//! - **Companion Mode**: uploads answer `forwarded` with a task id and no Document id, every upload
//!   becomes a new Document (Paperless-ngx ≥ 3.0 keeps duplicates), checksums are `null` (#1080),
//!   there is no idempotency, and Document Versions are refused (#1082).
//!
//! Each call is recorded, and an error can be injected for the next call of a kind.

use super::{
    ArchiveInfo, ArchiveMode, DocumentPage, DocumentRow, InstanceClient, InstanceError,
    SessionInfo, SessionUser, SignInResult, UploadResult, UploadStatus,
};
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The username and password the fake accepts.
pub const FAKE_USERNAME: &str = "anna";
pub const FAKE_PASSWORD: &str = "correct horse";

/// Documents per page of `list_documents`, as the client requests (`limit=250`).
pub const DEFAULT_PAGE_SIZE: usize = 250;

/// Office file extensions, accepted only when the Instance reports `officeDocuments` (FR-11).
const OFFICE_EXTENSIONS: &[&str] = &[
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp", "rtf",
];

/// The kinds of calls, for injecting errors and counting calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallKind {
    GetSession,
    SignIn,
    SignInTicket,
    SignOut,
    Upload,
    UploadVersion,
    ListDocuments,
    ListDocumentIds,
}

/// A call the fake received, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    GetSession,
    SignIn {
        username: String,
        device_name: String,
        code: Option<String>,
    },
    SignInTicket {
        ticket: String,
        device_name: String,
    },
    SignOut,
    Upload {
        filename: String,
        idempotency_key: String,
    },
    UploadVersion {
        document_id: i64,
        filename: String,
        comment: String,
    },
    ListDocuments {
        cursor: Option<String>,
        modified_from: Option<String>,
    },
    ListDocumentIds,
}

impl Call {
    pub fn kind(&self) -> CallKind {
        match self {
            Call::GetSession => CallKind::GetSession,
            Call::SignIn { .. } => CallKind::SignIn,
            Call::SignInTicket { .. } => CallKind::SignInTicket,
            Call::SignOut => CallKind::SignOut,
            Call::Upload { .. } => CallKind::Upload,
            Call::UploadVersion { .. } => CallKind::UploadVersion,
            Call::ListDocuments { .. } => CallKind::ListDocuments,
            Call::ListDocumentIds => CallKind::ListDocumentIds,
        }
    }
}

/// A Document held by the fake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeDocument {
    pub id: i64,
    pub filename: String,
    /// `None` in Companion Mode.
    pub sha256: Option<String>,
    /// `None` in Companion Mode.
    pub original_sha256: Option<String>,
    pub modified: String,
    /// How many files the Document has had: 1, plus one per Document Version.
    pub versions: u32,
}

struct State {
    mode: ArchiveMode,
    version: String,
    office_documents: bool,
    user: SessionUser,
    two_factor_code: Option<String>,
    password_login_disabled: bool,
    /// The API Key in use is the global legacy key: valid, but `/api/session` names no user.
    legacy_api_key: bool,
    api_key: Option<String>,
    issued: i64,
    tickets: Vec<String>,
    documents: BTreeMap<i64, FakeDocument>,
    next_document_id: i64,
    /// Seconds after 2026-01-01T00:00:00Z of the last change.
    clock: i64,
    idempotent: HashMap<String, UploadResult>,
    page_size: usize,
    failures: HashMap<CallKind, VecDeque<InstanceError>>,
    upload_answers: VecDeque<UploadResult>,
    calls: Vec<Call>,
}

pub struct FakeInstance {
    state: Mutex<State>,
    /// How long each upload takes (before the call is recorded); zero by default.
    upload_delay: Duration,
    /// How long an upload's answer takes after the Instance stored the file; zero by default.
    answer_delay: Duration,
    uploads_in_flight: AtomicUsize,
    most_uploads_in_flight: AtomicUsize,
    idempotent_replays: AtomicUsize,
}

impl FakeInstance {
    /// A Paperless-AI 4.9.0 Instance in `mode`, already signed in as [`FAKE_USERNAME`].
    pub fn new(mode: ArchiveMode) -> Self {
        FakeInstance {
            state: Mutex::new(State {
                mode,
                version: "4.9.0".to_owned(),
                office_documents: false,
                user: SessionUser {
                    id: 1,
                    username: FAKE_USERNAME.to_owned(),
                    display_name: Some("Anna".to_owned()),
                },
                two_factor_code: None,
                password_login_disabled: false,
                legacy_api_key: false,
                api_key: Some("pai_fake_0".to_owned()),
                issued: 0,
                tickets: Vec::new(),
                documents: BTreeMap::new(),
                next_document_id: 1,
                clock: 0,
                idempotent: HashMap::new(),
                page_size: DEFAULT_PAGE_SIZE,
                failures: HashMap::new(),
                upload_answers: VecDeque::new(),
                calls: Vec::new(),
            }),
            upload_delay: Duration::ZERO,
            answer_delay: Duration::ZERO,
            uploads_in_flight: AtomicUsize::new(0),
            most_uploads_in_flight: AtomicUsize::new(0),
            idempotent_replays: AtomicUsize::new(0),
        }
    }

    pub fn builtin() -> Self {
        Self::new(ArchiveMode::Builtin)
    }

    pub fn companion() -> Self {
        Self::new(ArchiveMode::Paperless)
    }

    pub fn with_version(mut self, version: &str) -> Self {
        self.state_mut().version = version.to_owned();
        self
    }

    pub fn with_office_documents(mut self, enabled: bool) -> Self {
        self.state_mut().office_documents = enabled;
        self
    }

    /// The Account uses two-factor authentication with this code.
    pub fn with_two_factor(mut self, code: &str) -> Self {
        self.state_mut().two_factor_code = Some(code.to_owned());
        self
    }

    /// The Instance refuses signing in with a password (`password_login_disabled`).
    pub fn with_password_login_disabled(mut self) -> Self {
        self.state_mut().password_login_disabled = true;
        self
    }

    /// The API Key in use is the global legacy key, which belongs to no user.
    pub fn with_legacy_api_key(mut self) -> Self {
        self.state_mut().legacy_api_key = true;
        self
    }

    /// Starts without a valid API Key.
    pub fn signed_out(mut self) -> Self {
        self.state_mut().api_key = None;
        self
    }

    pub fn with_page_size(mut self, page_size: usize) -> Self {
        assert!(page_size > 0, "a page holds at least one Document");
        self.state_mut().page_size = page_size;
        self
    }

    /// Adds a Document as if it had been uploaded elsewhere, and returns its id. Its checksums are
    /// `sha256` in the Built-in Archive and `null` in Companion Mode.
    pub fn add_document(&self, sha256: &str) -> i64 {
        let mut state = self.state();
        let id = state.next_document_id;
        state.create_document(format!("document-{id}.pdf"), sha256);
        id
    }

    /// Deletes a Document on the Instance. Returns whether it existed.
    pub fn delete_document(&self, id: i64) -> bool {
        self.state().documents.remove(&id).is_some()
    }

    pub fn documents(&self) -> Vec<FakeDocument> {
        self.state().documents.values().cloned().collect()
    }

    pub fn document(&self, id: i64) -> Option<FakeDocument> {
        self.state().documents.get(&id).cloned()
    }

    /// A `modifiedFrom` value that includes every change made after this call and none before.
    pub fn now(&self) -> String {
        iso_timestamp(self.state().clock + 1)
    }

    /// Lets the two-factor tickets issued so far expire.
    pub fn expire_tickets(&self) {
        self.state().tickets.clear();
    }

    /// The API Key currently valid, if any.
    pub fn api_key(&self) -> Option<String> {
        self.state().api_key.clone()
    }

    /// The next call of `kind` fails with `error`. Several errors for one kind apply in order.
    pub fn fail_next(&self, kind: CallKind, error: InstanceError) {
        self.state()
            .failures
            .entry(kind)
            .or_default()
            .push_back(error);
    }

    /// Every upload and Document Version upload takes `delay`, so tests can see how many run at
    /// once ([`Self::most_uploads_in_flight`]).
    pub fn with_upload_delay(mut self, delay: Duration) -> Self {
        self.upload_delay = delay;
        self
    }

    /// Each upload's answer arrives `delay` after the Instance stored the file: the window in
    /// which a client that dies has sent a file without learning the answer.
    pub fn with_answer_delay(mut self, delay: Duration) -> Self {
        self.answer_delay = delay;
        self
    }

    /// How many uploads were answered from an earlier upload with the same `Idempotency-Key`.
    pub fn idempotent_replays(&self) -> usize {
        self.idempotent_replays.load(Ordering::SeqCst)
    }

    /// The most uploads that were running at the same time.
    pub fn most_uploads_in_flight(&self) -> usize {
        self.most_uploads_in_flight.load(Ordering::SeqCst)
    }

    async fn in_flight_delay(&self) {
        if self.upload_delay.is_zero() {
            return;
        }
        let now = self.uploads_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_uploads_in_flight.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(self.upload_delay).await;
        self.uploads_in_flight.fetch_sub(1, Ordering::SeqCst);
    }

    /// The Instance's side of an upload, done at once (the answer may still be delayed).
    fn store_upload(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
    ) -> Result<UploadResult, InstanceError> {
        let mut state = self.begin(Call::Upload {
            filename: filename.to_owned(),
            idempotency_key: idempotency_key.to_owned(),
        })?;
        state.require_key()?;
        state.check_file_type(filename)?;
        let sha256 = read_sha256(path)?;
        if let Some(answer) = state.upload_answers.pop_front() {
            return Ok(answer);
        }

        match state.mode {
            ArchiveMode::Builtin => {
                if let Some(earlier) = state.idempotent.get(idempotency_key) {
                    self.idempotent_replays.fetch_add(1, Ordering::SeqCst);
                    return Ok(earlier.clone());
                }
                let result = match state.find_by_checksum(&sha256) {
                    Some(existing) => UploadResult {
                        status: UploadStatus::Duplicate,
                        ..stored(existing)
                    },
                    None => stored(state.create_document(filename.to_owned(), &sha256)),
                };
                state
                    .idempotent
                    .insert(idempotency_key.to_owned(), result.clone());
                Ok(result)
            }
            ArchiveMode::Paperless => {
                // Paperless-ngx consumes the file later and keeps duplicates; the answer says neither.
                let id = state.create_document(filename.to_owned(), &sha256);
                Ok(UploadResult {
                    status: UploadStatus::Forwarded,
                    document_id: None,
                    document_ids: Vec::new(),
                    task_id: Some(format!("task-{id}")),
                    reason: None,
                })
            }
        }
    }

    /// The next upload answers `result` as it is (after the API Key and file type checks), e.g.
    /// `rejected`, `failed`, `queued` or a file split into several Documents. Several answers
    /// apply in order.
    pub fn answer_next_upload(&self, result: UploadResult) {
        self.state().upload_answers.push_back(result);
    }

    /// Every call so far, oldest first.
    pub fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    pub fn call_count(&self, kind: CallKind) -> usize {
        self.state()
            .calls
            .iter()
            .filter(|call| call.kind() == kind)
            .count()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A test that panicked while holding the lock has failed already; keep the data usable.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn state_mut(&mut self) -> &mut State {
        self.state
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Records `call` and returns the error injected for it, if any.
    fn begin(&self, call: Call) -> Result<MutexGuard<'_, State>, InstanceError> {
        let mut state = self.state();
        let kind = call.kind();
        state.calls.push(call);
        match state.failures.get_mut(&kind).and_then(VecDeque::pop_front) {
            Some(error) => Err(error),
            None => Ok(state),
        }
    }
}

impl State {
    fn tick(&mut self) -> String {
        self.clock += 1;
        iso_timestamp(self.clock)
    }

    fn require_key(&self) -> Result<(), InstanceError> {
        match self.api_key {
            Some(_) => Ok(()),
            None => Err(InstanceError::Unauthorized {
                code: None,
                message: Some("Sign in first".to_owned()),
            }),
        }
    }

    fn create_document(&mut self, filename: String, sha256: &str) -> i64 {
        let id = self.next_document_id;
        self.next_document_id += 1;
        let checksum = match self.mode {
            ArchiveMode::Builtin => Some(sha256.to_owned()),
            ArchiveMode::Paperless => None,
        };
        let modified = self.tick();
        self.documents.insert(
            id,
            FakeDocument {
                id,
                filename,
                sha256: checksum.clone(),
                original_sha256: checksum,
                modified,
                versions: 1,
            },
        );
        id
    }

    fn issue_token(&mut self) -> SignInResult {
        self.issued += 1;
        let token = format!("pai_fake_{}", self.issued);
        self.api_key = Some(token.clone());
        SignInResult::Token {
            token,
            key_id: self.issued,
            user: self.user.clone(),
        }
    }

    fn check_file_type(&self, filename: &str) -> Result<(), InstanceError> {
        let extension = Path::new(filename)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !self.office_documents && OFFICE_EXTENSIONS.contains(&extension.as_str()) {
            return Err(InstanceError::UnsupportedFile {
                reason: format!("Office documents are switched off ({filename})"),
            });
        }
        Ok(())
    }

    fn find_by_checksum(&self, sha256: &str) -> Option<i64> {
        self.documents
            .values()
            .find(|document| {
                document.sha256.as_deref() == Some(sha256)
                    || document.original_sha256.as_deref() == Some(sha256)
            })
            .map(|document| document.id)
    }
}

fn read_sha256(path: &Path) -> Result<String, InstanceError> {
    let bytes = std::fs::read(path).map_err(|error| {
        InstanceError::Other(format!("cannot read {}: {error}", path.display()))
    })?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn stored(document_id: i64) -> UploadResult {
    UploadResult {
        status: UploadStatus::Stored,
        document_id: Some(document_id),
        document_ids: vec![document_id],
        task_id: None,
        reason: None,
    }
}

#[async_trait]
impl InstanceClient for FakeInstance {
    async fn get_session(&self) -> Result<SessionInfo, InstanceError> {
        let state = self.begin(Call::GetSession)?;
        Ok(SessionInfo {
            version: state.version.clone(),
            user: state
                .api_key
                .as_ref()
                .filter(|_| !state.legacy_api_key)
                .map(|_| state.user.clone()),
            archive: Some(ArchiveInfo {
                mode: state.mode,
                office_documents: state.office_documents,
            }),
        })
    }

    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
        code: Option<&str>,
    ) -> Result<SignInResult, InstanceError> {
        let mut state = self.begin(Call::SignIn {
            username: username.to_owned(),
            device_name: device_name.to_owned(),
            code: code.map(str::to_owned),
        })?;
        if state.password_login_disabled {
            return Err(InstanceError::Forbidden {
                code: Some("password_login_disabled".to_owned()),
                message: Some("Signing in with a password is switched off".to_owned()),
            });
        }
        if username != state.user.username || password != FAKE_PASSWORD {
            return Err(InstanceError::Unauthorized {
                code: None,
                message: Some("Invalid username or password".to_owned()),
            });
        }
        match (state.two_factor_code.clone(), code) {
            (Some(_), None) => {
                let ticket = format!("ticket-{}", state.tickets.len() + 1);
                state.tickets.push(ticket.clone());
                Ok(SignInResult::TwoFactor { ticket })
            }
            (Some(expected), Some(code)) if code != expected => Err(InstanceError::Unauthorized {
                code: Some("second_factor".to_owned()),
                message: Some("Wrong code".to_owned()),
            }),
            _ => Ok(state.issue_token()),
        }
    }

    async fn sign_in_ticket(
        &self,
        ticket: &str,
        code: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError> {
        let mut state = self.begin(Call::SignInTicket {
            ticket: ticket.to_owned(),
            device_name: device_name.to_owned(),
        })?;
        let Some(position) = state.tickets.iter().position(|known| known == ticket) else {
            return Err(InstanceError::Unauthorized {
                code: Some("ticket_expired".to_owned()),
                message: Some("The sign-in has expired".to_owned()),
            });
        };
        if state.two_factor_code.as_deref() != Some(code) {
            return Err(InstanceError::Unauthorized {
                code: Some("second_factor".to_owned()),
                message: Some("Wrong code".to_owned()),
            });
        }
        state.tickets.remove(position);
        Ok(state.issue_token())
    }

    async fn sign_out(&self) -> Result<(), InstanceError> {
        let mut state = self.begin(Call::SignOut)?;
        state.require_key()?;
        state.api_key = None;
        Ok(())
    }

    async fn upload(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.in_flight_delay().await;
        let result = self.store_upload(path, filename, idempotency_key);
        if result.is_ok() && !self.answer_delay.is_zero() {
            tokio::time::sleep(self.answer_delay).await;
        }
        result
    }

    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.in_flight_delay().await;
        let mut state = self.begin(Call::UploadVersion {
            document_id,
            filename: filename.to_owned(),
            comment: comment.to_owned(),
        })?;
        state.require_key()?;
        if state.mode == ArchiveMode::Paperless {
            return Err(InstanceError::NotSupported(
                "File versions is not supported by this archive backend".to_owned(),
            ));
        }
        if !state.documents.contains_key(&document_id) {
            return Err(InstanceError::NotFound);
        }
        state.check_file_type(filename)?;
        let sha256 = read_sha256(path)?;
        let modified = state.tick();
        let document = state
            .documents
            .get_mut(&document_id)
            .expect("checked above");
        document.sha256 = Some(sha256.clone());
        document.original_sha256 = Some(sha256);
        document.filename = filename.to_owned();
        document.modified = modified;
        document.versions += 1;
        Ok(stored(document_id))
    }

    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError> {
        let state = self.begin(Call::ListDocuments {
            cursor: cursor.map(str::to_owned),
            modified_from: modified_from.map(str::to_owned),
        })?;
        state.require_key()?;
        let after = match cursor {
            Some(cursor) => cursor
                .parse::<i64>()
                .map_err(|_| InstanceError::Other(format!("invalid cursor {cursor}")))?,
            None => 0,
        };
        let mut matching = state
            .documents
            .range(after + 1..)
            .map(|(_, document)| document)
            .filter(|document| modified_from.is_none_or(|from| document.modified.as_str() >= from));
        let results: Vec<DocumentRow> = matching
            .by_ref()
            .take(state.page_size)
            .map(|document| DocumentRow {
                id: document.id,
                sha256: document.sha256.clone(),
                original_sha256: document.original_sha256.clone(),
                modified: document.modified.clone(),
            })
            .collect();
        let next_cursor = match (matching.next(), results.last()) {
            (Some(_), Some(last)) => Some(last.id.to_string()),
            _ => None,
        };
        Ok(DocumentPage {
            results,
            next_cursor,
        })
    }

    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError> {
        let state = self.begin(Call::ListDocumentIds)?;
        state.require_key()?;
        Ok(state.documents.keys().copied().collect())
    }
}

/// `2026-01-01T00:00:00.000Z` plus `seconds`, in the format the API uses for `modified`.
fn iso_timestamp(seconds: i64) -> String {
    const START_DAYS: i64 = 20_454; // 2026-01-01 in days since 1970-01-01
    let days = START_DAYS + seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    // Days to civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        second_of_day / 3_600,
        second_of_day % 3_600 / 60,
        second_of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A file with `content` in a fresh temporary directory.
    struct TempFile {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempFile {
        fn new(name: &str, content: &[u8]) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "paperless-ai-desktop-fake-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            TempFile { dir, path }
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    fn sha(content: &[u8]) -> String {
        Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn timestamps_are_iso_and_sort_as_text() {
        assert_eq!(iso_timestamp(0), "2026-01-01T00:00:00.000Z");
        assert_eq!(
            iso_timestamp(86_400 * 59 + 3_661),
            "2026-03-01T01:01:01.000Z"
        );
        assert_eq!(iso_timestamp(86_400 * 365), "2027-01-01T00:00:00.000Z");
        assert!(iso_timestamp(59) < iso_timestamp(60));
    }

    #[tokio::test]
    async fn session_reports_mode_version_and_user() {
        let fake = FakeInstance::companion()
            .with_version("4.9.2")
            .with_office_documents(true);
        let session = fake.get_session().await.unwrap();
        assert_eq!(session.version, "4.9.2");
        assert_eq!(session.user.unwrap().username, FAKE_USERNAME);
        assert_eq!(
            session.archive,
            Some(ArchiveInfo {
                mode: ArchiveMode::Paperless,
                office_documents: true
            })
        );

        let signed_out = FakeInstance::builtin().signed_out();
        let session = signed_out.get_session().await.unwrap();
        assert_eq!(session.user, None);
        assert_eq!(session.archive.unwrap().mode, ArchiveMode::Builtin);
    }

    #[tokio::test]
    async fn builtin_upload_stores_and_replays_by_idempotency_key() {
        let fake = FakeInstance::builtin();
        let file = TempFile::new("scan.pdf", b"%PDF scan");
        let key = sha(b"%PDF scan");

        let first = fake.upload(&file.path, "scan.pdf", &key).await.unwrap();
        assert_eq!(first.status, UploadStatus::Stored);
        let id = first.document_id.unwrap();
        assert_eq!(first.document_ids, vec![id]);
        let document = fake.document(id).unwrap();
        assert_eq!(document.sha256.as_deref(), Some(key.as_str()));
        assert_eq!(document.original_sha256.as_deref(), Some(key.as_str()));

        let replay = fake.upload(&file.path, "scan.pdf", &key).await.unwrap();
        assert_eq!(replay, first);
        assert_eq!(fake.documents().len(), 1);
        assert_eq!(fake.call_count(CallKind::Upload), 2);
    }

    #[tokio::test]
    async fn builtin_upload_of_known_content_is_a_duplicate() {
        let fake = FakeInstance::builtin();
        let existing = fake.add_document(&sha(b"same"));
        let file = TempFile::new("copy.pdf", b"same");

        let result = fake
            .upload(&file.path, "copy.pdf", "another-key")
            .await
            .unwrap();
        assert_eq!(result.status, UploadStatus::Duplicate);
        assert_eq!(result.document_id, Some(existing));
        assert_eq!(fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn companion_upload_is_forwarded_without_id_checksums_or_idempotency() {
        let fake = FakeInstance::companion();
        let file = TempFile::new("scan.pdf", b"%PDF scan");
        let key = sha(b"%PDF scan");

        let first = fake.upload(&file.path, "scan.pdf", &key).await.unwrap();
        assert_eq!(first.status, UploadStatus::Forwarded);
        assert_eq!(first.document_id, None);
        assert!(first.document_ids.is_empty());
        assert!(first.task_id.is_some());

        // The Idempotency-Key protects only the Built-in Archive; Paperless-ngx keeps duplicates.
        let second = fake.upload(&file.path, "scan.pdf", &key).await.unwrap();
        assert_eq!(second.status, UploadStatus::Forwarded);
        assert_ne!(second.task_id, first.task_id);

        let documents = fake.documents();
        assert_eq!(documents.len(), 2);
        assert!(documents
            .iter()
            .all(|d| d.sha256.is_none() && d.original_sha256.is_none()));

        let page = fake.list_documents(None, None).await.unwrap();
        assert!(page
            .results
            .iter()
            .all(|row| row.sha256.is_none() && row.original_sha256.is_none()));
    }

    #[tokio::test]
    async fn office_files_need_office_documents() {
        let file = TempFile::new("letter.docx", b"docx");
        let off = FakeInstance::builtin();
        assert!(matches!(
            off.upload(&file.path, "letter.docx", "k").await,
            Err(InstanceError::UnsupportedFile { .. })
        ));
        let on = FakeInstance::builtin().with_office_documents(true);
        assert_eq!(
            on.upload(&file.path, "letter.docx", "k")
                .await
                .unwrap()
                .status,
            UploadStatus::Stored
        );
    }

    #[tokio::test]
    async fn builtin_upload_version_replaces_the_file() {
        let fake = FakeInstance::builtin();
        let id = fake.add_document(&sha(b"v1"));
        let before = fake.document(id).unwrap().modified;
        let file = TempFile::new("scan.pdf", b"v2");

        let result = fake
            .upload_version(
                id,
                &file.path,
                "scan.pdf",
                "Updated by Paperless-AI Desktop",
            )
            .await
            .unwrap();
        assert_eq!(result.status, UploadStatus::Stored);
        assert_eq!(result.document_id, Some(id));

        let document = fake.document(id).unwrap();
        assert_eq!(document.sha256, Some(sha(b"v2")));
        assert_eq!(document.versions, 2);
        assert!(document.modified > before);
        assert_eq!(
            fake.calls().last(),
            Some(&Call::UploadVersion {
                document_id: id,
                filename: "scan.pdf".into(),
                comment: "Updated by Paperless-AI Desktop".into()
            })
        );
    }

    #[tokio::test]
    async fn upload_version_of_a_deleted_document_is_not_found() {
        let fake = FakeInstance::builtin();
        let id = fake.add_document("abc");
        assert!(fake.delete_document(id));
        let file = TempFile::new("scan.pdf", b"v2");
        assert_eq!(
            fake.upload_version(id, &file.path, "scan.pdf", "c").await,
            Err(InstanceError::NotFound)
        );
    }

    #[tokio::test]
    async fn companion_refuses_document_versions() {
        let fake = FakeInstance::companion();
        let id = fake.add_document("abc");
        let file = TempFile::new("scan.pdf", b"v2");
        assert!(matches!(
            fake.upload_version(id, &file.path, "scan.pdf", "c").await,
            Err(InstanceError::NotSupported(_))
        ));
        assert_eq!(fake.document(id).unwrap().versions, 1);
    }

    #[tokio::test]
    async fn list_documents_pages_with_a_cursor() {
        let fake = FakeInstance::builtin();
        for n in 0..600 {
            fake.add_document(&format!("sha-{n}"));
        }

        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = fake.list_documents(cursor.as_deref(), None).await.unwrap();
            assert!(page.results.len() <= DEFAULT_PAGE_SIZE);
            ids.extend(page.results.iter().map(|row| row.id));
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(fake.call_count(CallKind::ListDocuments), 3);
        assert_eq!(ids, (1..=600).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn last_full_page_has_no_cursor() {
        let fake = FakeInstance::builtin().with_page_size(2);
        fake.add_document("a");
        fake.add_document("b");
        let page = fake.list_documents(None, None).await.unwrap();
        assert_eq!(page.results.len(), 2);
        assert_eq!(page.next_cursor, None);
    }

    #[tokio::test]
    async fn list_documents_filters_by_modified_from() {
        let fake = FakeInstance::builtin();
        let old = fake.add_document("old");
        let changed = fake.add_document("changed");
        let since = fake.now();
        let new = fake.add_document("new");
        let file = TempFile::new("scan.pdf", b"v2");
        fake.upload_version(changed, &file.path, "scan.pdf", "c")
            .await
            .unwrap();

        let page = fake.list_documents(None, Some(&since)).await.unwrap();
        let ids: Vec<i64> = page.results.iter().map(|row| row.id).collect();
        assert_eq!(ids, vec![changed, new]);
        assert!(!ids.contains(&old));
    }

    #[tokio::test]
    async fn list_document_ids_leaves_out_deleted_documents() {
        let fake = FakeInstance::builtin();
        let a = fake.add_document("a");
        let b = fake.add_document("b");
        let c = fake.add_document("c");
        fake.delete_document(b);
        assert_eq!(fake.list_document_ids().await.unwrap(), vec![a, c]);
    }

    #[tokio::test]
    async fn sign_in_with_password_issues_a_new_key() {
        let fake = FakeInstance::builtin().signed_out();
        let result = fake
            .sign_in(
                FAKE_USERNAME,
                FAKE_PASSWORD,
                "Paperless-AI Desktop (pc)",
                None,
            )
            .await
            .unwrap();
        let SignInResult::Token { token, user, .. } = result else {
            panic!("expected a token");
        };
        assert_eq!(user.username, FAKE_USERNAME);
        assert_eq!(fake.api_key(), Some(token));
        assert_eq!(
            fake.calls(),
            vec![Call::SignIn {
                username: FAKE_USERNAME.into(),
                device_name: "Paperless-AI Desktop (pc)".into(),
                code: None
            }]
        );
    }

    #[tokio::test]
    async fn wrong_password_is_unauthorized() {
        let fake = FakeInstance::builtin().signed_out();
        let error = fake
            .sign_in(FAKE_USERNAME, "wrong", "pc", None)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            InstanceError::Unauthorized { code: None, .. }
        ));
        assert_eq!(fake.api_key(), None);
    }

    #[tokio::test]
    async fn two_factor_sign_in_through_a_ticket() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let SignInResult::TwoFactor { ticket } = fake
            .sign_in(FAKE_USERNAME, FAKE_PASSWORD, "pc", None)
            .await
            .unwrap()
        else {
            panic!("expected a two-factor ticket");
        };

        let wrong = fake
            .sign_in_ticket(&ticket, "000000", "pc")
            .await
            .unwrap_err();
        assert_eq!(wrong.code(), Some("second_factor"));

        let result = fake.sign_in_ticket(&ticket, "123456", "pc").await.unwrap();
        assert!(matches!(result, SignInResult::Token { .. }));

        // A ticket works once.
        let reused = fake
            .sign_in_ticket(&ticket, "123456", "pc")
            .await
            .unwrap_err();
        assert_eq!(reused.code(), Some("ticket_expired"));
    }

    #[tokio::test]
    async fn two_factor_code_sent_with_the_password() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let result = fake
            .sign_in(FAKE_USERNAME, FAKE_PASSWORD, "pc", Some("123456"))
            .await
            .unwrap();
        assert!(matches!(result, SignInResult::Token { .. }));
    }

    #[tokio::test]
    async fn expired_ticket_is_reported() {
        let fake = FakeInstance::builtin()
            .signed_out()
            .with_two_factor("123456");
        let SignInResult::TwoFactor { ticket } = fake
            .sign_in(FAKE_USERNAME, FAKE_PASSWORD, "pc", None)
            .await
            .unwrap()
        else {
            panic!("expected a two-factor ticket");
        };
        fake.expire_tickets();
        let error = fake
            .sign_in_ticket(&ticket, "123456", "pc")
            .await
            .unwrap_err();
        assert_eq!(error.code(), Some("ticket_expired"));
    }

    #[tokio::test]
    async fn password_login_can_be_disabled() {
        let fake = FakeInstance::builtin().with_password_login_disabled();
        let error = fake
            .sign_in(FAKE_USERNAME, FAKE_PASSWORD, "pc", None)
            .await
            .unwrap_err();
        assert_eq!(error.code(), Some("password_login_disabled"));
    }

    #[tokio::test]
    async fn signed_out_calls_are_unauthorized() {
        let fake = FakeInstance::builtin();
        fake.sign_out().await.unwrap();
        assert_eq!(fake.api_key(), None);

        let file = TempFile::new("scan.pdf", b"x");
        assert!(matches!(
            fake.upload(&file.path, "scan.pdf", "k").await,
            Err(InstanceError::Unauthorized { .. })
        ));
        assert!(matches!(
            fake.list_documents(None, None).await,
            Err(InstanceError::Unauthorized { .. })
        ));
        assert!(matches!(
            fake.list_document_ids().await,
            Err(InstanceError::Unauthorized { .. })
        ));
        assert!(matches!(
            fake.sign_out().await,
            Err(InstanceError::Unauthorized { .. })
        ));
    }

    #[tokio::test]
    async fn injected_errors_apply_once_per_call_in_order() {
        let fake = FakeInstance::builtin();
        let file = TempFile::new("scan.pdf", b"x");
        fake.fail_next(CallKind::Upload, InstanceError::Network("offline".into()));
        fake.fail_next(
            CallKind::Upload,
            InstanceError::RateLimited {
                retry_after_secs: Some(30),
            },
        );

        assert_eq!(
            fake.upload(&file.path, "scan.pdf", "k").await,
            Err(InstanceError::Network("offline".into()))
        );
        assert_eq!(
            fake.upload(&file.path, "scan.pdf", "k").await,
            Err(InstanceError::RateLimited {
                retry_after_secs: Some(30)
            })
        );
        // Other kinds are unaffected, and the third upload goes through.
        assert!(fake.list_document_ids().await.is_ok());
        assert_eq!(
            fake.upload(&file.path, "scan.pdf", "k")
                .await
                .unwrap()
                .status,
            UploadStatus::Stored
        );
        // Failed calls still count as requests.
        assert_eq!(fake.call_count(CallKind::Upload), 3);
        assert_eq!(fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn works_behind_a_trait_object() {
        let client: std::sync::Arc<dyn InstanceClient> =
            std::sync::Arc::new(FakeInstance::builtin());
        assert_eq!(client.get_session().await.unwrap().version, "4.9.0");
    }
}
