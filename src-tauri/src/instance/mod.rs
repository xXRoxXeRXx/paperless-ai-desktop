//! The Paperless-AI API of an Instance, behind the [`InstanceClient`] trait.
//!
//! The sync engine depends only on this trait (FR-30). Tests use [`FakeInstance`]; the app uses the
//! HTTP implementation. Only the Instance's `/api/*` is used, never Paperless-ngx (ADR-0001).

pub mod address;
pub mod connect;
mod error;
pub mod fake;
pub mod http;
mod kind;
mod types;

pub use error::InstanceError;
pub use fake::FakeInstance;
pub use http::HttpInstanceClient;
pub use kind::InstanceKind;
pub use types::{
    ArchiveInfo, ArchiveMode, DocumentPage, DocumentRow, SessionInfo, SessionUser, SignInResult,
    UploadResult, UploadStatus,
};

use async_trait::async_trait;
use std::path::Path;

/// The calls the client makes to an Instance.
#[async_trait]
pub trait InstanceClient: Send + Sync {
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

    /// `POST /api/documents/upload` with the file at `path` sent as `filename`, and the header
    /// `Idempotency-Key`. No other fields: the Instance picks the user's default Library.
    async fn upload(
        &self,
        path: &Path,
        filename: &str,
        idempotency_key: &str,
    ) -> Result<UploadResult, InstanceError>;

    /// `POST /api/documents/:id/versions`: the file at `path` becomes a new Document Version of
    /// `document_id`. Built-in Archive only.
    async fn upload_version(
        &self,
        document_id: i64,
        path: &Path,
        filename: &str,
        comment: &str,
    ) -> Result<UploadResult, InstanceError>;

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
