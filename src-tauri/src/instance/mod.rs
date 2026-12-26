//! The Instance behind its traits: [`InstanceClient`], the calls the sync engine makes to either
//! kind of Instance, [`UploadTasks`] for the Instances that answer uploads with a task, and the
//! calls only one kind has: [`PaperlessAiClient`] (the Paperless-AI API) and [`PaperlessNgxClient`].
//!
//! The sync engine depends only on [`InstanceClient`] (FR-30). Tests use [`FakeInstance`]; the app
//! uses the HTTP implementation. For a Paperless-AI Instance only its `/api/*` is used (ADR-0001);
//! a Paperless-ngx Instance is reached through its own REST API (ADR-0004).

pub mod address;
pub mod client_certificate;
pub mod connect;
mod connection;
mod error;
pub mod fake;
pub mod http;
mod kind;
mod local_only;
#[cfg(test)]
pub(crate) mod mutual_tls;
pub mod ngx;
pub mod options;
pub mod proxy_headers;
mod sent_bytes;
pub(crate) mod transport;
mod types;

pub use client_certificate::{CertificateProblem, ClientCertificate};
pub use connection::{ConnectionSecrets, ConnectionSettings, ProxyHeader};
pub use error::InstanceError;
pub use fake::FakeInstance;
pub use http::HttpInstanceClient;
pub use kind::InstanceKind;
pub use ngx::NgxInstanceClient;
pub use sent_bytes::{report_sent_bytes, SentBytes};
pub use types::{
    ArchiveInfo, ArchiveMode, Capabilities, ChecksumKind, DocumentPage, DocumentRow, LoginInfo,
    SessionInfo, SessionUser, SignInResult, SingleSignOnOffer, UploadResult, UploadStatus,
};

use async_trait::async_trait;
use std::path::Path;

/// The comment every Document Version uploaded by this client carries.
pub const VERSION_COMMENT: &str = "Updated by Paperless-AI Desktop";

/// The Instance's error code for a one-time code of a single sign-on that expired or was used.
pub const EXPIRED_SSO_CODE: &str = "invalid_code";

/// The Local File an upload sends: where it is, the name it is sent as, and the SHA-256 of the
/// content that was hashed before the upload. What a client does with the hash is its own
/// business: the Paperless-AI client sends it as `Idempotency-Key`. The new Document gets the tag
/// named `tag`, which is created when the Instance has none of that name.
#[derive(Debug, Clone, Copy)]
pub struct UploadFile<'a> {
    pub path: &'a Path,
    pub filename: &'a str,
    pub sha256: &'a str,
    pub tag: Option<&'a str>,
}

/// The calls the sync engine makes, for both kinds of Instance (ADR-0005: none of them is shaped
/// by one kind of Instance).
#[async_trait]
pub trait InstanceClient: Send + Sync {
    /// What the Instance offers: Document Versions, the checksum kind, Libraries.
    fn capabilities(&self) -> Capabilities;

    /// Asks the Instance again what it offers, for an Instance that may have changed since the
    /// client last asked (a Paperless-ngx server upgraded from 2.x to 3.x while the app runs), and
    /// answers the new [`Self::capabilities`]. On failure the earlier ones stay. The default
    /// answers [`Self::capabilities`] without a request.
    async fn refresh_capabilities(&self) -> Result<Capabilities, InstanceError> {
        Ok(self.capabilities())
    }

    /// Uploads `file` with its tag, and nothing else: the Instance picks the user's default Library
    /// (Paperless-AI) or leaves every field to its own rules (Paperless-ngx). An Instance that
    /// stores the file in the background answers [`UploadStatus::Pending`]; its outcome comes from
    /// [`Self::upload_tasks`]. A tag the user may not set does not fail the upload
    /// ([`UploadResult::tag_refused`]). [`InstanceError::NotSent`] when it failed before the file was
    /// sent.
    async fn upload(&self, file: &UploadFile<'_>) -> Result<UploadResult, InstanceError>;

    /// The file at `path` becomes a new Document Version of `document_id`. Only when
    /// [`Capabilities::document_versions`]; otherwise [`InstanceError::NotSupported`]. A deleted
    /// Document gives [`InstanceError::NotFound`].
    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError>;

    /// Where the outcome of an upload that answered [`UploadStatus::Pending`] comes from: `Some`
    /// for an Instance that works on uploads as tasks (Paperless-ngx), `None` for one that answers
    /// every upload at once (Paperless-AI).
    fn upload_tasks(&self) -> Option<&dyn UploadTasks> {
        None
    }

    /// The lowest id of a Document whose original has `checksum` (of the kind
    /// [`Capabilities::checksum`] names), or `None`.
    async fn find_document_by_checksum(&self, checksum: &str)
        -> Result<Option<i64>, InstanceError>;
}

/// The uploads an Instance works on as tasks (Paperless-ngx), from
/// [`InstanceClient::upload_tasks`].
#[async_trait]
pub trait UploadTasks: Send + Sync {
    /// The outcome of the upload that answered [`UploadStatus::Pending`] with `task_id`; still
    /// `Pending` while the Instance is working on it.
    async fn upload_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError>;
}

/// The Document list the remote checksum index is built from ([`crate::remote_index`]).
#[async_trait]
pub trait DocumentList: Send + Sync {
    /// One page of the Documents the credentials can read, from `cursor`, optionally only those
    /// modified at or after `modified_from`. A Paperless-ngx Instance lists checksums from 3.0
    /// (API 10); before, this is [`InstanceError::NotSupported`].
    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError>;

    /// The ids of every Document the credentials can read, ascending.
    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError>;
}

/// The Paperless-AI API: session, signing in and out, uploads, and the Document list
/// ([`DocumentList`]). The sync engine reaches it through
/// [`crate::remote_index::PaperlessAiInstance`], which answers checksum lookups from that index.
#[async_trait]
pub trait PaperlessAiClient: DocumentList {
    /// `GET /api/session`: version, signed-in user and archive mode. Works without an API Key.
    async fn get_session(&self) -> Result<SessionInfo, InstanceError>;

    /// `POST /api/auth/token` with username and password, and the two-factor code if the user
    /// already has it. Without a code, an Account with two-factor authentication answers
    /// [`SignInResult::TwoFactor`].
    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
        code: Option<&str>,
    ) -> Result<SignInResult, InstanceError>;

    /// `POST /api/auth/token` with the ticket of a [`SignInResult::TwoFactor`] answer and the code.
    async fn sign_in_ticket(
        &self,
        ticket: &str,
        code: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError>;

    /// `POST /api/auth/token` with the one-time code of a single sign-on and the PKCE `verifier` it
    /// belongs to (from 4.10). A code that expired or was used is [`InstanceError::Unauthorized`] with
    /// the code [`EXPIRED_SSO_CODE`].
    async fn sign_in_sso(
        &self,
        code: &str,
        verifier: &str,
        device_name: &str,
    ) -> Result<SignInResult, InstanceError>;

    /// `DELETE /api/auth/token`: revokes the API Key the client uses.
    async fn sign_out(&self) -> Result<(), InstanceError>;

    /// `POST /api/documents/upload` with only the file and its `tag`, and `idempotency_key` as the
    /// header `Idempotency-Key`: a repeated key replays the first answer, whatever the tag.
    async fn upload_document(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
        tag: Option<&str>,
    ) -> Result<UploadResult, InstanceError>;

    /// `POST /api/documents/{document_id}/versions` with `comment` and the file.
    async fn upload_document_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError>;
}

/// The calls only a Paperless-ngx Instance has: negotiating the API version and reading the user
/// an API Token belongs to. The sync engine reaches it through
/// [`crate::remote_index::PaperlessNgxInstance`], which answers many checksum lookups from the
/// remote checksum index.
#[async_trait]
pub trait PaperlessNgxClient: InstanceClient + DocumentList {
    /// Negotiates the API version and reads the Paperless-ngx version (`GET /api/ui_settings/`).
    async fn connect(&self) -> Result<ngx::NgxServer, InstanceError>;

    /// The user the configured API Token belongs to (`GET /api/ui_settings/`).
    async fn current_user(&self) -> Result<ngx::NgxUser, InstanceError>;
}
