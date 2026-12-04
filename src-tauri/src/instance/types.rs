//! What the Instance answers. Field names follow the Paperless-AI API (camelCase JSON), so the
//! HTTP client can deserialize the answers directly.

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Companion Mode: handed to Paperless-ngx; the outcome is unknown (#1081).
    Forwarded,
    /// Received and being stored in the background.
    Queued,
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
    /// Companion Mode: the Paperless-ngx task id.
    #[serde(default)]
    pub task_id: Option<String>,
    /// Why the file was rejected or failed.
    #[serde(default)]
    pub reason: Option<String>,
}

/// One Document of `GET /api/documents`, with the fields the remote checksum index needs.
/// The checksums are `null` in Companion Mode (#1080).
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
    fn upload_result_deserializes_both_modes() {
        let stored: UploadResult = serde_json::from_str(
            r#"{"filename":"a.pdf","status":"stored","documentId":7,"documentIds":[7,8]}"#,
        )
        .unwrap();
        assert_eq!(stored.status, UploadStatus::Stored);
        assert_eq!(stored.document_id, Some(7));
        assert_eq!(stored.document_ids, vec![7, 8]);

        let forwarded: UploadResult =
            serde_json::from_str(r#"{"filename":"a.pdf","status":"forwarded","taskId":"t-1"}"#)
                .unwrap();
        assert_eq!(forwarded.status, UploadStatus::Forwarded);
        assert_eq!(forwarded.document_id, None);
        assert_eq!(forwarded.task_id.as_deref(), Some("t-1"));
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
