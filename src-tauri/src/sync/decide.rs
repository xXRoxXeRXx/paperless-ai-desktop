//! The one place that decides what to do with a Local File (ADR-0003, FR-20, FR-22).
//!
//! The rules, in order:
//! 1. `Skip` when this client already uploaded this content for the Local File
//!    (`last_uploaded_sha256`), or the file is `synchronized` / `duplicate` with the same hash.
//! 2. `MarkDuplicate` in the Built-in Archive when the remote checksum index holds a Document with
//!    this hash (as `sha256` or `original_sha256`), in any Library.
//! 3. `UploadNew` without a Linked Document.
//! 4. With a Linked Document (the content changed): `UploadVersion` in the Built-in Archive,
//!    `UploadNew` in Companion Mode, which has no Document Versions (#1082).

use crate::db::local_files::{LocalFile, LocalFileState};
use crate::instance::ArchiveMode;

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

/// Decides the action for a Local File.
///
/// - `row`: the file's `local_files` row, `None` for a file not recorded yet.
/// - `sha256`: the hash of the file's current content.
/// - `index_lookup`: the remote checksum index; answers the id of a Document whose `sha256` or
///   `original_sha256` equals the given hash. Asked only in the Built-in Archive.
pub fn decide(
    row: Option<&LocalFile>,
    sha256: &str,
    mode: ArchiveMode,
    index_lookup: impl FnOnce(&str) -> Option<i64>,
) -> Action {
    if let Some(row) = row {
        let uploaded_already = row.last_uploaded_sha256.as_deref() == Some(sha256);
        let settled = matches!(
            row.state,
            LocalFileState::Synchronized | LocalFileState::Duplicate
        ) && row.sha256.as_deref() == Some(sha256);
        if uploaded_already || settled {
            return Action::Skip;
        }
    }
    if mode == ArchiveMode::Builtin {
        if let Some(document_id) = index_lookup(sha256) {
            return Action::MarkDuplicate(document_id);
        }
    }
    match (row.and_then(|row| row.linked_document_id), mode) {
        (None, _) => Action::UploadNew,
        (Some(document_id), ArchiveMode::Builtin) => Action::UploadVersion(document_id),
        (Some(_), ArchiveMode::Paperless) => Action::UploadNew,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const OLD: &str = "old-hash";
    const NEW: &str = "new-hash";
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
        }
    }

    use ArchiveMode::{Builtin, Paperless};
    use LocalFileState::{Duplicate, Failed, Pending, Synchronized};

    struct Case {
        name: &'static str,
        row: Option<Row>,
        /// The hash of the current content.
        sha256: &'static str,
        /// Whether the remote checksum index holds a Document with that hash.
        in_index: bool,
        builtin: Action,
        companion: Action,
    }

    #[rustfmt::skip]
    const CASES: &[Case] = &[
        // Skip
        Case { name: "content this client already uploaded",
            row: row(Pending, Some(NEW), Some(LINKED), Some(NEW)), sha256: NEW, in_index: true,
            builtin: Action::Skip, companion: Action::Skip },
        Case { name: "uploaded already, even after a failed attempt",
            row: row(Failed, None, Some(LINKED), Some(NEW)), sha256: NEW, in_index: false,
            builtin: Action::Skip, companion: Action::Skip },
        Case { name: "synchronized with the same hash",
            row: row(Synchronized, Some(NEW), None, None), sha256: NEW, in_index: true,
            builtin: Action::Skip, companion: Action::Skip },
        Case { name: "duplicate with the same hash",
            row: row(Duplicate, Some(NEW), Some(IN_ARCHIVE), None), sha256: NEW, in_index: true,
            builtin: Action::Skip, companion: Action::Skip },
        // MarkDuplicate (Built-in Archive only)
        Case { name: "new file already in the archive",
            row: None, sha256: NEW, in_index: true,
            builtin: Action::MarkDuplicate(IN_ARCHIVE), companion: Action::UploadNew },
        Case { name: "pending row already in the archive",
            row: row(Pending, Some(NEW), None, None), sha256: NEW, in_index: true,
            builtin: Action::MarkDuplicate(IN_ARCHIVE), companion: Action::UploadNew },
        Case { name: "duplicate whose content changed to another archived content",
            row: row(Duplicate, Some(OLD), Some(LINKED), None), sha256: NEW, in_index: true,
            builtin: Action::MarkDuplicate(IN_ARCHIVE), companion: Action::UploadNew },
        Case { name: "changed linked file whose new content is in the archive",
            row: row(Pending, None, Some(LINKED), Some(OLD)), sha256: NEW, in_index: true,
            builtin: Action::MarkDuplicate(IN_ARCHIVE), companion: Action::UploadNew },
        // UploadNew: no Linked Document
        Case { name: "new file, no row",
            row: None, sha256: NEW, in_index: false,
            builtin: Action::UploadNew, companion: Action::UploadNew },
        Case { name: "pending row without a Linked Document",
            row: row(Pending, Some(NEW), None, None), sha256: NEW, in_index: false,
            builtin: Action::UploadNew, companion: Action::UploadNew },
        Case { name: "failed row without a Linked Document",
            row: row(Failed, Some(NEW), None, None), sha256: NEW, in_index: false,
            builtin: Action::UploadNew, companion: Action::UploadNew },
        Case { name: "synchronized Companion upload (forwarded, no id) whose content changed",
            row: row(Synchronized, Some(OLD), None, Some(OLD)), sha256: NEW, in_index: false,
            builtin: Action::UploadNew, companion: Action::UploadNew },
        // A Linked Document and changed content: a Document Version, or a new Document
        Case { name: "changed linked file",
            row: row(Pending, None, Some(LINKED), Some(OLD)), sha256: NEW, in_index: false,
            builtin: Action::UploadVersion(LINKED), companion: Action::UploadNew },
        Case { name: "synchronized row whose stored hash differs",
            row: row(Synchronized, Some(OLD), Some(LINKED), Some(OLD)), sha256: NEW, in_index: false,
            builtin: Action::UploadVersion(LINKED), companion: Action::UploadNew },
        Case { name: "changed duplicate (linked to the Document it duplicated)",
            row: row(Duplicate, Some(OLD), Some(IN_ARCHIVE), None), sha256: NEW, in_index: false,
            builtin: Action::UploadVersion(IN_ARCHIVE), companion: Action::UploadNew },
        Case { name: "failed version upload, tried again",
            row: row(Failed, Some(NEW), Some(LINKED), Some(OLD)), sha256: NEW, in_index: false,
            builtin: Action::UploadVersion(LINKED), companion: Action::UploadNew },
    ];

    #[test]
    fn every_case_in_both_modes() {
        for case in CASES {
            for (mode, expected) in [(Builtin, case.builtin), (Paperless, case.companion)] {
                let file = case.row.map(local_file);
                let asked = Cell::new(false);
                let action = decide(file.as_ref(), case.sha256, mode, |sha256| {
                    asked.set(true);
                    assert_eq!(sha256, case.sha256);
                    case.in_index.then_some(IN_ARCHIVE)
                });
                assert_eq!(action, expected, "{} ({mode:?})", case.name);
                if mode == Paperless {
                    assert!(
                        !asked.get(),
                        "{}: the index is not asked in Companion Mode",
                        case.name
                    );
                }
            }
        }
    }

    #[test]
    fn the_index_is_not_asked_for_content_already_handled() {
        let file = local_file(row(Synchronized, Some(NEW), Some(LINKED), Some(NEW)).unwrap());
        let action = decide(Some(&file), NEW, Builtin, |_| {
            panic!("no lookup needed for a skipped file")
        });
        assert_eq!(action, Action::Skip);
    }
}
