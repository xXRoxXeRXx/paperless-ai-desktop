//! SHA-256 (and, for Paperless-ngx 2.x, MD5) of Local Files.
//!
//! - A file is read in 1 MiB chunks and never loaded into memory as a whole. When the Instance
//!   looks Documents up by MD5 ([`ChecksumKind::Md5`]), SHA-256 and MD5 come from the same pass.
//! - At most [`MAX_PARALLEL_HASHES`] files are hashed at the same time; every caller shares one
//!   [`Hasher`], whose semaphore enforces the limit.
//! - A stored `sha256` (and `md5`) is reused while the file's size and mtime equal the ones stored
//!   with it.
//! - SHA-256 is the identity of the content (Skip, `last_uploaded_sha256`, Idempotency-Key); the
//!   MD5 serves only the checksum lookup.
//! - A Local File that became a link, or lies in a folder that became one, is [`HashError::Missing`]:
//!   what the link points to may lie outside the Watched Folder.
//! - Files are opened read-only: hashing never changes anything on disk.

use crate::db::{local_files, local_files::LocalFile, to_ms};
use crate::instance::ChecksumKind;
use crate::watched_folders::admission::is_behind_link;
use crate::watched_folders::cancel::CancelToken;
use crate::watched_folders::paths::FolderPath;
use md5::Md5;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// How many files are hashed at the same time.
pub const MAX_PARALLEL_HASHES: usize = 4;

/// Bytes read per step.
const CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum HashError {
    /// The file is no longer on disk (or its row is gone), or a link took its place.
    #[error("the file is no longer there")]
    Missing,
    /// The file changed while it was hashed, or its row was updated meanwhile: try again later.
    #[error("the file changed while it was hashed")]
    Changing,
    /// The Watched Folder was removed.
    #[error("cancelled")]
    Cancelled,
    #[error("could not read the file: {0}")]
    Io(#[from] io::Error),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

/// The hash of a Local File's current content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHash {
    /// Lowercase hex.
    pub sha256: String,
    /// Lowercase hex; only when the Instance looks Documents up by MD5.
    pub md5: Option<String>,
    /// The size and mtime the hash belongs to (as stored in `local_files`).
    pub size: i64,
    pub mtime: i64,
    /// The stored hash was reused; the file was not read.
    pub reused: bool,
}

/// Size and mtime as `local_files` stores them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: i64,
    mtime: i64,
}

impl Stamp {
    fn of(metadata: &Metadata) -> Self {
        Self {
            size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            mtime: metadata.modified().map(to_ms).unwrap_or_default(),
        }
    }

    fn of_row(file: &LocalFile) -> Self {
        Self {
            size: file.size,
            mtime: file.mtime,
        }
    }
}

/// The digests of one pass over a file, lowercase hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digests {
    pub sha256: String,
    pub md5: Option<String>,
}

/// Whether `checksum` needs an MD5 next to the SHA-256.
fn wants_md5(checksum: ChecksumKind) -> bool {
    checksum == ChecksumKind::Md5
}

/// Hashes everything `reader` yields in one pass, chunk by chunk: always SHA-256, MD5 as well
/// when `with_md5`. Checks `cancel` between chunks.
pub fn digest_reader(
    mut reader: impl Read,
    with_md5: bool,
    cancel: &CancelToken,
) -> Result<Digests, HashError> {
    let mut sha256 = Sha256::new();
    let mut md5 = with_md5.then(Md5::new);
    let mut buffer = vec![0u8; CHUNK_SIZE];
    loop {
        if cancel.is_cancelled() {
            return Err(HashError::Cancelled);
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                sha256.update(&buffer[..read]);
                if let Some(md5) = md5.as_mut() {
                    md5.update(&buffer[..read]);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Digests {
        sha256: format!("{:x}", sha256.finalize()),
        md5: md5.map(|md5| format!("{:x}", md5.finalize())),
    })
}

/// The SHA-256 of everything `reader` yields, chunk by chunk. Checks `cancel` between chunks.
pub fn hash_reader(reader: impl Read, cancel: &CancelToken) -> Result<String, HashError> {
    Ok(digest_reader(reader, false, cancel)?.sha256)
}

/// Hashes the file at `path` (blocking).
pub fn hash_file(path: &Path, cancel: &CancelToken) -> Result<String, HashError> {
    hash_reader(open(path)?, cancel)
}

/// Shared limit for parallel hashing. Cheap to clone; every clone shares the limit.
#[derive(Debug, Clone)]
pub struct Hasher {
    permits: Arc<Semaphore>,
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new(MAX_PARALLEL_HASHES)
    }
}

impl Hasher {
    pub fn new(parallel: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(parallel.max(1))),
        }
    }

    /// Runs blocking work on the blocking thread pool once one of the permits is free.
    async fn run_blocking<T, F>(&self, work: F) -> T
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let _permit = self
            .permits
            .acquire()
            .await
            .expect("the hash semaphore is never closed");
        tokio::task::spawn_blocking(work)
            .await
            .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()))
    }

    /// The SHA-256 of `file` inside the Watched Folder (or, for a Sent File, the directory) at
    /// `folder_path` (and its MD5 when
    /// `checksum` is [`ChecksumKind::Md5`]), stored on its row.
    ///
    /// Reuses the stored hashes while size and mtime are unchanged; a row that has the SHA-256
    /// but lacks a needed MD5 is read once more. A file whose size or mtime differs from the row
    /// is recorded again first (back to `pending`, hashes cleared), then hashed. The hashes are
    /// stored only if the file did not change while it was read and the row still describes the
    /// same size and mtime; otherwise [`HashError::Changing`].
    pub async fn hash_of(
        &self,
        pool: &SqlitePool,
        folder_path: &FolderPath,
        file: &LocalFile,
        checksum: ChecksumKind,
        cancel: &CancelToken,
    ) -> Result<FileHash, HashError> {
        let with_md5 = wants_md5(checksum);
        if cancel.is_cancelled() {
            return Err(HashError::Cancelled);
        }
        let path = absolute_path(folder_path, &file.relative_path);
        let on_disk = {
            let path = path.clone();
            let root = folder_path.to_path_buf();
            let relative = file.relative_path.clone();
            tokio::task::spawn_blocking(move || {
                if is_behind_link(&root, &relative) {
                    return Err(HashError::Missing);
                }
                stat(&path)
            })
            .await
            .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()))?
        };

        if on_disk == Stamp::of_row(file) {
            let md5 = file.md5.as_ref().filter(|_| with_md5);
            if let (Some(sha256), true) = (&file.sha256, md5.is_some() || !with_md5) {
                return Ok(FileHash {
                    sha256: sha256.clone(),
                    md5: md5.cloned(),
                    size: file.size,
                    mtime: file.mtime,
                    reused: true,
                });
            }
        } else {
            match file.watched_folder_id {
                Some(folder_id) => {
                    local_files::upsert_discovered(
                        pool,
                        folder_id,
                        &file.relative_path,
                        on_disk.size,
                        on_disk.mtime,
                    )
                    .await?;
                }
                None => {
                    local_files::restamp_sent(pool, file.id, on_disk.size, on_disk.mtime).await?;
                }
            }
        }

        let cancel_hashing = cancel.clone();
        let (digests, stamp) = self
            .run_blocking(move || hash_unchanged(&path, with_md5, &cancel_hashing))
            .await?;
        if stamp != on_disk {
            return Err(HashError::Changing);
        }
        if cancel.is_cancelled() {
            return Err(HashError::Cancelled);
        }
        if !local_files::set_hashes_if_unchanged(
            pool,
            file.id,
            stamp.size,
            stamp.mtime,
            &digests.sha256,
            digests.md5.as_deref(),
        )
        .await?
        {
            return Err(match local_files::get(pool, file.id).await? {
                Some(_) => HashError::Changing,
                None => HashError::Missing,
            });
        }
        Ok(FileHash {
            sha256: digests.sha256,
            md5: digests.md5,
            size: stamp.size,
            mtime: stamp.mtime,
            reused: false,
        })
    }
}

/// Hashes the file and returns the size and mtime it had; [`HashError::Changing`] when they
/// differ before and after reading.
fn hash_unchanged(
    path: &Path,
    with_md5: bool,
    cancel: &CancelToken,
) -> Result<(Digests, Stamp), HashError> {
    let file = open(path)?;
    let before = Stamp::of(&file.metadata()?);
    let digests = digest_reader(&file, with_md5, cancel)?;
    let after = stat(path)?;
    if before != after {
        return Err(HashError::Changing);
    }
    Ok((digests, after))
}

fn open(path: &Path) -> Result<File, HashError> {
    File::open(path).map_err(not_found_is_missing)
}

fn stat(path: &Path) -> Result<Stamp, HashError> {
    let metadata = std::fs::metadata(path).map_err(not_found_is_missing)?;
    if !metadata.is_file() {
        return Err(HashError::Missing);
    }
    Ok(Stamp::of(&metadata))
}

fn not_found_is_missing(error: io::Error) -> HashError {
    if error.kind() == io::ErrorKind::NotFound {
        HashError::Missing
    } else {
        HashError::Io(error)
    }
}

/// The absolute path of a Local File (`relative_path` uses `/`).
pub fn absolute_path(folder_path: &FolderPath, relative_path: &str) -> PathBuf {
    let mut path = folder_path.to_path_buf();
    path.extend(relative_path.split('/'));
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool};
    use std::fs;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const MD5_EMPTY: &str = "d41d8cd98f00b204e9800998ecf8427e";
    const MD5_ABC: &str = "900150983cd24fb0d6963f7d28e17f72";

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    struct Fixture {
        dir: tempfile::TempDir,
        pool: SqlitePool,
        folder_id: i64,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let pool = test_pool().await;
            let folder_id = folders::add_folder(&pool, &dir.path().display().to_string(), None)
                .await
                .unwrap();
            Self {
                dir,
                pool,
                folder_id,
            }
        }

        fn folder_path(&self) -> FolderPath {
            FolderPath::parse(self.dir.path().to_str().unwrap()).unwrap()
        }

        /// Writes the file and records it like the scanner does.
        async fn add(&self, relative: &str, content: &[u8]) -> LocalFile {
            let path = absolute_path(&self.folder_path(), relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            self.record(relative).await
        }

        async fn record(&self, relative: &str) -> LocalFile {
            let stamp = stat(&absolute_path(&self.folder_path(), relative)).unwrap();
            local_files::upsert_discovered(
                &self.pool,
                self.folder_id,
                relative,
                stamp.size,
                stamp.mtime,
            )
            .await
            .unwrap()
        }

        async fn row(&self, id: i64) -> LocalFile {
            local_files::get(&self.pool, id).await.unwrap().unwrap()
        }

        async fn hash(&self, file: &LocalFile) -> Result<FileHash, HashError> {
            self.hash_for(file, ChecksumKind::Sha256).await
        }

        async fn hash_for(
            &self,
            file: &LocalFile,
            checksum: ChecksumKind,
        ) -> Result<FileHash, HashError> {
            Hasher::default()
                .hash_of(
                    &self.pool,
                    &self.folder_path(),
                    file,
                    checksum,
                    &CancelToken::default(),
                )
                .await
        }

        /// Stores hashes the file content does not have, so a reuse is visible.
        async fn store(&self, file: &LocalFile, sha256: &str, md5: Option<&str>) -> LocalFile {
            assert!(local_files::set_hashes_if_unchanged(
                &self.pool, file.id, file.size, file.mtime, sha256, md5
            )
            .await
            .unwrap());
            self.row(file.id).await
        }
    }

    /// Moves the file's mtime without touching its content.
    fn set_mtime(path: &Path, mtime: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    #[test]
    fn known_digests() {
        let cancel = CancelToken::default();
        assert_eq!(hash_reader(&b""[..], &cancel).unwrap(), EMPTY);
        assert_eq!(hash_reader(&b"abc"[..], &cancel).unwrap(), ABC);
    }

    #[test]
    fn known_digests_of_one_pass_with_md5() {
        let cancel = CancelToken::default();
        assert_eq!(
            digest_reader(&b"abc"[..], true, &cancel).unwrap(),
            Digests {
                sha256: ABC.into(),
                md5: Some(MD5_ABC.into()),
            }
        );
        assert_eq!(
            digest_reader(&b""[..], true, &cancel).unwrap(),
            Digests {
                sha256: EMPTY.into(),
                md5: Some(MD5_EMPTY.into()),
            }
        );
        assert_eq!(
            digest_reader(&b"abc"[..], false, &cancel).unwrap().md5,
            None
        );
    }

    #[test]
    fn md5_over_several_chunks_matches_a_one_shot_digest() {
        let content: Vec<u8> = (0..CHUNK_SIZE * 2 + 5).map(|i| (i % 253) as u8).collect();
        let digests = digest_reader(&content[..], true, &CancelToken::default()).unwrap();
        assert_eq!(digests.sha256, sha256_hex(&content));
        assert_eq!(digests.md5, Some(format!("{:x}", Md5::digest(&content))));
    }

    #[test]
    fn content_spanning_several_chunks_matches_a_one_shot_digest() {
        let content: Vec<u8> = (0..CHUNK_SIZE * 3 + 17).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            hash_reader(&content[..], &CancelToken::default()).unwrap(),
            sha256_hex(&content)
        );
    }

    #[test]
    fn a_missing_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let result = hash_file(&dir.path().join("gone.pdf"), &CancelToken::default());
        assert!(matches!(result, Err(HashError::Missing)), "{result:?}");
    }

    #[test]
    fn absolute_paths_use_the_native_separator() {
        let base = if cfg!(windows) { r"C:\base" } else { "/base" };
        let path = absolute_path(&FolderPath::parse(base).unwrap(), "a/b/c.pdf");
        assert_eq!(
            path,
            Path::new(base).join("a").join("b").join("c.pdf"),
            "{path:?}"
        );
    }

    #[tokio::test]
    async fn the_hash_is_computed_and_stored() {
        let fixture = Fixture::new().await;
        let file = fixture.add("sub/invoice.pdf", b"abc").await;

        let hash = fixture.hash(&file).await.unwrap();

        assert_eq!(hash.sha256, ABC);
        assert!(!hash.reused);
        assert_eq!((hash.size, hash.mtime), (file.size, file.mtime));
        assert_eq!(fixture.row(file.id).await.sha256.as_deref(), Some(ABC));
    }

    #[tokio::test]
    async fn an_md5_instance_gets_both_hashes_stored() {
        let fixture = Fixture::new().await;
        let file = fixture.add("scan.pdf", b"abc").await;

        let hash = fixture.hash_for(&file, ChecksumKind::Md5).await.unwrap();

        assert_eq!(hash.sha256, ABC);
        assert_eq!(hash.md5.as_deref(), Some(MD5_ABC));
        assert!(!hash.reused);
        let row = fixture.row(file.id).await;
        assert_eq!(row.sha256.as_deref(), Some(ABC));
        assert_eq!(row.md5.as_deref(), Some(MD5_ABC));
    }

    #[tokio::test]
    async fn no_md5_is_computed_for_a_sha256_instance() {
        for checksum in [ChecksumKind::Sha256, ChecksumKind::None] {
            let fixture = Fixture::new().await;
            let file = fixture.add("scan.pdf", b"abc").await;

            let hash = fixture.hash_for(&file, checksum).await.unwrap();

            assert_eq!(hash.sha256, ABC);
            assert_eq!(hash.md5, None, "{checksum:?}");
            assert_eq!(fixture.row(file.id).await.md5, None, "{checksum:?}");
        }
    }

    #[tokio::test]
    async fn stored_md5_is_reused_under_the_size_and_mtime_rule() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        let file = fixture.store(&file, "cached", Some("cached-md5")).await;

        let hash = fixture.hash_for(&file, ChecksumKind::Md5).await.unwrap();
        assert!(hash.reused);
        assert_eq!(
            (hash.sha256.as_str(), hash.md5.as_deref()),
            ("cached", Some("cached-md5"))
        );

        // A SHA-256 Instance reuses the SHA-256 and gets no MD5.
        let hash = fixture.hash_for(&file, ChecksumKind::Sha256).await.unwrap();
        assert!(hash.reused);
        assert_eq!(hash.md5, None);

        // Another mtime: both are computed again.
        let path = absolute_path(&fixture.folder_path(), "a.pdf");
        set_mtime(&path, SystemTime::now() - Duration::from_secs(3600));
        let hash = fixture.hash_for(&file, ChecksumKind::Md5).await.unwrap();
        assert!(!hash.reused);
        assert_eq!(
            (hash.sha256.as_str(), hash.md5.as_deref()),
            (ABC, Some(MD5_ABC))
        );
        let row = fixture.row(file.id).await;
        assert_eq!(row.md5.as_deref(), Some(MD5_ABC));
    }

    #[tokio::test]
    async fn a_missing_md5_is_computed_although_the_sha256_is_stored() {
        // Hashed while the Account was a SHA-256 Instance, now looked up by MD5.
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        let file = fixture.store(&file, ABC, None).await;

        let hash = fixture.hash_for(&file, ChecksumKind::Md5).await.unwrap();

        assert!(!hash.reused);
        assert_eq!(hash.md5.as_deref(), Some(MD5_ABC));
        assert_eq!(fixture.row(file.id).await.md5.as_deref(), Some(MD5_ABC));
    }

    #[tokio::test]
    async fn a_changed_file_loses_its_md5_with_its_sha256() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        fixture.store(&file, ABC, Some(MD5_ABC)).await;
        fs::write(absolute_path(&fixture.folder_path(), "a.pdf"), b"abcd").unwrap();

        let row = fixture.record("a.pdf").await;

        assert_eq!((row.sha256, row.md5), (None, None));
    }

    #[tokio::test]
    async fn a_stored_hash_is_reused_while_size_and_mtime_are_unchanged() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        // A stored value the file content does not have proves the file was not read again.
        local_files::set_sha256(&fixture.pool, file.id, "cached")
            .await
            .unwrap();
        let file = fixture.row(file.id).await;

        let hash = fixture.hash(&file).await.unwrap();

        assert_eq!(hash.sha256, "cached");
        assert!(hash.reused);
    }

    #[tokio::test]
    async fn a_changed_mtime_or_size_means_hashing_again() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        local_files::set_sha256(&fixture.pool, file.id, "cached")
            .await
            .unwrap();
        let path = absolute_path(&fixture.folder_path(), "a.pdf");

        // Same size, other mtime.
        set_mtime(&path, SystemTime::now() - Duration::from_secs(3600));
        let stale = fixture.row(file.id).await;
        let hash = fixture.hash(&stale).await.unwrap();
        assert_eq!(hash.sha256, ABC);
        assert!(!hash.reused);
        let row = fixture.row(file.id).await;
        assert_eq!(row.sha256.as_deref(), Some(ABC));
        assert_eq!(row.mtime, hash.mtime);
        assert_ne!(row.mtime, file.mtime);

        // Other size.
        fs::write(&path, b"").unwrap();
        let hash = fixture.hash(&row).await.unwrap();
        assert_eq!(hash.sha256, EMPTY);
        assert_eq!(hash.size, 0);
        assert_eq!(fixture.row(file.id).await.size, 0);
    }

    #[tokio::test]
    async fn a_file_that_differs_from_its_row_goes_back_to_pending() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        local_files::mark_synchronized(&fixture.pool, file.id, Some(7), ABC)
            .await
            .unwrap();
        local_files::set_sha256(&fixture.pool, file.id, ABC)
            .await
            .unwrap();
        let stale = fixture.row(file.id).await;
        fs::write(absolute_path(&fixture.folder_path(), "a.pdf"), b"abcd").unwrap();

        let hash = fixture.hash(&stale).await.unwrap();

        let row = fixture.row(file.id).await;
        assert_eq!(row.sha256.as_deref(), Some(hash.sha256.as_str()));
        assert_eq!(hash.sha256, sha256_hex(b"abcd"));
        assert_eq!(row.state, local_files::LocalFileState::Pending);
        assert_eq!(row.linked_document_id, Some(7));
        assert_eq!(row.last_uploaded_sha256.as_deref(), Some(ABC));
    }

    #[tokio::test]
    async fn a_row_updated_while_hashing_keeps_its_cleared_hash() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        // The scanner recorded newer values after the hasher took the row.
        local_files::upsert_discovered(&fixture.pool, fixture.folder_id, "a.pdf", 99, 1)
            .await
            .unwrap();
        let stored = local_files::set_hashes_if_unchanged(
            &fixture.pool,
            file.id,
            file.size,
            file.mtime,
            ABC,
            None,
        )
        .await
        .unwrap();
        assert!(!stored);
        assert_eq!(fixture.row(file.id).await.sha256, None);
    }

    #[tokio::test]
    async fn a_file_that_became_a_link_is_missing_even_with_a_stored_hash() {
        use crate::watched_folders::admission::test_links::move_behind_link;
        for moved in ["Inbox/a.pdf", "Inbox"] {
            let fixture = Fixture::new().await;
            let file = fixture.add("Inbox/a.pdf", b"abc").await;
            fixture.hash(&file).await.unwrap();
            let file = fixture.row(file.id).await;
            assert!(file.sha256.is_some());
            let outside = tempfile::tempdir().unwrap();
            let path = absolute_path(&fixture.folder_path(), moved);
            if !move_behind_link(&path, outside.path()) {
                continue;
            }

            let result = fixture.hash(&file).await;

            assert!(
                matches!(result, Err(HashError::Missing)),
                "{moved}: {result:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_deleted_file_is_missing() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        fs::remove_file(absolute_path(&fixture.folder_path(), "a.pdf")).unwrap();

        let result = fixture.hash(&file).await;

        assert!(matches!(result, Err(HashError::Missing)), "{result:?}");
        assert_eq!(fixture.row(file.id).await.sha256, None);
    }

    #[tokio::test]
    async fn a_cancelled_folder_hashes_nothing() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"abc").await;
        let cancellations = crate::watched_folders::cancel::FolderCancellations::default();
        let token = cancellations.token(fixture.folder_id);
        cancellations.cancel(fixture.folder_id);

        let result = Hasher::default()
            .hash_of(
                &fixture.pool,
                &fixture.folder_path(),
                &file,
                ChecksumKind::Sha256,
                &token,
            )
            .await;

        assert!(matches!(result, Err(HashError::Cancelled)), "{result:?}");
        assert_eq!(fixture.row(file.id).await.sha256, None);
    }

    #[tokio::test]
    async fn hashing_leaves_the_file_byte_for_byte_untouched() {
        let fixture = Fixture::new().await;
        let file = fixture.add("a.pdf", b"original").await;
        let path = absolute_path(&fixture.folder_path(), "a.pdf");
        let before = fs::metadata(&path).unwrap().modified().unwrap();

        fixture.hash(&file).await.unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn at_most_four_files_are_hashed_at_once() {
        let hasher = Hasher::default();
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..12 {
            let hasher = hasher.clone();
            let running = running.clone();
            let most = most.clone();
            tasks.spawn(async move {
                hasher
                    .run_blocking(move || {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(50));
                        running.fetch_sub(1, Ordering::SeqCst);
                    })
                    .await
            });
        }
        while tasks.join_next().await.is_some() {}
        assert_eq!(most.load(Ordering::SeqCst), MAX_PARALLEL_HASHES);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn files_hashed_in_parallel_each_get_their_own_hash() {
        let fixture = Arc::new(Fixture::new().await);
        let mut files = Vec::new();
        for index in 0..10 {
            let content = format!("file number {index}").repeat(10_000);
            let file = fixture
                .add(&format!("f{index}.pdf"), content.as_bytes())
                .await;
            files.push((file, sha256_hex(content.as_bytes())));
        }
        let hasher = Hasher::default();
        let mut tasks = tokio::task::JoinSet::new();
        for (file, expected) in files {
            let fixture = fixture.clone();
            let hasher = hasher.clone();
            tasks.spawn(async move {
                let hash = hasher
                    .hash_of(
                        &fixture.pool,
                        &fixture.folder_path(),
                        &file,
                        ChecksumKind::Sha256,
                        &CancelToken::default(),
                    )
                    .await
                    .unwrap();
                assert_eq!(hash.sha256, expected);
                assert_eq!(
                    fixture.row(file.id).await.sha256.as_deref(),
                    Some(expected.as_str())
                );
            });
        }
        while let Some(result) = tasks.join_next().await {
            result.unwrap();
        }
    }

    /// Hashing a 500 MB file must not load it into memory.
    #[test]
    fn hashing_500_mb_keeps_memory_growth_below_100_mb() {
        const SIZE: usize = 500 * 1024 * 1024;
        const LIMIT: usize = 100 * 1024 * 1024;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.pdf");
        let mut expected = Sha256::new();
        {
            let mut out = std::io::BufWriter::new(File::create(&path).unwrap());
            let mut block = vec![0u8; CHUNK_SIZE];
            for index in 0..SIZE / CHUNK_SIZE {
                for (offset, byte) in block.iter_mut().enumerate() {
                    *byte = (offset as u32).wrapping_mul(31).wrapping_add(index as u32) as u8;
                }
                expected.update(&block);
                out.write_all(&block).unwrap();
            }
            out.flush().unwrap();
        }
        let expected = format!("{:x}", expected.finalize());

        let baseline = resident_bytes();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sampler = {
            let done = done.clone();
            std::thread::spawn(move || {
                let mut peak = resident_bytes();
                while !done.load(Ordering::Acquire) {
                    peak = peak.max(resident_bytes());
                    std::thread::sleep(Duration::from_millis(5));
                }
                peak.max(resident_bytes())
            })
        };
        let actual = hash_file(&path, &CancelToken::default()).unwrap();
        done.store(true, Ordering::Release);
        let peak = sampler.join().unwrap();

        assert_eq!(actual, expected);
        let growth = peak.saturating_sub(baseline);
        assert!(
            growth < LIMIT,
            "resident memory grew by {} MiB",
            growth / 1024 / 1024
        );
    }

    fn resident_bytes() -> usize {
        memory_stats::memory_stats()
            .expect("resident memory is readable on this platform")
            .physical_mem
    }
}
