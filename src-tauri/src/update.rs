//! Self-update around Synchronization. The update itself (check, download, install, restart) runs
//! through `tauri-plugin-updater` and `tauri-plugin-process` from the frontend, as in Lymic. What
//! the backend adds: an update never installs while a Local File is being uploaded. Before the
//! install, Synchronization is paused and the running files are waited for; whether it was running
//! is stored, so the restarted app resumes it. A paused sync stays paused.

use crate::db::settings;
use crate::db::sync_state;
use crate::sync::control::SyncControl;
use sqlx::SqlitePool;
use std::time::Duration;

/// `settings` key: Synchronization was paused for an update and resumes after the restart.
pub const RESUME_AFTER_UPDATE_SETTING: &str = "update.resume_after_restart";

/// How long the install waits for running uploads before giving up.
pub const WAIT_FOR_UPLOADS: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("uploads are still running")]
    UploadsStillRunning,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Settings(#[from] settings::SettingsError),
}

/// Pauses Synchronization for the update and waits for the running Local Files. Remembers whether
/// it was running. On a timeout the pause stays: call [`abandon`] to undo it.
pub(crate) async fn prepare(
    pool: &SqlitePool,
    control: &SyncControl,
    wait: Duration,
) -> Result<(), UpdateError> {
    log::info!("update: preparing the install");
    if !control.is_paused() {
        settings::set(pool, RESUME_AFTER_UPDATE_SETTING, &true).await?;
        control.pause(pool).await?;
    }
    if control.wait_until_idle(wait).await {
        log::info!("update: Synchronization is idle, installing");
        Ok(())
    } else {
        log::warn!("update: uploads still running after {} s", wait.as_secs());
        Err(UpdateError::UploadsStillRunning)
    }
}

/// The update did not install: resumes Synchronization if [`prepare`] paused it. Returns whether
/// it resumed.
pub(crate) async fn abandon(pool: &SqlitePool, control: &SyncControl) -> Result<bool, UpdateError> {
    if !take_resume_flag(pool).await? {
        return Ok(false);
    }
    control.resume(pool).await?;
    log::info!("update: not installed, Synchronization resumed");
    Ok(true)
}

/// At start, before the `SyncControl` is loaded: un-pauses a sync that was paused only for the
/// update. Returns whether it did.
pub async fn resume_after_restart(pool: &SqlitePool) -> Result<bool, UpdateError> {
    if !take_resume_flag(pool).await? {
        return Ok(false);
    }
    sync_state::set_paused(pool, false).await?;
    log::info!("update: installed, Synchronization resumes");
    Ok(true)
}

async fn take_resume_flag(pool: &SqlitePool) -> Result<bool, UpdateError> {
    let flagged = settings::get::<bool>(pool, RESUME_AFTER_UPDATE_SETTING)
        .await
        .ok()
        .flatten()
        .unwrap_or(false);
    if flagged {
        settings::delete(pool, RESUME_AFTER_UPDATE_SETTING).await?;
    }
    Ok(flagged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const SHORT: Duration = Duration::from_millis(50);

    #[tokio::test]
    async fn a_running_sync_is_paused_for_the_update_and_resumes_after_the_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = db::account_database_path(dir.path(), 1);
        let pool = db::open_account(&path).await.unwrap();
        let control = SyncControl::load(&pool).await.unwrap();

        prepare(&pool, &control, SHORT).await.unwrap();
        assert!(control.is_paused());
        assert!(sync_state::get(&pool).await.unwrap().paused);
        pool.close().await;

        // The installer restarts the app.
        let pool = db::open_account(&path).await.unwrap();
        assert!(resume_after_restart(&pool).await.unwrap());
        let control = SyncControl::load(&pool).await.unwrap();
        assert!(!control.is_paused());
        // Only once: a later start leaves the state alone.
        assert!(!resume_after_restart(&pool).await.unwrap());
        pool.close().await;
    }

    #[tokio::test]
    async fn a_paused_sync_stays_paused_after_the_update() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        control.pause(&pool).await.unwrap();

        prepare(&pool, &control, SHORT).await.unwrap();
        assert!(!resume_after_restart(&pool).await.unwrap());
        assert!(sync_state::get(&pool).await.unwrap().paused);
        assert!(!abandon(&pool, &control).await.unwrap());
        assert!(control.is_paused());
    }

    #[tokio::test]
    async fn waits_for_running_uploads_before_the_install() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let upload = control.track_file();

        let prepared = {
            let (pool, control) = (pool.clone(), control.clone());
            tokio::spawn(async move { prepare(&pool, &control, Duration::from_secs(5)).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!prepared.is_finished(), "an upload is still running");
        assert!(control.is_paused(), "no new file starts meanwhile");
        drop(upload);
        prepared.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn an_upload_that_does_not_finish_in_time_stops_the_update_and_abandon_resumes() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let _upload = control.track_file();

        let error = prepare(&pool, &control, SHORT).await.unwrap_err();
        assert!(matches!(error, UpdateError::UploadsStillRunning));
        assert!(control.is_paused());

        assert!(abandon(&pool, &control).await.unwrap());
        assert!(!control.is_paused());
        assert!(!sync_state::get(&pool).await.unwrap().paused);
        assert!(!resume_after_restart(&pool).await.unwrap(), "flag is gone");
    }
}
