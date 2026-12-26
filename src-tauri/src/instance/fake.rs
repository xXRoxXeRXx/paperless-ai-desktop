//! An in-memory Instance for tests of everything that uses an [`InstanceClient`].
//!
//! [`FakeInstance::builtin`] behaves like Paperless-AI 4.9 with its Built-in Archive: uploads
//! answer `stored` or `duplicate` with a Document id, Documents carry checksums, the
//! `Idempotency-Key` replays the first answer, Document Versions work. Through [`InstanceClient`]
//! it answers like [`crate::remote_index::PaperlessAiInstance`] over it: the upload's SHA-256 is
//! the `Idempotency-Key`, and the checksum lookup answers as a current remote checksum index
//! would (unless [`FakeInstance::with_stale_checksum_index`]).
//! [`FakeInstance::with_session_archive_mode`] changes only what `/api/session` reports.
//!
//! [`FakeInstance::ngx`] behaves like a Paperless-ngx Instance speaking API 9 (2.x) or 10 (3.x),
//! as the sync engine sees it through [`InstanceClient`]:
//! - uploads and Document Versions answer [`UploadStatus::Pending`] with a task id; the task stays
//!   pending for [`FakeInstance::with_pending_polls`] calls of [`UploadTasks::upload_outcome`],
//!   then finishes;
//! - the checksum lookup finds a Document only by its first upload (MD5 on API 9, SHA-256 on API
//!   10), like `checksum__iexact`; the Document list (API 10) also names its newest version;
//! - a Duplicate makes the task fail on API 9 (no Document is made), while API 10 keeps a Duplicate
//!   Copy flagged in its `duplicate_documents`; both answer [`UploadStatus::Duplicate`];
//! - Document Versions only on API 10; there is no `Idempotency-Key`, and the Paperless-AI-only
//!   calls of [`PaperlessAiClient`] answer 404.
//!
//! Each call is recorded, and an error can be injected for the next call of a kind.

use super::ngx::{NgxServer, NgxUser, MAX_API_VERSION, MIN_API_VERSION};
use super::{
    ArchiveInfo, ArchiveMode, Capabilities, DocumentList, DocumentPage, DocumentRow,
    InstanceClient, InstanceError, LoginInfo, PaperlessAiClient, PaperlessNgxClient, SessionInfo,
    SessionUser, SignInResult, UploadFile, UploadResult, UploadStatus, UploadTasks,
    EXPIRED_SSO_CODE,
};
use async_trait::async_trait;
use md5::Md5;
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
    SignInSso,
    SignOut,
    Upload,
    UploadVersion,
    ListDocuments,
    ListDocumentIds,
    UploadOutcome,
    FindDocumentByChecksum,
    NgxConnect,
    NgxCurrentUser,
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
    SignInSso {
        device_name: String,
    },
    SignOut,
    Upload {
        filename: String,
        idempotency_key: String,
        tag: Option<String>,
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
    UploadOutcome {
        task_id: String,
    },
    FindDocumentByChecksum {
        checksum: String,
    },
    NgxConnect,
    NgxCurrentUser,
}

impl Call {
    pub fn kind(&self) -> CallKind {
        match self {
            Call::GetSession => CallKind::GetSession,
            Call::SignIn { .. } => CallKind::SignIn,
            Call::SignInTicket { .. } => CallKind::SignInTicket,
            Call::SignInSso { .. } => CallKind::SignInSso,
            Call::SignOut => CallKind::SignOut,
            Call::Upload { .. } => CallKind::Upload,
            Call::UploadVersion { .. } => CallKind::UploadVersion,
            Call::ListDocuments { .. } => CallKind::ListDocuments,
            Call::ListDocumentIds => CallKind::ListDocumentIds,
            Call::UploadOutcome { .. } => CallKind::UploadOutcome,
            Call::FindDocumentByChecksum { .. } => CallKind::FindDocumentByChecksum,
            Call::NgxConnect => CallKind::NgxConnect,
            Call::NgxCurrentUser => CallKind::NgxCurrentUser,
        }
    }
}

/// A Document held by the fake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeDocument {
    pub id: i64,
    pub filename: String,
    /// `None` on Paperless-ngx.
    pub sha256: Option<String>,
    /// `None` on Paperless-ngx.
    pub original_sha256: Option<String>,
    pub modified: String,
    /// How many files the Document has had: 1, plus one per Document Version.
    pub versions: u32,
    /// Paperless-ngx: the checksum of the first upload (MD5 on API 9, SHA-256 on API 10).
    pub checksum: Option<String>,
    /// Paperless-ngx: the checksum of the newest Document Version, or of the first upload.
    pub latest_checksum: Option<String>,
    /// Paperless-ngx ≥ 3.0: the Documents this one duplicates (`duplicate_documents`), when it is a
    /// Duplicate Copy.
    pub duplicate_documents: Vec<i64>,
    /// The tag it was uploaded with.
    pub tag: Option<String>,
}

/// The checksums of an uploaded file.
#[derive(Debug, Clone)]
struct Checksums {
    sha256: String,
    md5: String,
}

/// What a Paperless-ngx task does when it finishes.
#[derive(Debug, Clone)]
enum TaskWork {
    New {
        filename: String,
        checksums: Checksums,
        tag: Option<String>,
    },
    Version {
        document_id: i64,
        filename: String,
        checksums: Checksums,
    },
    Fail(String),
}

#[derive(Debug, Clone)]
struct FakeTask {
    polls_left: u32,
    work: TaskWork,
    /// Kept once the task finished, so later polls answer the same.
    outcome: Option<UploadResult>,
}

struct State {
    /// What `/api/session` reports as `archive.mode`; the fake always behaves like the Built-in Archive.
    session_mode: ArchiveMode,
    /// `Some(api_version)` for a Paperless-ngx Instance.
    ngx_api: Option<u32>,
    /// Paperless-ngx 3.x with `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`.
    delete_duplicates: bool,
    /// Paperless-ngx: the API version the client agreed on when it last asked. It stays when the
    /// server is upgraded ([`FakeInstance::upgrade_ngx`]) until
    /// [`InstanceClient::refresh_capabilities`] or `connect` asks again, like the real client.
    agreed_ngx_api: Option<u32>,
    tasks: BTreeMap<String, FakeTask>,
    next_task: u64,
    pending_polls: u32,
    task_failures: VecDeque<String>,
    /// Paperless-ngx: the user may not view or create tags.
    tags_forbidden: bool,
    /// Paperless-ngx: the next uploads are taken but their answers are lost (connection dropped);
    /// `true` when the consumer has already stored the file by the time the client asks again.
    dropped_answers: VecDeque<bool>,
    version: String,
    office_documents: bool,
    user: SessionUser,
    two_factor_code: Option<String>,
    /// The one-time code of a single sign-on and the verifier it belongs to.
    sso_code: Option<(String, String)>,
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
    /// Every call fails with a network error.
    offline: bool,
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
    /// How long `/api/session` takes; zero by default.
    session_delay: Duration,
    /// Built-in Archive: the checksum lookup answers as if the remote checksum index had not been
    /// refreshed since the fake was made (nothing found).
    stale_checksum_index: bool,
    uploads_in_flight: AtomicUsize,
    most_uploads_in_flight: AtomicUsize,
    idempotent_replays: AtomicUsize,
}

impl FakeInstance {
    /// A Paperless-AI 4.9.0 Instance with its Built-in Archive, already signed in as
    /// [`FAKE_USERNAME`].
    pub fn builtin() -> Self {
        FakeInstance {
            state: Mutex::new(State {
                session_mode: ArchiveMode::Builtin,
                ngx_api: None,
                delete_duplicates: false,
                agreed_ngx_api: None,
                tasks: BTreeMap::new(),
                next_task: 1,
                pending_polls: 0,
                task_failures: VecDeque::new(),
                tags_forbidden: false,
                dropped_answers: VecDeque::new(),
                version: "4.9.0".to_owned(),
                office_documents: false,
                user: SessionUser {
                    id: 1,
                    username: FAKE_USERNAME.to_owned(),
                    display_name: Some("Anna".to_owned()),
                },
                two_factor_code: None,
                sso_code: None,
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
                offline: false,
                failures: HashMap::new(),
                upload_answers: VecDeque::new(),
                calls: Vec::new(),
            }),
            upload_delay: Duration::ZERO,
            answer_delay: Duration::ZERO,
            session_delay: Duration::ZERO,
            stale_checksum_index: false,
            uploads_in_flight: AtomicUsize::new(0),
            most_uploads_in_flight: AtomicUsize::new(0),
            idempotent_replays: AtomicUsize::new(0),
        }
    }

    /// `/api/session` reports `mode` as the archive mode (e.g. a Paperless-AI that has switched
    /// its archive to Paperless-ngx since the sign-in). Nothing else changes.
    pub fn with_session_archive_mode(mut self, mode: ArchiveMode) -> Self {
        self.state_mut().session_mode = mode;
        self
    }

    /// A Paperless-ngx Instance speaking `api_version` (9 = 2.x, 10 = 3.x), signed in with an API
    /// Token. Its tasks finish at the first `upload_outcome` unless [`Self::with_pending_polls`].
    pub fn ngx(api_version: u32) -> Self {
        let mut fake = Self::builtin();
        let state = fake.state_mut();
        state.ngx_api = Some(api_version);
        state.agreed_ngx_api = Some(api_version);
        state.api_key = Some("ngx-token".to_owned());
        state.version = if api_version >= 10 { "3.0.0" } else { "2.16.0" }.to_owned();
        fake
    }

    /// Paperless-ngx: the server is upgraded (or downgraded) to `api_version` while the client
    /// keeps the API version it agreed on until it asks again. Documents stored from now on carry
    /// the new version's checksum.
    pub fn upgrade_ngx(&self, api_version: u32) {
        let mut state = self.state();
        assert!(state.ngx_api.is_some(), "not a Paperless-ngx Instance");
        state.ngx_api = Some(api_version);
        state.version = if api_version >= 10 { "3.0.0" } else { "2.16.0" }.to_owned();
    }

    /// Paperless-ngx 3.x with `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`: an upload or a Document
    /// Version whose content a Document already holds (its first upload) fails as a Duplicate of
    /// it; nothing is stored and there is no Duplicate Copy.
    pub fn with_delete_duplicates(mut self) -> Self {
        self.state_mut().delete_duplicates = true;
        self
    }

    /// Paperless-ngx: each task answers `Pending` to the first `polls` calls of `upload_outcome`.
    pub fn with_pending_polls(mut self, polls: u32) -> Self {
        self.state_mut().pending_polls = polls;
        self
    }

    /// Paperless-ngx: the next upload is taken, but its answer never reaches the client, which
    /// sees a network error. With `consumed`, the consumer has stored the file before the client
    /// asks again; without, it is still working on it. Several apply in order.
    pub fn drop_next_upload_answer(&self, consumed: bool) {
        self.state().dropped_answers.push_back(consumed);
    }

    /// Paperless-ngx: whether the user may view and create tags (they may by default). Without, an
    /// upload is stored without its tag.
    pub fn allow_tags(&self, allowed: bool) {
        self.state().tags_forbidden = !allowed;
    }

    /// Paperless-ngx: the task of the next upload fails with `reason`. Several apply in order.
    pub fn fail_next_task(&self, reason: &str) {
        self.state().task_failures.push_back(reason.to_owned());
    }

    pub fn with_version(mut self, version: &str) -> Self {
        self.state_mut().version = version.to_owned();
        self
    }

    pub fn with_office_documents(mut self, enabled: bool) -> Self {
        self.state_mut().office_documents = enabled;
        self
    }

    /// Apps can use single sign-on, and the browser has returned with `code`.
    pub fn with_sso_code(mut self, code: &str, verifier: &str) -> Self {
        self.state_mut().sso_code = Some((code.to_owned(), verifier.to_owned()));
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

    /// Adds a Document as if it had been uploaded elsewhere, and returns its id. `checksum` is the
    /// SHA-256 in the Built-in Archive; on Paperless-ngx it is the
    /// Document's checksum (MD5 on API 9, SHA-256 on API 10).
    pub fn add_document(&self, checksum: &str) -> i64 {
        let mut state = self.state();
        let id = state.next_document_id;
        let checksums = Checksums {
            sha256: checksum.to_owned(),
            md5: checksum.to_owned(),
        };
        state.create_document(format!("document-{id}.pdf"), &checksums, None);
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

    /// From now on every call fails with a network error, or no longer does.
    pub fn set_offline(&self, offline: bool) {
        self.state().offline = offline;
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

    /// `/api/session` answers only after `delay`.
    pub fn with_session_delay(mut self, delay: Duration) -> Self {
        self.session_delay = delay;
        self
    }

    /// Built-in Archive: the checksum lookup finds nothing, like a remote checksum index that was
    /// not refreshed since, so only the `Idempotency-Key` protects a resent upload.
    pub fn with_stale_checksum_index(mut self) -> Self {
        self.stale_checksum_index = true;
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
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError> {
        let mut state = self.begin(Call::Upload {
            filename: filename.to_owned(),
            idempotency_key: idempotency_key.to_owned(),
            tag: tag.map(str::to_owned),
        })?;
        state.require_key()?;
        state.check_file_type(filename)?;
        let checksums = read_checksums(path)?;
        let sha256 = checksums.sha256.clone();
        if let Some(answer) = state.upload_answers.pop_front() {
            return Ok(answer);
        }
        if state.ngx_api.is_some() {
            // No Idempotency-Key: every upload is a new task.
            let tag_refused = tag.is_some() && state.tags_forbidden;
            let work = match state.task_failures.pop_front() {
                Some(reason) => TaskWork::Fail(reason),
                None => TaskWork::New {
                    filename: filename.to_owned(),
                    checksums,
                    tag: tag.filter(|_| !tag_refused).map(str::to_owned),
                },
            };
            return Ok(UploadResult {
                tag_refused,
                ..state.start_task(work)
            });
        }

        if let Some(earlier) = state.idempotent.get(idempotency_key) {
            self.idempotent_replays.fetch_add(1, Ordering::SeqCst);
            return Ok(earlier.clone());
        }
        let result = match state.find_by_checksum(&sha256) {
            Some(existing) => UploadResult {
                status: UploadStatus::Duplicate,
                ..stored(existing)
            },
            None => stored(state.create_document(filename.to_owned(), &checksums, tag)),
        };
        state
            .idempotent
            .insert(idempotency_key.to_owned(), result.clone());
        Ok(result)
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
        if state.offline {
            return Err(InstanceError::Network("offline".to_owned()));
        }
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

    fn create_document(
        &mut self,
        filename: String,
        checksums: &Checksums,
        tag: Option<&str>,
    ) -> i64 {
        let id = self.next_document_id;
        self.next_document_id += 1;
        let sha256 = match self.ngx_api {
            None => Some(checksums.sha256.clone()),
            Some(_) => None,
        };
        let checksum = self.ngx_api.map(|api| {
            if api >= 10 {
                checksums.sha256.clone()
            } else {
                checksums.md5.clone()
            }
        });
        let modified = self.tick();
        self.documents.insert(
            id,
            FakeDocument {
                id,
                filename,
                sha256: sha256.clone(),
                original_sha256: sha256,
                modified,
                versions: 1,
                latest_checksum: checksum.clone(),
                checksum,
                duplicate_documents: Vec::new(),
                tag: tag.map(str::to_owned),
            },
        );
        id
    }

    fn capabilities(&self) -> Capabilities {
        match self.ngx_api {
            Some(api) => Capabilities::paperless_ngx(api),
            None => Capabilities::BUILTIN_ARCHIVE,
        }
    }

    /// The Paperless-AI-only endpoints do not exist on Paperless-ngx.
    fn require_paperless_ai(&self) -> Result<(), InstanceError> {
        match self.ngx_api {
            Some(_) => Err(InstanceError::NotFound),
            None => Ok(()),
        }
    }

    /// Paperless-ngx lists checksums from API 10 on, as the version the client agreed on.
    fn require_document_list(&self) -> Result<(), InstanceError> {
        match self.agreed_ngx_api {
            Some(api) if api < 10 => Err(InstanceError::NotSupported(
                "the Document list has no checksums before API 10".to_owned(),
            )),
            _ => Ok(()),
        }
    }

    /// Paperless-ngx: the lowest id of a Document whose first upload had `checksum`.
    fn find_by_ngx_checksum(&self, checksum: &str) -> Option<i64> {
        self.documents
            .values()
            .find(|document| {
                document
                    .checksum
                    .as_deref()
                    .is_some_and(|known| known.eq_ignore_ascii_case(checksum))
            })
            .map(|document| document.id)
    }

    fn start_task(&mut self, work: TaskWork) -> UploadResult {
        let task_id = format!("ngx-task-{}", self.next_task);
        self.next_task += 1;
        self.tasks.insert(
            task_id.clone(),
            FakeTask {
                polls_left: self.pending_polls,
                work,
                outcome: None,
            },
        );
        pending(&task_id)
    }

    /// What Paperless-ngx's consumer makes of a finished task, as the client reports it.
    fn finish_task(&mut self, work: TaskWork) -> UploadResult {
        let api = self.ngx_api.expect("tasks exist only on Paperless-ngx");
        match work {
            TaskWork::Fail(reason) => failed(reason),
            TaskWork::New {
                filename,
                checksums,
                tag,
            } => {
                let checksum = if api >= 10 {
                    &checksums.sha256
                } else {
                    &checksums.md5
                };
                match self.find_by_ngx_checksum(checksum) {
                    // 2.x: the task fails ("It is a duplicate of …"), no Document is made.
                    Some(existing) if api < 10 => UploadResult {
                        status: UploadStatus::Duplicate,
                        ..stored(existing)
                    },
                    Some(existing) if self.delete_duplicates => UploadResult {
                        status: UploadStatus::Duplicate,
                        ..stored(existing)
                    },
                    // 3.x keeps a Duplicate Copy and flags it.
                    Some(existing) => {
                        let copy = self.create_document(filename, &checksums, tag.as_deref());
                        if let Some(document) = self.documents.get_mut(&copy) {
                            document.duplicate_documents.push(existing);
                        }
                        UploadResult {
                            status: UploadStatus::Duplicate,
                            duplicate_copy: Some(copy),
                            ..stored(existing)
                        }
                    }
                    None => stored(self.create_document(filename, &checksums, tag.as_deref())),
                }
            }
            TaskWork::Version {
                document_id,
                filename,
                checksums,
            } => {
                // Paperless-ngx checks versions for Duplicates too; it keeps them unless told to
                // delete them.
                if self.delete_duplicates {
                    if let Some(existing) = self.find_by_ngx_checksum(&checksums.sha256) {
                        return UploadResult {
                            status: UploadStatus::Duplicate,
                            ..stored(existing)
                        };
                    }
                }
                let modified = self.tick();
                // As in Paperless-ngx 3.x, the outcome names the new version row (its own id, not
                // a Document of its own), not the Document the version was added to.
                let version_row = self.next_document_id;
                match self.documents.get_mut(&document_id) {
                    // The checksum stays the first upload's: `checksum__iexact` cannot find versions.
                    Some(document) => {
                        document.filename = filename;
                        document.modified = modified;
                        document.versions += 1;
                        document.latest_checksum = Some(checksums.sha256);
                        self.next_document_id += 1;
                        stored(version_row)
                    }
                    None => failed(format!("Document {document_id} does not exist")),
                }
            }
        }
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

/// Reads the uploaded file, which counts as sent from then on.
fn read_checksums(path: &Path) -> Result<Checksums, InstanceError> {
    let bytes = std::fs::read(path).map_err(|error| {
        InstanceError::Other(format!("cannot read {}: {error}", path.display()))
    })?;
    if let Some(receiver) = super::sent_bytes::receiver() {
        receiver(bytes.len() as u64);
    }
    Ok(Checksums {
        sha256: hex(&Sha256::digest(&bytes)),
        md5: hex(&Md5::digest(&bytes)),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn stored(document_id: i64) -> UploadResult {
    UploadResult {
        status: UploadStatus::Stored,
        document_id: Some(document_id),
        document_ids: vec![document_id],
        duplicate_copy: None,
        reason: None,
        failure_code: None,
        tag_refused: false,
    }
}

fn pending(task_id: &str) -> UploadResult {
    UploadResult {
        status: UploadStatus::Pending {
            task_id: task_id.to_owned(),
        },
        document_id: None,
        document_ids: Vec::new(),
        duplicate_copy: None,
        reason: None,
        failure_code: None,
        tag_refused: false,
    }
}

fn failed(reason: String) -> UploadResult {
    UploadResult {
        status: UploadStatus::Failed,
        document_id: None,
        document_ids: Vec::new(),
        duplicate_copy: None,
        reason: Some(reason),
        failure_code: None,
        tag_refused: false,
    }
}

#[async_trait]
impl PaperlessAiClient for FakeInstance {
    async fn get_session(&self) -> Result<SessionInfo, InstanceError> {
        if !self.session_delay.is_zero() {
            tokio::time::sleep(self.session_delay).await;
        }
        let state = self.begin(Call::GetSession)?;
        state.require_paperless_ai()?;
        Ok(SessionInfo {
            version: state.version.clone(),
            user: state
                .api_key
                .as_ref()
                .filter(|_| !state.legacy_api_key)
                .map(|_| state.user.clone()),
            archive: Some(ArchiveInfo {
                mode: state.session_mode,
                office_documents: state.office_documents,
            }),
            login: LoginInfo {
                password: !state.password_login_disabled,
                app_sso: state.sso_code.is_some(),
            },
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
        state.require_paperless_ai()?;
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
        state.require_paperless_ai()?;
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

    async fn sign_in_sso(
        &self,
        code: &str,
        verifier: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError> {
        let mut state = self.begin(Call::SignInSso {
            device_name: device_name.to_owned(),
        })?;
        state.require_paperless_ai()?;
        // Used up also by a wrong verifier.
        match state.sso_code.take_if(|(known, _)| known == code) {
            Some((_, expected)) if expected == verifier => Ok(state.issue_token()),
            _ => Err(InstanceError::Unauthorized {
                code: Some(EXPIRED_SSO_CODE.to_owned()),
                message: Some("The sign-in has expired or was already used".to_owned()),
            }),
        }
    }

    async fn upload_document(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError> {
        self.upload_with_key(path, filename, idempotency_key, tag)
            .await
    }

    async fn upload_document_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.version(document_id, path, filename, comment).await
    }

    async fn sign_out(&self) -> Result<(), InstanceError> {
        let mut state = self.begin(Call::SignOut)?;
        state.require_paperless_ai()?;
        state.require_key()?;
        state.api_key = None;
        Ok(())
    }
}

#[async_trait]
impl DocumentList for FakeInstance {
    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError> {
        let state = self.begin(Call::ListDocuments {
            cursor: cursor.map(str::to_owned),
            modified_from: modified_from.map(str::to_owned),
        })?;
        state.require_document_list()?;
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
                sha256: document.latest_checksum.clone().or(document.sha256.clone()),
                original_sha256: document
                    .checksum
                    .clone()
                    .or(document.original_sha256.clone()),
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

#[async_trait]
impl PaperlessNgxClient for FakeInstance {
    async fn connect(&self) -> Result<NgxServer, InstanceError> {
        let mut state = self.begin(Call::NgxConnect)?;
        let Some(api) = state.ngx_api else {
            return Err(InstanceError::NotFound);
        };
        state.require_key()?;
        if api < MIN_API_VERSION {
            return Err(InstanceError::NgxVersionTooOld {
                api_version: api,
                version: Some(state.version.clone()),
            });
        }
        let server = NgxServer {
            api_version: api.min(MAX_API_VERSION),
            server_api_version: api,
            version: Some(state.version.clone()),
        };
        state.agreed_ngx_api = Some(server.api_version);
        Ok(server)
    }

    async fn current_user(&self) -> Result<NgxUser, InstanceError> {
        let state = self.begin(Call::NgxCurrentUser)?;
        if state.ngx_api.is_none() {
            return Err(InstanceError::NotFound);
        }
        state.require_key()?;
        Ok(NgxUser {
            id: state.user.id,
            username: state.user.username.clone(),
            display_name: state.user.display_name.clone(),
        })
    }
}

#[async_trait]
impl InstanceClient for FakeInstance {
    /// What the client agreed on (see [`FakeInstance::upgrade_ngx`]), not what the server now
    /// speaks.
    fn capabilities(&self) -> Capabilities {
        let state = self.state();
        match state.agreed_ngx_api {
            Some(api) => Capabilities::paperless_ngx(api),
            None => state.capabilities(),
        }
    }

    /// Paperless-ngx: asks the server again (recorded as [`Call::NgxConnect`]). Paperless-AI: no
    /// request.
    async fn refresh_capabilities(&self) -> Result<Capabilities, InstanceError> {
        if self.state().ngx_api.is_some() {
            PaperlessNgxClient::connect(self).await?;
        }
        Ok(self.capabilities())
    }

    async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError> {
        self.upload_with_key(file.path, file.filename, file.sha256, file.tag)
            .await
    }

    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError> {
        self.version(document_id, path, filename, comment).await
    }

    fn upload_tasks(&self) -> Option<&dyn UploadTasks> {
        self.state()
            .ngx_api
            .is_some()
            .then_some(self as &dyn UploadTasks)
    }

    async fn find_document_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<i64>, InstanceError> {
        let state = self.begin(Call::FindDocumentByChecksum {
            checksum: checksum.to_owned(),
        })?;
        state.require_key()?;
        Ok(match state.ngx_api {
            Some(_) => state.find_by_ngx_checksum(checksum),
            None if self.stale_checksum_index => None,
            // As if the remote checksum index were current.
            None => state.find_by_checksum(checksum),
        })
    }
}

#[async_trait]
impl UploadTasks for FakeInstance {
    async fn upload_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError> {
        let mut state = self.begin(Call::UploadOutcome {
            task_id: task_id.to_owned(),
        })?;
        state.require_key()?;
        let Some(task) = state.tasks.get_mut(task_id) else {
            return Err(InstanceError::NotFound);
        };
        if let Some(outcome) = &task.outcome {
            return Ok(outcome.clone());
        }
        if task.polls_left > 0 {
            task.polls_left -= 1;
            return Ok(pending(task_id));
        }
        let work = task.work.clone();
        let outcome = state.finish_task(work);
        if let Some(task) = state.tasks.get_mut(task_id) {
            task.outcome = Some(outcome.clone());
        }
        Ok(outcome)
    }
}

/// The calls behind both traits' uploads.
impl FakeInstance {
    async fn upload_with_key(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError> {
        self.in_flight_delay().await;
        let result = self.store_upload(path, filename, idempotency_key, tag);
        if let Ok(UploadResult {
            status: UploadStatus::Pending { task_id },
            ..
        }) = &result
        {
            let mut state = self.state();
            if let Some(consumed) = state.dropped_answers.pop_front() {
                if consumed {
                    if let Some(work) = state.tasks.get(task_id).map(|task| task.work.clone()) {
                        let outcome = state.finish_task(work);
                        if let Some(task) = state.tasks.get_mut(task_id) {
                            task.outcome = Some(outcome);
                        }
                    }
                }
                return Err(InstanceError::Network("connection dropped".to_owned()));
            }
        }
        if result.is_ok() && !self.answer_delay.is_zero() {
            tokio::time::sleep(self.answer_delay).await;
        }
        result
    }

    async fn version(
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
        if !state.capabilities().document_versions {
            return Err(InstanceError::NotSupported(
                "File versions is not supported by this archive backend".to_owned(),
            ));
        }
        if !state.documents.contains_key(&document_id) {
            return Err(InstanceError::NotFound);
        }
        state.check_file_type(filename)?;
        let checksums = read_checksums(path)?;
        if state.ngx_api.is_some() {
            return Ok(state.start_task(TaskWork::Version {
                document_id,
                filename: filename.to_owned(),
                checksums,
            }));
        }
        let sha256 = checksums.sha256;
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
        let fake = FakeInstance::builtin()
            .with_session_archive_mode(ArchiveMode::Paperless)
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

        let first = fake
            .upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: &key,
                tag: None,
            })
            .await
            .unwrap();
        assert_eq!(first.status, UploadStatus::Stored);
        let id = first.document_id.unwrap();
        assert_eq!(first.document_ids, vec![id]);
        let document = fake.document(id).unwrap();
        assert_eq!(document.sha256.as_deref(), Some(key.as_str()));
        assert_eq!(document.original_sha256.as_deref(), Some(key.as_str()));

        let replay = fake
            .upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: &key,
                tag: None,
            })
            .await
            .unwrap();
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
            .upload(&UploadFile {
                path: &file.path,
                filename: "copy.pdf",
                sha256: "another-key",
                tag: None,
            })
            .await
            .unwrap();
        assert_eq!(result.status, UploadStatus::Duplicate);
        assert_eq!(result.document_id, Some(existing));
        assert_eq!(fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn office_files_need_office_documents() {
        let file = TempFile::new("letter.docx", b"docx");
        let off = FakeInstance::builtin();
        assert!(matches!(
            off.upload(&UploadFile {
                path: &file.path,
                filename: "letter.docx",
                sha256: "k",
                tag: None,
            })
            .await,
            Err(InstanceError::UnsupportedFile { .. })
        ));
        let on = FakeInstance::builtin().with_office_documents(true);
        assert_eq!(
            on.upload(&UploadFile {
                path: &file.path,
                filename: "letter.docx",
                sha256: "k",
                tag: None,
            })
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
            fake.upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "k",
                tag: None,
            })
            .await,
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
            fake.upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "k",
                tag: None,
            })
            .await,
            Err(InstanceError::Network("offline".into()))
        );
        assert_eq!(
            fake.upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "k",
                tag: None,
            })
            .await,
            Err(InstanceError::RateLimited {
                retry_after_secs: Some(30)
            })
        );
        // Other kinds are unaffected, and the third upload goes through.
        assert!(fake.list_document_ids().await.is_ok());
        assert_eq!(
            fake.upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "k",
                tag: None,
            })
            .await
            .unwrap()
            .status,
            UploadStatus::Stored
        );
        // Failed calls still count as requests.
        assert_eq!(fake.call_count(CallKind::Upload), 3);
        assert_eq!(fake.documents().len(), 1);
    }

    fn md5(content: &[u8]) -> String {
        hex(&Md5::digest(content))
    }

    /// Asks for the outcome of `task` until it is no longer pending; returns the outcome and how
    /// many polls answered pending.
    async fn wait_for(fake: &FakeInstance, task: &str) -> (UploadResult, u32) {
        let mut pending_polls = 0;
        loop {
            let outcome = fake.upload_outcome(task).await.unwrap();
            if !matches!(outcome.status, UploadStatus::Pending { .. }) {
                return (outcome, pending_polls);
            }
            pending_polls += 1;
            assert!(pending_polls < 100, "the task never finishes");
        }
    }

    fn task_id(result: &UploadResult) -> String {
        match &result.status {
            UploadStatus::Pending { task_id } => task_id.clone(),
            other => panic!("expected pending, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn ngx_capabilities_follow_the_api_version() {
        assert_eq!(
            FakeInstance::ngx(9).capabilities(),
            Capabilities::paperless_ngx(9)
        );
        assert_eq!(
            FakeInstance::ngx(10).capabilities(),
            Capabilities::paperless_ngx(10)
        );
        assert_eq!(
            FakeInstance::builtin().capabilities(),
            Capabilities::BUILTIN_ARCHIVE
        );
    }

    #[tokio::test]
    async fn ngx_task_stays_pending_for_the_configured_polls() {
        let fake = FakeInstance::ngx(10).with_pending_polls(3);
        let file = TempFile::new("scan.pdf", b"scan");
        let answer = fake
            .upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "ignored",
                tag: None,
            })
            .await
            .unwrap();
        let task = task_id(&answer);
        assert!(
            fake.documents().is_empty(),
            "nothing is consumed before the task finishes"
        );

        let (outcome, pending_polls) = wait_for(&fake, &task).await;
        assert_eq!(pending_polls, 3);
        assert_eq!(outcome.status, UploadStatus::Stored);
        let id = outcome.document_id.unwrap();
        assert_eq!(fake.document(id).unwrap().checksum, Some(sha(b"scan")));
        // A finished task keeps its answer.
        assert_eq!(fake.upload_outcome(&task).await.unwrap(), outcome);
        assert_eq!(fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn ngx_task_failure_carries_the_reason() {
        let fake = FakeInstance::ngx(9);
        fake.fail_next_task("Unsupported mime type");
        let file = TempFile::new("scan.pdf", b"scan");
        let task = task_id(
            &fake
                .upload(&UploadFile {
                    path: &file.path,
                    filename: "scan.pdf",
                    sha256: "k",
                    tag: None,
                })
                .await
                .unwrap(),
        );
        let (outcome, _) = wait_for(&fake, &task).await;
        assert_eq!(outcome.status, UploadStatus::Failed);
        assert_eq!(outcome.reason.as_deref(), Some("Unsupported mime type"));
        assert!(fake.documents().is_empty());
    }

    #[tokio::test]
    async fn ngx_unknown_task_is_not_found() {
        let fake = FakeInstance::ngx(10);
        assert_eq!(
            fake.upload_outcome("nope").await,
            Err(InstanceError::NotFound)
        );
    }

    #[tokio::test]
    async fn ngx_2_duplicate_fails_the_task_without_a_new_document() {
        let fake = FakeInstance::ngx(9);
        let existing = fake.add_document(&md5(b"scan"));
        let file = TempFile::new("scan.pdf", b"scan");
        let task = task_id(
            &fake
                .upload(&UploadFile {
                    path: &file.path,
                    filename: "scan.pdf",
                    sha256: "k",
                    tag: None,
                })
                .await
                .unwrap(),
        );
        let (outcome, _) = wait_for(&fake, &task).await;
        assert_eq!(outcome.status, UploadStatus::Duplicate);
        assert_eq!(outcome.document_id, Some(existing));
        assert_eq!(outcome.duplicate_copy, None);
        assert_eq!(fake.documents().len(), 1);
    }

    #[tokio::test]
    async fn ngx_3_duplicate_keeps_a_flagged_duplicate_copy() {
        let fake = FakeInstance::ngx(10);
        let existing = fake.add_document(&sha(b"scan"));
        let file = TempFile::new("scan.pdf", b"scan");
        let task = task_id(
            &fake
                .upload(&UploadFile {
                    path: &file.path,
                    filename: "scan.pdf",
                    sha256: "k",
                    tag: None,
                })
                .await
                .unwrap(),
        );
        let (outcome, _) = wait_for(&fake, &task).await;
        assert_eq!(outcome.status, UploadStatus::Duplicate);
        assert_eq!(outcome.document_id, Some(existing));
        let copy = outcome.duplicate_copy.expect("3.x keeps a Duplicate Copy");
        assert_eq!(
            fake.document(copy).unwrap().duplicate_documents,
            vec![existing]
        );
        assert_eq!(fake.documents().len(), 2);
    }

    #[tokio::test]
    async fn ngx_has_no_idempotency_key() {
        let fake = FakeInstance::ngx(10);
        let file = TempFile::new("scan.pdf", b"scan");
        let first = fake
            .upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "same",
                tag: None,
            })
            .await
            .unwrap();
        let second = fake
            .upload(&UploadFile {
                path: &file.path,
                filename: "scan.pdf",
                sha256: "same",
                tag: None,
            })
            .await
            .unwrap();
        assert_ne!(task_id(&first), task_id(&second));
        assert_eq!(fake.idempotent_replays(), 0);
    }

    #[tokio::test]
    async fn ngx_checksum_lookup_uses_md5_on_2_and_sha256_on_3() {
        let ngx2 = FakeInstance::ngx(9);
        let file = TempFile::new("scan.pdf", b"scan");
        let task = task_id(
            &ngx2
                .upload(&UploadFile {
                    path: &file.path,
                    filename: "scan.pdf",
                    sha256: "k",
                    tag: None,
                })
                .await
                .unwrap(),
        );
        let id = wait_for(&ngx2, &task).await.0.document_id.unwrap();
        assert_eq!(
            ngx2.find_document_by_checksum(&md5(b"scan")).await,
            Ok(Some(id))
        );
        assert_eq!(
            ngx2.find_document_by_checksum(&md5(b"scan").to_uppercase())
                .await,
            Ok(Some(id)),
            "checksum__iexact ignores case"
        );
        assert_eq!(
            ngx2.find_document_by_checksum(&sha(b"scan")).await,
            Ok(None)
        );

        let ngx3 = FakeInstance::ngx(10);
        let first = ngx3.add_document(&sha(b"scan"));
        ngx3.add_document(&sha(b"other"));
        assert_eq!(
            ngx3.find_document_by_checksum(&sha(b"scan")).await,
            Ok(Some(first))
        );
        assert_eq!(
            ngx3.find_document_by_checksum(&sha(b"none")).await,
            Ok(None)
        );
        assert_eq!(ngx3.call_count(CallKind::FindDocumentByChecksum), 2);
    }

    #[tokio::test]
    async fn builtin_checksum_lookup_answers_like_the_index() {
        let fake = FakeInstance::builtin();
        let id = fake.add_document(&sha(b"scan"));
        assert_eq!(
            fake.find_document_by_checksum(&sha(b"scan")).await,
            Ok(Some(id))
        );
    }

    #[tokio::test]
    async fn ngx_document_versions_only_on_api_10() {
        let ngx2 = FakeInstance::ngx(9);
        let id = ngx2.add_document(&md5(b"v1"));
        let file = TempFile::new("scan.pdf", b"v2");
        assert!(matches!(
            ngx2.upload_version(id, &file.path, "scan.pdf", "c").await,
            Err(InstanceError::NotSupported(_))
        ));

        let ngx3 = FakeInstance::ngx(10).with_pending_polls(1);
        let id = ngx3.add_document(&sha(b"v1"));
        let task = task_id(
            &ngx3
                .upload_version(id, &file.path, "scan.pdf", "c")
                .await
                .unwrap(),
        );
        let (outcome, pending_polls) = wait_for(&ngx3, &task).await;
        assert_eq!(pending_polls, 1);
        // The version row, as Paperless-ngx 3.x names it; it is no Document of its own.
        let version_row = outcome.document_id.unwrap();
        assert_ne!(version_row, id);
        assert_eq!(ngx3.document(version_row), None);
        assert_eq!(outcome.status, UploadStatus::Stored);
        let document = ngx3.document(id).unwrap();
        assert_eq!(document.versions, 2);
        // `checksum__iexact` finds only the first upload, not the new version.
        assert_eq!(document.checksum, Some(sha(b"v1")));
        assert_eq!(ngx3.find_document_by_checksum(&sha(b"v2")).await, Ok(None));
        assert_eq!(
            ngx3.upload_version(999, &file.path, "scan.pdf", "c").await,
            Err(InstanceError::NotFound)
        );
    }

    #[tokio::test]
    async fn only_ngx_has_upload_tasks_and_ngx_no_paperless_ai_calls() {
        assert!(FakeInstance::builtin().upload_tasks().is_none());
        assert!(FakeInstance::ngx(9).upload_tasks().is_some());
        let ngx = FakeInstance::ngx(10);
        assert_eq!(ngx.get_session().await, Err(InstanceError::NotFound));
        assert_eq!(
            PaperlessAiClient::sign_out(&ngx).await,
            Err(InstanceError::NotFound)
        );
    }

    #[tokio::test]
    async fn ngx_lists_checksums_from_api_10() {
        assert!(matches!(
            FakeInstance::ngx(9).list_documents(None, None).await,
            Err(InstanceError::NotSupported(_))
        ));
        let ngx = FakeInstance::ngx(10);
        let id = ngx.add_document("abc");
        let page = ngx.list_documents(None, None).await.unwrap();
        assert_eq!(page.results[0].original_sha256.as_deref(), Some("abc"));
        assert_eq!(ngx.list_document_ids().await, Ok(vec![id]));
    }

    #[tokio::test]
    async fn works_behind_a_trait_object() {
        let client: std::sync::Arc<dyn PaperlessAiClient> =
            std::sync::Arc::new(FakeInstance::builtin());
        assert_eq!(client.get_session().await.unwrap().version, "4.9.0");
        // The sync engine sees the fake through its own trait.
        let shared: std::sync::Arc<dyn InstanceClient> =
            std::sync::Arc::new(FakeInstance::builtin());
        assert_eq!(shared.capabilities(), Capabilities::BUILTIN_ARCHIVE);
    }
}
