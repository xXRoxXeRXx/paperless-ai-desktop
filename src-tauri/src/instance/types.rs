//! What the Instance answers. Field names follow the Paperless-AI API (camelCase JSON), so the
//! HTTP client can deserialize the answers directly. A Paperless-ngx client maps its answers onto
//! the same types.

use serde::{Deserialize, Serialize};

/// The archive mode of an Instance, from `GET /api/session` → `archive.mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArchiveMode {
    /// Built-in Archive: the Instance stores the Documents itself.
    Builtin,
    /// Companion Mode: the Documents live in Paperless-ngx.
    Paperless,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInfo {
    pub mode: ArchiveMode,
    /// Office files (`.docx`, `.xlsx`, …) can be uploaded (FR-11).
    #[serde(default)]
    pub office_documents: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUser {
    pub id: i64,
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

/// The answer of `GET /api/session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    /// The Paperless-AI version, e.g. `4.9.0`.
    pub version: String,
    /// The user of the API Key; `None` without a valid key.
    #[serde(default)]
    pub user: Option<SessionUser>,
    /// `None` while the archive of the Instance is not set up.
    pub archive: Option<ArchiveInfo>,
    #[serde(default)]
    pub login: LoginInfo,
}

/// How the Instance lets users sign in, from `GET /api/session` → `login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LoginInfo {
    /// With username and password.
    pub password: bool,
    /// Apps can use single sign-on: from 4.10, once an administrator has allowed an address.
    pub app_sso: bool,
}

impl Default for LoginInfo {
    fn default() -> Self {
        LoginInfo {
            password: true,
            app_sso: false,
        }
    }
}

/// Whether the app offers single sign-on for an Instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SingleSignOnOffer {
    /// The Instance does not offer it to apps.
    NotOffered,
    /// The Instance offers it, but the address is a name without encryption.
    NeedsHttps,
    Offered,
}

/// The answer of `POST /api/auth/token`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SignInResult {
    /// Signed in: `token` is the new API Key, shown only this once.
    Token {
        token: String,
        key_id: i64,
        user: SessionUser,
    },
    /// The Account uses two-factor authentication: send the code with this ticket.
    TwoFactor { ticket: String },
}

/// `results[].status` of an upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UploadStatus {
    /// Built-in Archive: stored as a new Document (or Document Version).
    Stored,
    /// Built-in Archive: the Library already holds this content.
    Duplicate,
    /// The Instance refused the file.
    Rejected,
    /// Storing the file failed.
    Failed,
    /// Received and being stored in the background.
    Queued,
    /// Paperless-ngx: accepted as the task `task_id`; ask
    /// [`UploadTasks::upload_outcome`](super::UploadTasks::upload_outcome) for the outcome.
    /// Never sent by Paperless-AI.
    Pending { task_id: String },
}

/// One entry of `results` of an upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadResult {
    pub status: UploadStatus,
    /// The Document that holds the file (the first one when the file was split).
    #[serde(default)]
    pub document_id: Option<i64>,
    /// Every Document made from the file, when it was split at separator pages.
    #[serde(default)]
    pub document_ids: Vec<i64>,
    /// Paperless-ngx ≥ 3.0 with a [`UploadStatus::Duplicate`]: the Duplicate Copy it kept anyway
    /// (flagged in its `duplicate_documents`), while `document_id` names the existing Document.
    #[serde(default)]
    pub duplicate_copy: Option<i64>,
    /// Why the file was rejected or failed: the Instance's own message.
    #[serde(default)]
    pub reason: Option<String>,
    /// Why it failed when the Instance sent no message of its own (e.g. Paperless-ngx cancelled
    /// the task); the frontend translates it. Never part of an answer's JSON.
    #[serde(default, skip_serializing)]
    pub failure_code: Option<crate::failure::FailureCode>,
    /// The file was uploaded without its tag, because the user may not view or create tags on the
    /// Instance. Never part of an answer's JSON.
    #[serde(default, skip_serializing)]
    pub tag_refused: bool,
}

/// Which checksum an Instance keeps of a Document's original, for looking it up before an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChecksumKind {
    /// Paperless-AI Built-in Archive and Paperless-ngx ≥ 3.0.
    Sha256,
    /// Paperless-ngx 2.x.
    Md5,
    /// No lookup by checksum is possible.
    None,
}

/// What an Instance offers the sync engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// A changed Local File can become a Document Version of its Linked Document.
    pub document_versions: bool,
    /// The checksum [`InstanceClient::find_document_by_checksum`](super::InstanceClient::find_document_by_checksum)
    /// expects.
    pub checksum: ChecksumKind,
    /// Uploads land in one of the user's Libraries (Paperless-AI only).
    pub libraries: bool,
}

impl Capabilities {
    /// A Paperless-AI Instance with the Built-in Archive.
    pub const BUILTIN_ARCHIVE: Capabilities = Capabilities {
        document_versions: true,
        checksum: ChecksumKind::Sha256,
        libraries: true,
    };

    /// A Paperless-ngx Instance speaking `api_version`: Document Versions and SHA-256 from API 10
    /// (3.0), MD5 before.
    pub fn paperless_ngx(api_version: u32) -> Capabilities {
        let current = api_version >= 10;
        Capabilities {
            document_versions: current,
            checksum: if current {
                ChecksumKind::Sha256
            } else {
                ChecksumKind::Md5
            },
            libraries: false,
        }
    }
}

/// One Document of `GET /api/documents`, with the fields the remote checksum index needs.
/// The checksums are `null` when the Instance keeps no files of its own (#1080).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRow {
    pub id: i64,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub original_sha256: Option<String>,
    pub modified: String,
}

/// One page of `GET /api/documents`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPage {
    pub results: Vec<DocumentRow>,
    /// Pass it as `cursor` for the next page; `None` on the last page.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_deserializes_from_the_api_shape() {
        let session: SessionInfo = serde_json::from_str(
            r#"{"authenticated":true,"version":"4.9.0",
                "user":{"id":3,"username":"anna","role":"member","displayName":null,"avatarUrl":null},
                "archive":{"mode":"paperless","label":"Paperless-ngx","officeDocuments":true}}"#,
        )
        .unwrap();
        assert_eq!(session.version, "4.9.0");
        assert_eq!(session.user.unwrap().id, 3);
        assert_eq!(
            session.archive,
            Some(ArchiveInfo {
                mode: ArchiveMode::Paperless,
                office_documents: true
            })
        );

        let unset: SessionInfo =
            serde_json::from_str(r#"{"version":"4.9.0","archive":null}"#).unwrap();
        assert_eq!(unset.archive, None);
        assert_eq!(unset.user, None);
    }

    #[test]
    fn upload_result_deserializes_the_built_in_archive_answer() {
        let stored: UploadResult = serde_json::from_str(
            r#"{"filename":"a.pdf","status":"stored","documentId":7,"documentIds":[7,8]}"#,
        )
        .unwrap();
        assert_eq!(stored.status, UploadStatus::Stored);
        assert_eq!(stored.document_id, Some(7));
        assert_eq!(stored.document_ids, vec![7, 8]);

        // The app never uploads to a Paperless-AI that forwards to Paperless-ngx.
        assert!(serde_json::from_str::<UploadResult>(
            r#"{"filename":"a.pdf","status":"forwarded","taskId":"t-1"}"#
        )
        .is_err());
    }

    #[test]
    fn pending_status_carries_the_task_id() {
        let pending = UploadStatus::Pending {
            task_id: "t-1".into(),
        };
        assert_ne!(pending, UploadStatus::Queued);
        assert!(matches!(pending, UploadStatus::Pending { ref task_id } if task_id == "t-1"));
    }

    #[test]
    fn capabilities_per_kind_of_instance() {
        assert_eq!(
            Capabilities::paperless_ngx(9),
            Capabilities {
                document_versions: false,
                checksum: ChecksumKind::Md5,
                libraries: false
            }
        );
        assert_eq!(
            Capabilities::paperless_ngx(10),
            Capabilities {
                document_versions: true,
                checksum: ChecksumKind::Sha256,
                libraries: false
            }
        );
    }

    #[test]
    fn document_page_deserializes_with_null_checksums() {
        let page: DocumentPage = serde_json::from_str(
            r#"{"count":null,"results":[{"id":1,"title":"x","sha256":null,"original_sha256":null,
                "modified":"2026-12-01T10:00:00.000Z"}],"nextCursor":null}"#,
        )
        .unwrap();
        assert_eq!(page.results[0].sha256, None);
        assert_eq!(page.next_cursor, None);
    }
}
