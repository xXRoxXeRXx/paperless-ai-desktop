//! Local SQLite state (ADR-0006): the app database with the Account list and the app settings, and
//! one database per Account with everything that belongs to it. One module per table group.

pub mod accounts;
pub mod activity;
pub mod folders;
pub mod local_files;
pub mod remote_checksums;
pub mod settings;
pub mod sync_state;
mod time;

pub use time::{now_ms, to_ms};

use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// File name of the app database inside the app data directory.
const APP_DATABASE_FILE: &str = "app.db";
/// Folder of the Account databases inside the app data directory.
const ACCOUNTS_FOLDER: &str = "accounts";

static APP_MIGRATIONS: Migrator = sqlx::migrate!("./migrations/app");
static ACCOUNT_MIGRATIONS: Migrator = sqlx::migrate!("./migrations/account");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("the database directory could not be created: {0}")]
    CreateDir(#[from] std::io::Error),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// Where the app database lives inside an app data directory.
pub fn app_database_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(APP_DATABASE_FILE)
}

/// Where the database of the Account `id` lives inside an app data directory.
pub fn account_database_path(app_data_dir: &Path, id: i64) -> PathBuf {
    app_data_dir.join(ACCOUNTS_FOLDER).join(format!("{id}.db"))
}

/// Opens (creating if missing) the app database at `path` and brings its schema up to date.
pub async fn open_app(path: &Path) -> Result<SqlitePool, DbError> {
    open(path, &APP_MIGRATIONS).await
}

/// Opens (creating if missing) the Account database at `path` and brings its schema up to date.
pub async fn open_account(path: &Path) -> Result<SqlitePool, DbError> {
    open(path, &ACCOUNT_MIGRATIONS).await
}

async fn open(path: &Path, migrations: &Migrator) -> Result<SqlitePool, DbError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(30));

    // SQLite permits one writer at a time; a single pooled connection serializes queries in
    // memory and avoids SQLITE_BUSY contention across parallel upload workers.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(options)
        .await?;
    migrations.run(&pool).await?;
    Ok(pool)
}

/// Deletes the database file at `path` with its `-wal` and `-shm` files. Missing ones are fine.
pub fn delete_files(path: &Path) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Deletes the files of every Account database whose id is not in `known`: a removal that was cut
/// short left them behind. Other files stay. What cannot be deleted is logged and tried again at the
/// next start.
pub fn delete_unlisted_accounts(app_data_dir: &Path, known: &[i64]) {
    let folder = app_data_dir.join(ACCOUNTS_FOLDER);
    let files = match std::fs::read_dir(&folder) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("cannot look for left over Account databases: {error}");
            return;
        }
    };
    let unlisted: BTreeSet<i64> = files
        .flatten()
        .filter_map(|file| account_id_of(file.file_name().to_str()?))
        .filter(|id| !known.contains(id))
        .collect();
    for id in unlisted {
        match delete_files(&account_database_path(app_data_dir, id)) {
            Ok(()) => log::info!("Account {id}: left over database deleted"),
            Err(error) => log::warn!("Account {id}: cannot delete the left over database: {error}"),
        }
    }
}

/// The Account a file in [`ACCOUNTS_FOLDER`] belongs to; `None` when it is not a file of ours.
fn account_id_of(file_name: &str) -> Option<i64> {
    let database = file_name
        .strip_suffix("-wal")
        .or_else(|| file_name.strip_suffix("-shm"))
        .unwrap_or(file_name);
    let id: i64 = database.strip_suffix(".db")?.parse().ok()?;
    // Not `+1.db` or `01.db`.
    (database == format!("{id}.db")).then_some(id)
}

/// A private in-memory Account database.
#[cfg(test)]
pub(crate) async fn test_pool() -> SqlitePool {
    in_memory(&ACCOUNT_MIGRATIONS).await
}

/// A private in-memory app database.
#[cfg(test)]
pub(crate) async fn test_app_pool() -> SqlitePool {
    in_memory(&APP_MIGRATIONS).await
}

#[cfg(test)]
async fn in_memory(migrations: &Migrator) -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    // One connection: every in-memory connection would otherwise get its own empty database.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("in-memory database opens");
    migrations.run(&pool).await.expect("migrations run");
    pool
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn tables(pool: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx_%' ORDER BY name",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn the_app_database_holds_only_the_accounts_and_the_settings() {
        assert_eq!(
            tables(&test_app_pool().await).await,
            ["accounts", "settings"]
        );
    }

    #[tokio::test]
    async fn an_account_database_holds_everything_of_one_account() {
        assert_eq!(
            tables(&test_pool().await).await,
            [
                "activity",
                "local_files",
                "remote_checksums",
                "settings",
                "sync_state",
                "watched_folders"
            ]
        );
    }

    #[tokio::test]
    async fn the_accounts_of_earlier_versions_survive_without_their_own_name() {
        let before = Migrator {
            migrations: APP_MIGRATIONS.migrations[..1].to_vec().into(),
            ..Migrator::DEFAULT
        };
        let pool = in_memory(&before).await;
        sqlx::query(
            "INSERT INTO accounts (kind, instance_url, user_id, display_name, name, added_at) \
             VALUES ('paperlessAi', 'https://paperless.example', '1', 'Anna', 'Private', 5)",
        )
        .execute(&pool)
        .await
        .unwrap();
        APP_MIGRATIONS.run(&pool).await.unwrap();
        let stored = accounts::list(&pool).await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!((stored[0].id, stored[0].added_at), (1, 5));
        assert_eq!(stored[0].display_name, "Anna");
    }

    #[tokio::test]
    async fn the_local_files_of_earlier_versions_survive_the_sent_files_migration() {
        let before = Migrator {
            migrations: ACCOUNT_MIGRATIONS.migrations[..1].to_vec().into(),
            ..Migrator::DEFAULT
        };
        let pool = in_memory(&before).await;
        let folder =
            sqlx::query("INSERT INTO watched_folders (path, added_at) VALUES ('/scans', 1)")
                .execute(&pool)
                .await
                .unwrap()
                .last_insert_rowid();
        sqlx::query(
            "INSERT INTO local_files (id, watched_folder_id, relative_path, size, mtime, sha256, md5, \
             state, linked_document_id, duplicate_copy_document_id, last_uploaded_sha256, \
             upload_started_sha256, task_id, task_sha256, task_started_at, task_version_of, \
             failure_code, failure_reason, attempts, next_attempt_at, updated_at) \
             VALUES (5, ?, 'a.pdf', 1, 2, 'sha', 'md5', 'failed', 3, 4, 'last', 'started', 'task', \
             'task sha', 6, 7, 'offline', 'reason', 8, 9, 10)",
        )
        .bind(folder)
        .execute(&pool)
        .await
        .unwrap();

        ACCOUNT_MIGRATIONS.run(&pool).await.unwrap();

        let expected = local_files::LocalFile {
            id: 5,
            watched_folder_id: Some(folder),
            sent_from: None,
            relative_path: "a.pdf".into(),
            size: 1,
            mtime: 2,
            sha256: Some("sha".into()),
            md5: Some("md5".into()),
            state: local_files::LocalFileState::Failed,
            linked_document_id: Some(3),
            duplicate_copy_document_id: Some(4),
            last_uploaded_sha256: Some("last".into()),
            upload_started_sha256: Some("started".into()),
            task_id: Some("task".into()),
            task_sha256: Some("task sha".into()),
            task_started_at: Some(6),
            task_version_of: Some(7),
            failure_code: Some(crate::failure::FailureCode::Offline),
            failure_reason: Some("reason".into()),
            attempts: 8,
            next_attempt_at: Some(9),
            updated_at: 10,
        };
        assert_eq!(local_files::get(&pool, 5).await.unwrap(), Some(expected));
        // Folders of earlier versions go on without a tag.
        let watched = folders::get_folder(&pool, folder).await.unwrap().unwrap();
        assert_eq!((watched.tag, watched.tag_refused), (None, false));
        // Ids go on, and removing the folder still removes its Local Files.
        let next = local_files::upsert_discovered(&pool, folder, "b.pdf", 1, 1)
            .await
            .unwrap();
        assert_eq!(next.id, 6);
        folders::remove_folder(&pool, folder).await.unwrap();
        assert_eq!(local_files::get(&pool, 5).await.unwrap(), None);
    }

    #[tokio::test]
    async fn both_databases_keep_their_data_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let app = app_database_path(&dir.path().join("nested"));
        let account = account_database_path(&dir.path().join("nested"), 7);
        assert!(app.ends_with("nested/app.db"));
        assert!(account.ends_with("nested/accounts/7.db"));

        for run in 0..2 {
            let app = open_app(&app).await.expect("app database opens");
            let account = open_account(&account)
                .await
                .expect("Account database opens");
            for pool in [app, account] {
                let expected = (run > 0).then_some(42);
                assert_eq!(settings::get(&pool, "probe").await.unwrap(), expected);
                settings::set(&pool, "probe", &42).await.unwrap();
                pool.close().await;
            }
        }
    }

    #[tokio::test]
    async fn deletes_a_database_with_its_side_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.db");
        for name in ["1.db", "1.db-wal", "1.db-shm", "2.db"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        delete_files(&path).unwrap();
        delete_files(&path).expect("nothing left to delete is fine");
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["2.db"]);
    }

    #[test]
    fn deletes_only_the_databases_of_unlisted_accounts() {
        let dir = tempfile::tempdir().unwrap();
        delete_unlisted_accounts(dir.path(), &[]);
        let accounts = dir.path().join("accounts");
        std::fs::create_dir(&accounts).unwrap();
        let kept = ["01.db", "1.db", "1.db-wal", "2.db.bak", "notes.txt"];
        // Of Account 3 only a side file is left.
        for name in kept.into_iter().chain(["2.db", "2.db-shm", "3.db-wal"]) {
            std::fs::write(accounts.join(name), "x").unwrap();
        }
        delete_unlisted_accounts(dir.path(), &[1]);
        let mut left: Vec<_> = std::fs::read_dir(&accounts)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, kept);
    }
}
