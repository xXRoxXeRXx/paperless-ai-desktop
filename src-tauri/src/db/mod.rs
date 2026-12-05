//! Local SQLite state: the pool, migrations and one module per table group.

pub mod account_binding;
pub mod activity;
pub mod folders;
pub mod local_files;
pub mod remote_checksums;
pub mod settings;
pub mod sync_state;
mod time;

pub use time::{now_ms, to_ms};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// File name of the database inside the app data directory.
pub const DATABASE_FILE_NAME: &str = "paperless-ai-desktop.db";

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("the app data directory is not available: {0}")]
    AppDataDir(String),
    #[error("the database directory could not be created: {0}")]
    CreateDir(#[from] std::io::Error),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// Opens the database in the app data directory and brings its schema up to date.
pub async fn init(app: &AppHandle) -> Result<SqlitePool, DbError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| DbError::AppDataDir(error.to_string()))?;
    open(&database_path(&dir)).await
}

/// Where the database lives inside an app data directory.
pub fn database_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(DATABASE_FILE_NAME)
}

/// Opens (creating if missing) the database at `path` and runs all pending migrations.
pub async fn open(path: &Path) -> Result<SqlitePool, DbError> {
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
    migrate(&pool).await?;
    Ok(pool)
}

/// Runs every migration in `src-tauri/migrations/` that has not run yet.
pub async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

/// A private in-memory database with all migrations applied.
#[cfg(test)]
pub(crate) async fn test_pool() -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    // One connection: every in-memory connection would otherwise get its own empty database.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("in-memory database opens");
    migrate(&pool).await.expect("migrations run");
    pool
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn table_exists(pool: &SqlitePool, name: &str) -> bool {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
            == 1
    }

    #[tokio::test]
    async fn migrations_create_app_settings() {
        let pool = test_pool().await;
        assert!(table_exists(&pool, "app_settings").await);

        let applied: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(applied.first(), Some(&1));
    }

    #[tokio::test]
    async fn migrations_are_idempotent() {
        let pool = test_pool().await;
        migrate(&pool).await.expect("second run is a no-op");
        assert!(table_exists(&pool, "app_settings").await);
    }

    #[tokio::test]
    async fn open_creates_the_file_and_keeps_data_across_restarts() {
        let dir = std::env::temp_dir().join(format!(
            "paperless-ai-desktop-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = database_path(&dir.join("nested"));

        let pool = open(&path).await.expect("database opens");
        assert!(path.exists());
        settings::set(&pool, "probe", &42).await.unwrap();
        pool.close().await;

        let reopened = open(&path).await.expect("database reopens");
        assert_eq!(
            settings::get::<i64>(&reopened, "probe").await.unwrap(),
            Some(42)
        );
        reopened.close().await;

        std::fs::remove_dir_all(&dir).ok();
    }
}
