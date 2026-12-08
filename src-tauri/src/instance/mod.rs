//! The Instance behind two traits: [`InstanceClient`], the calls the sync engine makes to either kind
//! of Instance, and [`PaperlessAiClient`], the Paperless-AI-only calls for the session, signing in
//! and the remote checksum index.
//!
//! The sync engine depends only on [`InstanceClient`] (FR-30). Tests use [`FakeInstance`]; the app
//! uses the HTTP implementation. For a Paperless-AI Instance only its `/api/*` is used (ADR-0001);
//! a Paperless-ngx Instance is reached through its own REST API (ADR-0004).

pub mod address;
pub mod connect;
mod error;
pub mod fake;
pub mod http;
mod kind;
pub mod ngx;
mod types;

pub use error::InstanceError;
pub use fake::FakeInstance;
pub use http::HttpInstanceClient;
pub use kind::InstanceKind;
pub use ngx::NgxInstanceClient;
pub use types::{
    ArchiveInfo, ArchiveMode, Capabilities, ChecksumKind, DocumentPage, DocumentRow, SessionInfo,
    SessionUser, SignInResult, UploadResult, UploadStatus,
};

use async_trait::async_trait;
use std::path::Path;

/// The comment every Document Version uploaded by this client carries.
pub const VERSION_COMMENT: &str = "Updated by Paperless-AI Desktop";

/// The calls the sync engine makes, for both kinds of Instance.
#[async_trait]
pub trait InstanceClient: Send + Sync {
    /// What the Instance offers: Document Versions, the checksum kind, Libraries.
    fn capabilities(&self) -> Capabilities;

    /// Uploads the file at `path` as `filename`, and nothing else: the Instance picks the user's
    /// default Library (Paperless-AI) or leaves every field to its own rules (Paperless-ngx).
    ///
    /// Paperless-AI: `POST /api/documents/upload` with the header `Idempotency-Key`. Paperless-ngx
    /// has no such header and ignores `idempotency_key`; it answers [`UploadStatus::Pending`].
    async fn upload(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
    ) -> Result<UploadResult, InstanceError>;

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

    /// The outcome of the upload that answered [`UploadStatus::Pending`] with `task_id`; still
    /// `Pending` while Paperless-ngx is working on it. A Paperless-AI Instance never answers
    /// `Pending` and refuses this call with [`InstanceError::NotSupported`].
    async fn upload_outcome(&self, task_id: &str) -> Result<UploadResult, InstanceError>;

    /// The lowest id of a Document whose original has `checksum` (of the kind
    /// [`Capabilities::checksum`] names), or `None`. Paperless-AI answers from the local remote
    /// checksum index, Paperless-ngx with a request.
    async fn find_document_by_checksum(&self, checksum: &str)
        -> Result<Option<i64>, InstanceError>;
}

/// The calls only a Paperless-AI Instance has: session, signing in and out, and the Document
/// list the remote checksum index is built from.
#[async_trait]
pub trait PaperlessAiClient: InstanceClient {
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

    /// `DELETE /api/auth/token`: revokes the API Key the client uses.
    async fn sign_out(&self) -> Result<(), InstanceError>;

    /// `GET /api/documents?limit=250&count=false`, keyset-paged from `cursor`, optionally only the
    /// Documents modified at or after `modified_from`.
    async fn list_documents(
        &self,
        cursor: Option<&str>,
        modified_from: Option<&str>,
    ) -> Result<DocumentPage, InstanceError>;

    /// `GET /api/documents/ids`: the ids of every Document the API Key can read, ascending.
    async fn list_document_ids(&self) -> Result<Vec<i64>, InstanceError>;
}

/// The calls only a Paperless-ngx Instance has: negotiating the API version and reading the user
/// an API Token belongs to.
#[async_trait]
pub trait PaperlessNgxClient: InstanceClient {
    /// Negotiates the API version and reads the Paperless-ngx version (`GET /api/ui_settings/`).
    async fn connect(&self) -> Result<ngx::NgxServer, InstanceError>;

    /// The user the configured API Token belongs to (`GET /api/ui_settings/`).
    async fn current_user(&self) -> Result<ngx::NgxUser, InstanceError>;
}
