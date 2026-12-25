//! Adding, listing and removing Watched Folders, and setting their Exclusion Patterns and
//! tag ([`tag`]).
//!
//! Ported from Lymic's `watched_folders/{registration,removal}.rs`: a folder that equals, lies
//! inside or contains an existing Watched Folder is refused. Removing a folder forgets it and its
//! Local Files locally; files on disk and Documents on the Instance are never touched.

pub mod admission;
pub mod availability;
pub mod cancel;
pub mod exclusions;
pub mod paths;
pub mod scan_requests;
pub mod tag;

use crate::db::folders;
use crate::db::local_files::{self, StateCounts};
use crate::removable::{detect_location, ActiveRemovableVolumes};
use availability::FolderAvailability;
use cancel::FolderCancellations;
use exclusions::{ExclusionError, ExclusionMatcher};
use paths::{FolderPath, Overlap};
use scan_requests::ScanRequests;
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::Path;
use tag::TagError;

/// A Watched Folder with the number of its Local Files per state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFolderSummary {
    pub id: i64,
    pub path: String,
    pub exclusion_patterns: Vec<String>,
    /// The tag every new upload from the folder carries.
    pub tag: Option<String>,
    /// The last upload went without the tag, because the Instance refused it.
    pub tag_refused: bool,
    pub counts: StateCounts,
    /// False while the folder cannot be reached ("Not available").
    pub available: bool,
}

/// A folder about to be added whose files another Account of the same Instance synchronizes, too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedFolder {
    /// The folder about to be added.
    pub path: String,
    /// The Account Name of the other Account.
    pub account_name: String,
    /// Its Watched Folder that is the same as, lies inside or contains `path`.
    pub existing_path: String,
}

/// Why a folder could not be added. Serialized as `{kind, path, …}` for the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AddFolderError {
    #[error("'{path}' is not an absolute folder path")]
    InvalidPath { path: String },
    #[error("folder '{path}' does not exist")]
    NotFound { path: String },
    #[error("'{path}' is not a folder")]
    NotADirectory { path: String },
    #[error("folder '{path}' cannot be read: {message}")]
    Unreadable { path: String, message: String },
    #[error("folder '{path}' is already a Watched Folder")]
    AlreadyWatched { path: String },
    #[error("folder '{path}' lies inside the Watched Folder '{existing_path}'")]
    InsideWatchedFolder { path: String, existing_path: String },
    #[error("folder '{path}' contains the Watched Folder '{existing_path}'")]
    ContainsWatchedFolder { path: String, existing_path: String },
    #[error("a tag cannot contain a comma")]
    TagHasComma,
    #[error("a tag can have at most {max} characters")]
    TagTooLong { max: usize },
    #[error("database error: {message}")]
    Database { message: String },
}

impl From<sqlx::Error> for AddFolderError {
    fn from(error: sqlx::Error) -> Self {
        AddFolderError::Database {
            message: error.to_string(),
        }
    }
}

/// Every Watched Folder with its counts and availability, oldest first.
pub async fn list(
    pool: &SqlitePool,
    availability: &FolderAvailability,
) -> Result<Vec<WatchedFolderSummary>, sqlx::Error> {
    let mut counts = local_files::counts_by_folder(pool).await?;
    Ok(folders::get_folders(pool)
        .await?
        .into_iter()
        .map(|folder| WatchedFolderSummary {
            counts: counts.remove(&folder.id).unwrap_or_default(),
            available: availability.is_available(folder.id),
            id: folder.id,
            path: folder.path,
            exclusion_patterns: folder.exclusion_patterns,
            tag: folder.tag,
            tag_refused: folder.tag_refused,
        })
        .collect())
}

/// Adds an existing local folder as a Watched Folder without a tag. The path is stored canonical
/// (symlinks resolved, Windows `\\?\` prefix removed).
pub async fn add(pool: &SqlitePool, path: &str) -> Result<WatchedFolderSummary, AddFolderError> {
    add_on_volumes(pool, &ActiveRemovableVolumes::default(), path, None).await
}

/// [`add`], remembering the removable volume the folder lies on (volume id and the path inside
/// it), so the folder keeps working when the drive letter changes. New uploads from it carry `tag`.
pub async fn add_on_volumes(
    pool: &SqlitePool,
    volumes: &ActiveRemovableVolumes,
    path: &str,
    tag: Option<&str>,
) -> Result<WatchedFolderSummary, AddFolderError> {
    let tag = tag::normalize(tag).map_err(|error| match error {
        TagError::TagHasComma => AddFolderError::TagHasComma,
        TagError::TagTooLong { max } => AddFolderError::TagTooLong { max },
        error => AddFolderError::Database {
            message: error.to_string(),
        },
    })?;
    let candidate = resolve(path).await?;

    let existing: Vec<String> = folders::get_folders(pool)
        .await?
        .into_iter()
        .map(|folder| folder.path)
        .collect();
    check_overlap(&candidate, &existing)?;

    let location = detect_location(volumes, &candidate);
    let path = candidate.to_string();
    let id = folders::add_folder_with_tag(pool, &path, location.as_ref(), tag.as_deref())
        .await
        .map_err(|error| match error {
            // Added in the meantime by a second call.
            sqlx::Error::Database(ref db) if db.is_unique_violation() => {
                AddFolderError::AlreadyWatched { path: path.clone() }
            }
            error => error.into(),
        })?;
    Ok(WatchedFolderSummary {
        id,
        path,
        exclusion_patterns: Vec::new(),
        tag,
        tag_refused: false,
        counts: StateCounts::default(),
        available: true,
    })
}

/// Copies the Watched Folders of the Account in `source` with their Exclusion Patterns and tags into
/// `target`, without their Local Files; afterwards the two lists are independent. A folder that equals, lies
/// inside or contains one `target` already has is left out, so copying twice changes nothing.
/// Returns the ids of the added ones.
pub async fn copy(source: &SqlitePool, target: &SqlitePool) -> Result<Vec<i64>, sqlx::Error> {
    let existing: Vec<String> = folders::get_folders(target)
        .await?
        .into_iter()
        .map(|folder| folder.path)
        .collect();
    let mut copied = folders::get_folders(source).await?;
    copied.retain(|folder| {
        folder
            .folder_path()
            .is_some_and(|path| check_overlap(&path, &existing).is_ok())
    });
    folders::add_copies(target, &copied).await
}

/// Removes a Watched Folder: cancels its queued and running work, then deletes the folder row and
/// (by cascade) its `local_files` rows. Returns whether the folder existed.
pub async fn remove(
    pool: &SqlitePool,
    cancellations: &FolderCancellations,
    id: i64,
) -> Result<bool, sqlx::Error> {
    cancellations.cancel(id);
    folders::remove_folder(pool, id).await
}

/// Replaces the Exclusion Patterns of a Watched Folder and returns them as stored (normalised).
/// Local Files that are now excluded are forgotten locally (their Documents stay on the Instance),
/// and the folder is scanned again so that files no longer excluded are found.
pub async fn set_exclusion_patterns(
    pool: &SqlitePool,
    scans: &ScanRequests,
    id: i64,
    patterns: Vec<String>,
) -> Result<Vec<String>, ExclusionError> {
    let patterns = exclusions::normalize_patterns(patterns)?;
    if !folders::update_exclusion_patterns(pool, id, &patterns).await? {
        return Err(ExclusionError::FolderNotFound);
    }
    let matcher = ExclusionMatcher::new(&patterns);
    let excluded: Vec<i64> = local_files::list_for_folder(pool, id)
        .await?
        .into_iter()
        .filter(|file| matcher.is_excluded(&file.relative_path))
        .map(|file| file.id)
        .collect();
    local_files::delete_many(pool, &excluded).await?;
    scans.request(id);
    Ok(patterns)
}

/// Refuses a candidate that equals, lies inside or contains one of the `existing` Watched Folder
/// paths. Stored paths that do not parse are ignored.
pub fn check_overlap(candidate: &FolderPath, existing: &[String]) -> Result<(), AddFolderError> {
    for existing_path in existing {
        let Some(parsed) = FolderPath::parse(existing_path) else {
            continue;
        };
        let path = candidate.to_string();
        let existing_path = existing_path.clone();
        match candidate.overlap_with(&parsed) {
            None => {}
            Some(Overlap::Same) => return Err(AddFolderError::AlreadyWatched { path }),
            Some(Overlap::Inside) => {
                return Err(AddFolderError::InsideWatchedFolder {
                    path,
                    existing_path,
                })
            }
            Some(Overlap::Contains) => {
                return Err(AddFolderError::ContainsWatchedFolder {
                    path,
                    existing_path,
                })
            }
        }
    }
    Ok(())
}

/// [`resolve_folder`] off the async threads: a network drive may take long to answer.
pub async fn resolve(path: &str) -> Result<FolderPath, AddFolderError> {
    let requested = path.to_owned();
    tokio::task::spawn_blocking(move || resolve_folder(&requested))
        .await
        .map_err(|error| AddFolderError::Unreadable {
            path: path.to_owned(),
            message: error.to_string(),
        })?
}

/// Checks that `path` is an existing folder and returns its canonical form.
fn resolve_folder(path: &str) -> Result<FolderPath, AddFolderError> {
    let invalid = || AddFolderError::InvalidPath {
        path: path.to_owned(),
    };
    let lexical = FolderPath::parse(path).ok_or_else(invalid)?;
    // `.` and `..` are resolved first, as in Lymic (a `\\?\` path would keep them literally).
    let shown = lexical.to_string();
    match std::fs::metadata(Path::new(&shown)) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(AddFolderError::NotADirectory { path: shown }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(AddFolderError::NotFound { path: shown })
        }
        Err(error) => {
            return Err(AddFolderError::Unreadable {
                path: shown,
                message: error.to_string(),
            })
        }
    }
    let canonical = std::fs::canonicalize(&shown)
        .ok()
        .and_then(|canonical| FolderPath::parse(&canonical.to_string_lossy()));
    Ok(canonical.unwrap_or(lexical))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::local_files::LocalFileState;
    use crate::db::test_pool;
    use std::path::PathBuf;

    /// A directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pad-watched-{name}-{}-{}",
                std::process::id(),
                crate::db::now_ms()
            ));
            std::fs::create_dir_all(&path).unwrap();
            TempDir(std::fs::canonicalize(&path).unwrap())
        }

        fn dir(&self, relative: &str) -> String {
            let path = self.0.join(relative);
            std::fs::create_dir_all(&path).unwrap();
            path.to_string_lossy().into_owned()
        }

        fn path(&self, relative: &str) -> String {
            self.0.join(relative).to_string_lossy().into_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn parse(path: &str) -> FolderPath {
        FolderPath::parse(path).unwrap()
    }

    #[test]
    fn overlap_refusals_name_both_folders() {
        let existing = vec![r"C:\Users\me\Scans".to_owned(), "/srv/docs".to_owned()];

        assert_eq!(
            check_overlap(&parse(r"c:\users\me\scans\"), &existing),
            Err(AddFolderError::AlreadyWatched {
                path: r"C:\users\me\scans".into()
            })
        );
        assert_eq!(
            check_overlap(&parse(r"C:\Users\me\Scans\2026"), &existing),
            Err(AddFolderError::InsideWatchedFolder {
                path: r"C:\Users\me\Scans\2026".into(),
                existing_path: r"C:\Users\me\Scans".into()
            })
        );
        assert_eq!(
            check_overlap(&parse("C:/Users"), &existing),
            Err(AddFolderError::ContainsWatchedFolder {
                path: r"C:\Users".into(),
                existing_path: r"C:\Users\me\Scans".into()
            })
        );
        assert_eq!(
            check_overlap(&parse("/srv/docs/inbox"), &existing),
            Err(AddFolderError::InsideWatchedFolder {
                path: "/srv/docs/inbox".into(),
                existing_path: "/srv/docs".into()
            })
        );
        assert_eq!(
            check_overlap(&parse("/srv"), &existing),
            Err(AddFolderError::ContainsWatchedFolder {
                path: "/srv".into(),
                existing_path: "/srv/docs".into()
            })
        );
        assert_eq!(
            check_overlap(&parse(r"C:\Users\me\Scans-old"), &existing),
            Ok(())
        );
        assert_eq!(check_overlap(&parse("/srv/docs2"), &existing), Ok(()));
        assert_eq!(check_overlap(&parse("/SRV/docs"), &existing), Ok(()));
    }

    #[test]
    fn errors_serialize_with_kind_and_camel_case_fields() {
        let error = AddFolderError::InsideWatchedFolder {
            path: "/a/b".into(),
            existing_path: "/a".into(),
        };
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            serde_json::json!({"kind": "insideWatchedFolder", "path": "/a/b", "existingPath": "/a"})
        );
    }

    #[tokio::test]
    async fn adds_existing_folders_and_refuses_overlaps() {
        let pool = test_pool().await;
        let root = TempDir::new("add");
        let scans = root.dir("Scans");
        let child = root.dir("Scans/2026");
        let sibling = root.dir("Scans-Old");
        let file = root.path("letter.pdf");
        std::fs::write(&file, b"%PDF").unwrap();

        let added = add(&pool, &scans).await.unwrap();
        assert_eq!(added.path, parse(&scans).to_string());
        assert_eq!(added.counts, StateCounts::default());

        assert!(matches!(
            add(&pool, &scans).await,
            Err(AddFolderError::AlreadyWatched { .. })
        ));
        assert!(matches!(
            add(&pool, &child).await,
            Err(AddFolderError::InsideWatchedFolder { existing_path, .. }) if existing_path == added.path
        ));
        assert!(matches!(
            add(&pool, &root.path("")).await,
            Err(AddFolderError::ContainsWatchedFolder { .. })
        ));
        assert!(matches!(
            add(&pool, &file).await,
            Err(AddFolderError::NotADirectory { .. })
        ));
        assert!(matches!(
            add(&pool, &root.path("missing")).await,
            Err(AddFolderError::NotFound { .. })
        ));
        assert!(matches!(
            add(&pool, "relative/Scans").await,
            Err(AddFolderError::InvalidPath { .. })
        ));

        add(&pool, &sibling).await.unwrap();
        let paths: Vec<String> = list(&pool, &FolderAvailability::default())
            .await
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(paths, vec![added.path, parse(&sibling).to_string()]);
    }

    #[tokio::test]
    async fn the_same_folder_written_differently_is_refused() {
        let pool = test_pool().await;
        let root = TempDir::new("spelling");
        let scans = root.dir("Scans");
        add(&pool, &scans).await.unwrap();

        let dotted = format!("{}/../Scans/.", root.dir("Other"));
        assert!(matches!(
            add(&pool, &dotted).await,
            Err(AddFolderError::AlreadyWatched { .. })
        ));
        #[cfg(windows)]
        assert!(matches!(
            add(&pool, &scans.to_uppercase()).await,
            Err(AddFolderError::AlreadyWatched { .. })
        ));
    }

    #[tokio::test]
    async fn list_reports_counts_per_state() {
        let pool = test_pool().await;
        let root = TempDir::new("list");
        let a = add(&pool, &root.dir("A")).await.unwrap();
        let b = add(&pool, &root.dir("B")).await.unwrap();
        let first = local_files::upsert_discovered(&pool, a.id, "one.pdf", 1, 1)
            .await
            .unwrap();
        local_files::upsert_discovered(&pool, a.id, "two.pdf", 1, 1)
            .await
            .unwrap();
        local_files::mark_failed(
            &pool,
            first.id,
            &crate::failure::FailureReason::instance("too large"),
        )
        .await
        .unwrap();

        let listed = list(&pool, &FolderAvailability::default()).await.unwrap();
        assert_eq!(listed[0].id, a.id);
        assert_eq!(
            listed[0].counts,
            StateCounts {
                pending: 1,
                failed: 1,
                ..Default::default()
            }
        );
        assert_eq!(listed[1].id, b.id);
        assert_eq!(listed[1].counts, StateCounts::default());
    }

    #[tokio::test]
    async fn exclusion_patterns_forget_excluded_files_and_request_a_scan() {
        let pool = test_pool().await;
        let root = TempDir::new("exclusions");
        let scans_folder = add(&pool, &root.dir("Scans")).await.unwrap();
        let other = add(&pool, &root.dir("Other")).await.unwrap();
        for path in [
            "letter.pdf",
            "tmp/a.pdf",
            "2026/tmp/b.pdf",
            "offer.draft.pdf",
        ] {
            local_files::upsert_discovered(&pool, scans_folder.id, path, 1, 1)
                .await
                .unwrap();
        }
        let synchronized =
            local_files::upsert_discovered(&pool, scans_folder.id, "done.draft.pdf", 1, 1)
                .await
                .unwrap();
        local_files::mark_synchronized(&pool, synchronized.id, Some(42), "abc")
            .await
            .unwrap();
        local_files::upsert_discovered(&pool, other.id, "tmp/kept.pdf", 1, 1)
            .await
            .unwrap();
        let scans = ScanRequests::default();

        let stored = set_exclusion_patterns(
            &pool,
            &scans,
            scans_folder.id,
            vec![" **/tmp/** ".into(), "*.draft.pdf".into(), "".into()],
        )
        .await
        .unwrap();

        assert_eq!(stored, vec!["**/tmp/**", "*.draft.pdf"]);
        let remaining: Vec<String> = local_files::list_for_folder(&pool, scans_folder.id)
            .await
            .unwrap()
            .into_iter()
            .map(|file| file.relative_path)
            .collect();
        assert_eq!(remaining, vec!["letter.pdf"]);
        assert_eq!(
            local_files::list_for_folder(&pool, other.id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(scans.take(), vec![scans_folder.id]);
        let listed = list(&pool, &FolderAvailability::default()).await.unwrap();
        assert_eq!(listed[0].exclusion_patterns, stored);
        assert!(listed[1].exclusion_patterns.is_empty());

        // Removing the patterns keeps the list empty and asks for a scan to find the files again.
        assert!(
            set_exclusion_patterns(&pool, &scans, scans_folder.id, vec![])
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(scans.take(), vec![scans_folder.id]);
    }

    #[tokio::test]
    async fn invalid_patterns_and_unknown_folders_change_nothing() {
        let pool = test_pool().await;
        let root = TempDir::new("bad-patterns");
        let folder = add(&pool, &root.dir("Scans")).await.unwrap();
        let scans = ScanRequests::default();
        set_exclusion_patterns(&pool, &scans, folder.id, vec!["*.tmp.pdf".into()])
            .await
            .unwrap();
        scans.take();

        let error = set_exclusion_patterns(&pool, &scans, folder.id, vec!["/etc/**".into()])
            .await
            .unwrap_err();
        assert_eq!(
            error,
            ExclusionError::NotRelative {
                pattern: "/etc/**".into()
            }
        );
        assert_eq!(
            list(&pool, &FolderAvailability::default()).await.unwrap()[0].exclusion_patterns,
            vec!["*.tmp.pdf"]
        );
        assert_eq!(
            set_exclusion_patterns(&pool, &scans, 999, vec![]).await,
            Err(ExclusionError::FolderNotFound)
        );
        assert!(scans.take().is_empty());
    }

    #[tokio::test]
    async fn remove_forgets_the_folder_and_its_files_but_leaves_the_disk_alone() {
        let pool = test_pool().await;
        let root = TempDir::new("remove");
        let scans = add(&pool, &root.dir("Scans")).await.unwrap();
        let other = add(&pool, &root.dir("Other")).await.unwrap();
        let on_disk = root.path("Scans/letter.pdf");
        std::fs::write(&on_disk, b"%PDF-1.7 letter").unwrap();
        let file = local_files::upsert_discovered(&pool, scans.id, "letter.pdf", 15, 1)
            .await
            .unwrap();
        assert_eq!(file.state, LocalFileState::Pending);
        local_files::upsert_discovered(&pool, other.id, "kept.pdf", 1, 1)
            .await
            .unwrap();

        let cancellations = FolderCancellations::default();
        let running = cancellations.token(scans.id);
        let other_work = cancellations.token(other.id);

        assert!(remove(&pool, &cancellations, scans.id).await.unwrap());

        assert!(running.is_cancelled());
        assert!(!other_work.is_cancelled());
        assert_eq!(local_files::get(&pool, file.id).await.unwrap(), None);
        assert!(
            local_files::list_due_pending(&pool, crate::db::now_ms(), 100)
                .await
                .unwrap()
                .iter()
                .all(|f| f.watched_folder_id == Some(other.id))
        );
        let remaining = list(&pool, &FolderAvailability::default()).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].counts.pending, 1);
        assert_eq!(std::fs::read(&on_disk).unwrap(), b"%PDF-1.7 letter");

        // Removing again is not an error, and the folder can be added back.
        assert!(!remove(&pool, &cancellations, scans.id).await.unwrap());
        add(&pool, &root.path("Scans")).await.unwrap();
    }

    #[tokio::test]
    async fn a_folder_on_a_removable_volume_stores_its_location_and_lists_its_availability() {
        let root = TempDir::new("removable");
        let pool = test_pool().await;
        let volumes = ActiveRemovableVolumes::default();
        // The temp folder plays the mount point of the volume.
        let mount = FolderPath::parse(&root.path("")).unwrap().to_string();
        volumes.insert(crate::removable::VolumeInfo {
            volume_id: "vol-usb".into(),
            mount_path: mount,
            display_name: "USB".into(),
        });

        let added = add_on_volumes(&pool, &volumes, &root.dir("Scans/Inbox"), Some(" Inbox "))
            .await
            .unwrap();
        let plain = add(&pool, &root.dir("Other")).await.unwrap();

        let stored = folders::get_folder(&pool, added.id).await.unwrap().unwrap();
        assert_eq!(
            stored.removable,
            Some(folders::RemovableLocation {
                volume_id: "vol-usb".into(),
                relative_path: "Scans/Inbox".into(),
            })
        );
        let plain_row = folders::get_folder(&pool, plain.id).await.unwrap().unwrap();
        assert_eq!(plain_row.removable, None);

        let availability = FolderAvailability::default();
        availability.mark(added.id, false);
        let listed = list(&pool, &availability).await.unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|folder| (folder.id, folder.available))
                .collect::<Vec<_>>(),
            vec![(added.id, false), (plain.id, true)]
        );
        assert!(added.available);
    }
}
