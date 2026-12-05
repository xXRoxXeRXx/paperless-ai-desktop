//! The one place that decides what to do with a Local File (ADR-0003, ADR-0004, FR-20, FR-22).
//!
//! The rules, in order:
//! 1. `Skip` when this client already uploaded this content for the Local File
//!    (`last_uploaded_sha256`), or the file is `synchronized` / `duplicate` with the same hash.
//! 2. `MarkDuplicate` when the Instance already holds a Document with this content: the checksum
//!    lookup answers by SHA-256 (Built-in Archive: the remote checksum index; Paperless-ngx 3.x: a
//!    request) or by MD5 (Paperless-ngx 2.x: a request). The lookup is made only for a file that
//!    would otherwise be uploaded. An Instance without a lookup ([`ChecksumKind::None`]) skips it.
//! 3. `UploadNew` without a Linked Document.
//! 4. With a Linked Document (the content changed): `UploadVersion` when the Instance has Document
//!    Versions, otherwise `UploadNew` (Paperless-ngx 2.x; Companion Mode until US-016).
//!
//! A failed lookup is returned as the error: the caller postpones the file and never uploads it.

use crate::db::local_files::{LocalFile, LocalFileState};
use crate::instance::{Capabilities, ChecksumKind, InstanceError};
use std::future::Future;

/// What to do with a Local File.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing: the Instance already has this content from this Local File.
    Skip,
    /// Record a Duplicate of this Document without uploading.
    MarkDuplicate(i64),
    /// Upload as a new Document.
    UploadNew,
    /// Upload as a new Document Version of the Linked Document.
    UploadVersion(i64),
}

/// The hashes of a Local File's current content (lowercase hex).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checksums<'a> {
    /// The identity of the content.
    pub sha256: &'a str,
    /// Only for an Instance that looks Documents up by MD5.
    pub md5: Option<&'a str>,
}

impl<'a> Checksums<'a> {
    /// The checksum the lookup of an Instance with `kind` takes; `None` when it has no lookup
    /// (or the MD5 it needs is missing).
    pub fn for_lookup(&self, kind: ChecksumKind) -> Option<&'a str> {
        match kind {
            ChecksumKind::Sha256 => Some(self.sha256),
            ChecksumKind::Md5 => self.md5,
            ChecksumKind::None => None,
        }
    }
}

/// Decides the action for a Local File.
///
/// - `row`: the file's `local_files` row, `None` for a file not recorded yet.
/// - `checksums`: the hashes of the file's current content.
/// - `capabilities`: what the Instance offers (lookup checksum, Document Versions).
/// - `lookup`: [`InstanceClient::find_document_by_checksum`](crate::instance::InstanceClient::find_document_by_checksum)
///   or a stand-in; answers the id of a Document with the given checksum. Called at most once,
///   and only when the file would otherwise be uploaded.
pub async fn decide<F, Fut>(
    row: Option<&LocalFile>,
    checksums: Checksums<'_>,
    capabilities: Capabilities,
    lookup: F,
) -> Result<Action, InstanceError>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<Option<i64>, InstanceError>>,
{
    if let Some(row) = row {
        let sha256 = Some(checksums.sha256);
        let uploaded_already = row.last_uploaded_sha256.as_deref() == sha256;
        let settled = matches!(
            row.state,
            LocalFileState::Synchronized | LocalFileState::Duplicate
        ) && row.sha256.as_deref() == sha256;
        if uploaded_already || settled {
            return Ok(Action::Skip);
        }
    }
    if let Some(checksum) = checksums.for_lookup(capabilities.checksum) {
        if let Some(document_id) = lookup(checksum.to_owned()).await? {
            return Ok(Action::MarkDuplicate(document_id));
        }
    }
    Ok(match row.and_then(|row| row.linked_document_id) {
        None => Action::UploadNew,
        Some(document_id) if capabilities.document_versions => Action::UploadVersion(document_id),
        Some(_) => Action::UploadNew,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const OLD: &str = "old-hash";
    const NEW: &str = "new-hash";
    const NEW_MD5: &str = "new-md5";
    const IN_ARCHIVE: i64 = 42;
    const LINKED: i64 = 7;

    /// How a test row looks; `None` means no row at all.
    #[derive(Clone, Copy)]
    struct Row {
        state: LocalFileState,
        sha256: Option<&'static str>,
        linked: Option<i64>,
        last_uploaded: Option<&'static str>,
    }

    const fn row(
        state: LocalFileState,
        sha256: Option<&'static str>,
        linked: Option<i64>,
        last_uploaded: Option<&'static str>,
    ) -> Option<Row> {
        Some(Row {
            state,
            sha256,
            linked,
            last_uploaded,
        })
    }

    fn local_file(row: Row) -> LocalFile {
        LocalFile {
            id: 1,
            watched_folder_id: 1,
            relative_path: "scan.pdf".into(),
            size: 10,
            mtime: 1,
            sha256: row.sha256.map(str::to_owned),
            md5: None,
            state: row.state,
            linked_document_id: row.linked,
            last_uploaded_sha256: row.last_uploaded.map(str::to_owned),
            task_id: None,
            failure_reason: None,
            attempts: 0,
            next_attempt_at: None,
            updated_at: 1,
            task_sha256: None,
            task_started_at: None,
            task_version_of: None,
            duplicate_copy_document_id: None,
            upload_started_sha256: None,
        }
    }

    use Action::{MarkDuplicate, Skip, UploadNew, UploadVersion};
    use LocalFileState::{Duplicate, Failed, Pending, Synchronized};

    /// Companion Mode until US-016 removes it: no lookup, no Document Versions.
    const COMPANION: Capabilities = Capabilities {
        document_versions: false,
        checksum: ChecksumKind::None,
        libraries: false,
    };

    struct Case {
        name: &'static str,
        row: Option<Row>,
        /// The SHA-256 of the current content (its MD5 is always [`NEW_MD5`]).
        sha256: &'static str,
        /// Whether the Instance holds a Document with this content.
        in_archive: bool,
        /// Built-in Archive and Paperless-ngx 3.x (SHA-256 lookup, Document Versions).
        builtin_ngx3: Action,
        /// Paperless-ngx 2.x (MD5 lookup, no Document Versions).
        ngx2: Action,
        companion: Action,
    }

    #[rustfmt::skip]
    const CASES: &[Case] = &[
        // Skip
        Case { name: "content this client already uploaded",
            row: row(Pending, Some(NEW), Some(LINKED), Some(NEW)), sha256: NEW, in_archive: true,
            builtin_ngx3: Skip, ngx2: Skip, companion: Skip },
        Case { name: "uploaded already, even after a failed attempt",
            row: row(Failed, None, Some(LINKED), Some(NEW)), sha256: NEW, in_archive: false,
            builtin_ngx3: Skip, ngx2: Skip, companion: Skip },
        Case { name: "synchronized with the same hash",
            row: row(Synchronized, Some(NEW), None, None), sha256: NEW, in_archive: true,
            builtin_ngx3: Skip, ngx2: Skip, companion: Skip },
        Case { name: "duplicate with the same hash",
            row: row(Duplicate, Some(NEW), Some(IN_ARCHIVE), None), sha256: NEW, in_archive: true,
            builtin_ngx3: Skip, ngx2: Skip, companion: Skip },
        // MarkDuplicate
        Case { name: "new file already in the archive",
            row: None, sha256: NEW, in_archive: true,
            builtin_ngx3: MarkDuplicate(IN_ARCHIVE), ngx2: MarkDuplicate(IN_ARCHIVE), companion: UploadNew },
        Case { name: "pending row already in the archive",
            row: row(Pending, Some(NEW), None, None), sha256: NEW, in_archive: true,
            builtin_ngx3: MarkDuplicate(IN_ARCHIVE), ngx2: MarkDuplicate(IN_ARCHIVE), companion: UploadNew },
        Case { name: "duplicate whose content changed to another archived content",
            row: row(Duplicate, Some(OLD), Some(LINKED), None), sha256: NEW, in_archive: true,
            builtin_ngx3: MarkDuplicate(IN_ARCHIVE), ngx2: MarkDuplicate(IN_ARCHIVE), companion: UploadNew },
        Case { name: "changed linked file whose new content is in the archive",
            row: row(Pending, None, Some(LINKED), Some(OLD)), sha256: NEW, in_archive: true,
            builtin_ngx3: MarkDuplicate(IN_ARCHIVE), ngx2: MarkDuplicate(IN_ARCHIVE), companion: UploadNew },
        // UploadNew: no Linked Document
        Case { name: "new file, no row",
            row: None, sha256: NEW, in_archive: false,
            builtin_ngx3: UploadNew, ngx2: UploadNew, companion: UploadNew },
        Case { name: "pending row without a Linked Document",
            row: row(Pending, Some(NEW), None, None), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadNew, ngx2: UploadNew, companion: UploadNew },
        Case { name: "failed row without a Linked Document",
            row: row(Failed, Some(NEW), None, None), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadNew, ngx2: UploadNew, companion: UploadNew },
        Case { name: "synchronized upload without a Document id whose content changed",
            row: row(Synchronized, Some(OLD), None, Some(OLD)), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadNew, ngx2: UploadNew, companion: UploadNew },
        // A Linked Document and changed content: a Document Version, or a new Document
        Case { name: "changed linked file",
            row: row(Pending, None, Some(LINKED), Some(OLD)), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadVersion(LINKED), ngx2: UploadNew, companion: UploadNew },
        Case { name: "synchronized row whose stored hash differs",
            row: row(Synchronized, Some(OLD), Some(LINKED), Some(OLD)), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadVersion(LINKED), ngx2: UploadNew, companion: UploadNew },
        Case { name: "changed duplicate (linked to the Document it duplicated)",
            row: row(Duplicate, Some(OLD), Some(IN_ARCHIVE), None), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadVersion(IN_ARCHIVE), ngx2: UploadNew, companion: UploadNew },
        Case { name: "failed version upload, tried again",
            row: row(Failed, Some(NEW), Some(LINKED), Some(OLD)), sha256: NEW, in_archive: false,
            builtin_ngx3: UploadVersion(LINKED), ngx2: UploadNew, companion: UploadNew },
    ];

    /// Runs `decide` for `case` and returns the action and the checksums the lookup was asked for.
    async fn run(case: &Case, capabilities: Capabilities) -> (Action, Vec<String>) {
        let file = case.row.map(local_file);
        let asked = RefCell::new(Vec::new());
        let checksums = Checksums {
            sha256: case.sha256,
            md5: Some(NEW_MD5),
        };
        let action = decide(file.as_ref(), checksums, capabilities, |checksum| {
            asked.borrow_mut().push(checksum);
            let found = case.in_archive.then_some(IN_ARCHIVE);
            async move { Ok(found) }
        })
        .await
        .unwrap();
        (action, asked.into_inner())
    }

    #[tokio::test]
    async fn every_case_for_every_kind_of_instance() {
        let kinds = [
            ("Built-in Archive", Capabilities::BUILTIN_ARCHIVE, Some(NEW)),
            (
                "Paperless-ngx 3.x",
                Capabilities::paperless_ngx(10),
                Some(NEW),
            ),
            (
                "Paperless-ngx 2.x",
                Capabilities::paperless_ngx(9),
                Some(NEW_MD5),
            ),
            ("Companion Mode", COMPANION, None),
        ];
        for case in CASES {
            for (kind, capabilities, lookup_by) in kinds {
                let expected = match kind {
                    "Paperless-ngx 2.x" => case.ngx2,
                    "Companion Mode" => case.companion,
                    _ => case.builtin_ngx3,
                };
                let (action, asked) = run(case, capabilities).await;
                assert_eq!(action, expected, "{} ({kind})", case.name);
                // Asked once, by the right checksum, only for a file that would be uploaded.
                let expected_lookups: Vec<String> = match (action, lookup_by) {
                    (Skip, _) | (_, None) => vec![],
                    (_, Some(checksum)) => vec![checksum.to_owned()],
                };
                assert_eq!(asked, expected_lookups, "{} ({kind})", case.name);
            }
        }
    }

    #[tokio::test]
    async fn a_failed_lookup_never_becomes_an_upload() {
        for capabilities in [
            Capabilities::BUILTIN_ARCHIVE,
            Capabilities::paperless_ngx(9),
            Capabilities::paperless_ngx(10),
        ] {
            let result = decide(
                None,
                Checksums {
                    sha256: NEW,
                    md5: Some(NEW_MD5),
                },
                capabilities,
                |_| async { Err(InstanceError::Network("offline".into())) },
            )
            .await;
            assert!(
                matches!(result, Err(InstanceError::Network(_))),
                "{capabilities:?}: {result:?}"
            );
        }
    }

    #[tokio::test]
    async fn no_lookup_for_content_already_handled() {
        let file = local_file(row(Synchronized, Some(NEW), Some(LINKED), Some(NEW)).unwrap());
        let asked = Cell::new(false);
        let action = decide(
            Some(&file),
            Checksums {
                sha256: NEW,
                md5: Some(NEW_MD5),
            },
            Capabilities::paperless_ngx(10),
            |_| {
                asked.set(true);
                async { Ok(None) }
            },
        )
        .await
        .unwrap();
        assert_eq!(action, Skip);
        assert!(!asked.get());
    }

    #[test]
    fn the_lookup_checksum_follows_the_instance() {
        let both = Checksums {
            sha256: NEW,
            md5: Some(NEW_MD5),
        };
        assert_eq!(both.for_lookup(ChecksumKind::Sha256), Some(NEW));
        assert_eq!(both.for_lookup(ChecksumKind::Md5), Some(NEW_MD5));
        assert_eq!(both.for_lookup(ChecksumKind::None), None);
        let sha256_only = Checksums {
            sha256: NEW,
            md5: None,
        };
        assert_eq!(sha256_only.for_lookup(ChecksumKind::Md5), None);
    }
}
