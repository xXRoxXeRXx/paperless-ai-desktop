//! Single facade for controlling Synchronization and observing its state.
//!
//! Keeps [`SyncControl`] (durable pause flag, wake-up signal, in-flight file count) and
//! [`SyncStatusBoard`] (the state shown in the main window and tray) in step so no caller outside
//! `sync/` has to coordinate them by hand.

use super::control::{SigningOut, StartRefresh, SyncControl};
use super::progress::ProgressSink;
use super::queue_runner::ServiceContext;
use super::status::{StatusListener, SyncStatus, SyncStatusBoard};
use crate::hashing::Hasher;
use crate::update::{self, UpdateError};
use crate::watched_folders::availability::FolderAvailability;
use crate::watched_folders::cancel::FolderCancellations;
use sqlx::SqlitePool;
use std::time::Duration;

/// How long a sign-out, or stopping an Account, waits for the Local Files being worked on (an upload already sent) to finish.
pub const SIGN_OUT_WAIT: Duration = Duration::from_secs(10);

/// Facade over `SyncControl`, `SyncStatusBoard` and the database pool. Cheap to clone.
#[derive(Clone)]
pub struct SyncEngine {
    pool: SqlitePool,
    control: SyncControl,
    status: SyncStatusBoard,
    start_refresh: StartRefresh,
}

impl SyncEngine {
    /// Loads the stored pause state from the database and initializes the status board to match.
    pub async fn load(pool: SqlitePool, listener: StatusListener) -> Result<Self, sqlx::Error> {
        let control = SyncControl::load(&pool).await?;
        let initial = if control.is_paused() {
            SyncStatus::Paused
        } else {
            SyncStatus::Synchronized
        };
        let status = SyncStatusBoard::with_initial(initial, listener);
        Ok(Self {
            pool,
            control,
            status,
            start_refresh: StartRefresh::pending(),
        })
    }

    /// Wraps an existing control and status board (useful in tests that need direct access to
    /// `SyncControl::track_file` or `SyncControl::wait`).
    #[cfg(test)]
    pub(crate) fn from_parts(
        pool: SqlitePool,
        control: SyncControl,
        status: SyncStatusBoard,
    ) -> Self {
        Self {
            pool,
            control,
            status,
            start_refresh: StartRefresh::finished(),
        }
    }

    /// Builds the [`ServiceContext`] for [`super::queue_runner::run_service`]. `app_pool` is the app
    /// database.
    pub fn service_context(
        &self,
        app_pool: SqlitePool,
        hasher: Hasher,
        cancellations: FolderCancellations,
        availability: FolderAvailability,
        progress: ProgressSink,
    ) -> ServiceContext {
        ServiceContext {
            pool: self.pool.clone(),
            app_pool,
            hasher,
            cancellations,
            availability,
            progress,
            control: self.control.clone(),
            status: self.status.clone(),
            start_refresh: self.start_refresh.clone(),
        }
    }

    /// The start refresh is over (whether or not the Instance answered): the queue runner's first
    /// run, which waits for it, may start.
    pub fn start_refresh_finished(&self) {
        self.start_refresh.finish();
    }

    /// Whether Synchronization is paused.
    pub fn is_paused(&self) -> bool {
        self.control.is_paused()
    }

    /// Current overall Synchronization state.
    pub fn status(&self) -> SyncStatus {
        self.status.get()
    }

    /// Pauses Synchronization: stored first, then the in-memory flag. The status becomes `Paused`,
    /// unless the user has to sign in first ([`SyncStatusBoard::set_paused`]).
    pub async fn pause(&self) -> Result<(), sqlx::Error> {
        self.control.pause(&self.pool).await?;
        self.status.set_paused();
        Ok(())
    }

    /// Resumes Synchronization, wakes the runner, and clears `Paused` status.
    pub async fn resume(&self) -> Result<(), sqlx::Error> {
        self.control.resume(&self.pool).await?;
        self.clear_paused_status();
        Ok(())
    }

    /// Before an update installs: pauses Synchronization and waits for running uploads (at most
    /// [`update::WAIT_FOR_UPLOADS`]). Keeps the status board in step even if the wait times out.
    pub async fn prepare_update(&self) -> Result<(), UpdateError> {
        self.prepare_update_within(update::WAIT_FOR_UPLOADS).await
    }

    /// Like [`Self::prepare_update`], with a caller-chosen timeout.
    pub async fn prepare_update_within(&self, wait: Duration) -> Result<(), UpdateError> {
        let result = update::prepare(&self.pool, &self.control, wait).await;
        if self.control.is_paused() {
            self.status.set_paused();
        }
        result
    }

    /// The update did not install: resumes Synchronization if [`Self::prepare_update`] paused it
    /// and clears `Paused` status. Returns whether it resumed.
    pub async fn abandon_update(&self) -> Result<bool, UpdateError> {
        let resumed = update::abandon(&self.pool, &self.control).await?;
        if resumed {
            self.clear_paused_status();
        }
        Ok(resumed)
    }

    /// After a sign-in: clears a pending `SignInRequired`, `CompanionMode`, `HttpRefused` or `ProxyRefused` state and wakes the
    /// runner if one was cleared. Returns whether the state was cleared.
    pub fn after_sign_in(&self) -> bool {
        let cleared = self.status.clear_after_sign_in();
        if cleared {
            self.control.wake();
        }
        cleared
    }

    /// Removes (sign-out) or replaces (another sign-in) the credentials with `change` after stopping
    /// the running Synchronization: no new file or call to the Instance starts with the old ones once
    /// this is called, and running files get [`SIGN_OUT_WAIT`] to finish first. No run starts until
    /// `change` is done. The state shown then becomes neutral (Synchronized, or Paused); when `change`
    /// fails it stays, because it still describes the credentials that are stored.
    pub async fn change_credentials<T, E>(
        &self,
        change: impl std::future::Future<Output = Result<T, E>>,
    ) -> Result<T, E> {
        let signing_out = self.stop_run().await;
        let result = change.await;
        // Before the guard is dropped: that wakes the runner, whose next run sets its own state.
        if result.is_ok() {
            self.status.set(if self.control.is_paused() {
                SyncStatus::Paused
            } else {
                SyncStatus::Synchronized
            });
        }
        drop(signing_out);
        result
    }

    /// Stops the running Synchronization: no new file or call to the Instance starts from now on, and
    /// running files get [`SIGN_OUT_WAIT`] to finish. No run starts until the returned guard is
    /// dropped.
    pub async fn stop_run(&self) -> SigningOut {
        self.stop_run_within(SIGN_OUT_WAIT).await
    }

    /// Like [`Self::stop_run`], with a caller-chosen wait.
    pub async fn stop_run_within(&self, wait: Duration) -> SigningOut {
        let stopping = self.control.begin_sign_out();
        if !self.control.wait_until_idle(wait).await {
            log::warn!(
                "stopping Synchronization: {} Local File(s) still running after {} s",
                self.control.running_files(),
                wait.as_secs()
            );
        }
        stopping
    }

    /// Plays a Local File being worked on, until the returned guard is dropped.
    #[cfg(test)]
    pub(crate) fn track_file(&self) -> super::control::RunningFile {
        self.control.track_file()
    }

    /// Lets a waiting runner look for work now.
    pub fn wake(&self) {
        self.control.wake();
    }

    fn clear_paused_status(&self) {
        // The runner, woken now, reports Synchronizing when work is due.
        if self.status.get() == SyncStatus::Paused {
            self.status.set(SyncStatus::Synchronized);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::sync::{Arc, Mutex};

    const SHORT: Duration = Duration::from_millis(50);

    fn recording_listener() -> (StatusListener, Arc<Mutex<Vec<SyncStatus>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (
            Arc::new(move |status| sink.lock().unwrap().push(status)),
            seen,
        )
    }

    #[tokio::test]
    async fn pause_and_resume_keep_control_and_status_in_step() {
        let pool = db::test_pool().await;
        let (listener, seen) = recording_listener();
        let engine = SyncEngine::load(pool, listener).await.unwrap();

        assert!(!engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Synchronized);

        engine.pause().await.unwrap();
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);

        engine.resume().await.unwrap();
        assert!(!engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Synchronized);
        assert_eq!(
            *seen.lock().unwrap(),
            [SyncStatus::Paused, SyncStatus::Synchronized]
        );
    }

    #[tokio::test]
    async fn load_starts_paused_when_database_flag_is_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = db::account_database_path(dir.path(), 1);

        let pool = db::open_account(&path).await.unwrap();
        let engine = SyncEngine::load(pool.clone(), Arc::new(|_| {}))
            .await
            .unwrap();
        engine.pause().await.unwrap();
        pool.close().await;

        let pool = db::open_account(&path).await.unwrap();
        let (listener, seen) = recording_listener();
        let engine = SyncEngine::load(pool.clone(), listener).await.unwrap();
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);
        assert!(
            seen.lock().unwrap().is_empty(),
            "initial state should not emit a spurious transition"
        );
        pool.close().await;
    }

    #[tokio::test]
    async fn resume_leaves_non_paused_status_alone() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let (listener, seen) = recording_listener();
        let status = SyncStatusBoard::with_initial(SyncStatus::Offline, listener);
        let engine = SyncEngine::from_parts(pool, control, status);

        engine.resume().await.unwrap();
        assert!(!engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Offline);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_pause_does_not_hide_that_the_user_has_to_sign_in() {
        for blocked in [SyncStatus::SignInRequired, SyncStatus::CompanionMode] {
            let pool = db::test_pool().await;
            let control = SyncControl::load(&pool).await.unwrap();
            let (listener, seen) = recording_listener();
            let status = SyncStatusBoard::with_initial(blocked, listener);
            let engine = SyncEngine::from_parts(pool, control, status);

            engine.pause().await.unwrap();
            assert!(engine.is_paused());
            assert_eq!(engine.status(), blocked);
            engine.resume().await.unwrap();
            assert!(!engine.is_paused());
            assert_eq!(engine.status(), blocked);

            engine.prepare_update_within(SHORT).await.unwrap();
            assert!(engine.is_paused());
            assert_eq!(engine.status(), blocked);
            assert!(engine.abandon_update().await.unwrap());
            assert_eq!(engine.status(), blocked);
            assert!(seen.lock().unwrap().is_empty());

            // Signed in again, the pause holds and shows.
            engine.pause().await.unwrap();
            let changed: Result<(), &str> = engine.change_credentials(async { Ok(()) }).await;
            changed.unwrap();
            assert_eq!(engine.status(), SyncStatus::Paused);
        }
    }

    #[tokio::test]
    async fn prepare_update_pauses_and_abandon_update_resumes_a_running_sync() {
        let pool = db::test_pool().await;
        let (listener, seen) = recording_listener();
        let engine = SyncEngine::load(pool, listener).await.unwrap();

        engine.prepare_update_within(SHORT).await.unwrap();
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);

        assert!(engine.abandon_update().await.unwrap());
        assert!(!engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Synchronized);
        assert_eq!(
            *seen.lock().unwrap(),
            [SyncStatus::Paused, SyncStatus::Synchronized]
        );
    }

    #[tokio::test]
    async fn prepare_update_and_abandon_update_keep_an_already_paused_sync_paused() {
        let pool = db::test_pool().await;
        let (listener, seen) = recording_listener();
        let engine = SyncEngine::load(pool, listener).await.unwrap();

        engine.pause().await.unwrap();
        engine.prepare_update_within(SHORT).await.unwrap();
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);

        assert!(!engine.abandon_update().await.unwrap());
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);
        assert_eq!(*seen.lock().unwrap(), [SyncStatus::Paused]);
    }

    #[tokio::test]
    async fn prepare_update_timeout_still_sets_paused_and_abandon_resumes() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let (listener, seen) = recording_listener();
        let status = SyncStatusBoard::new(listener);
        let engine = SyncEngine::from_parts(pool, control.clone(), status);

        let _upload = control.track_file();
        let error = engine.prepare_update_within(SHORT).await.unwrap_err();
        assert!(matches!(error, UpdateError::UploadsStillRunning));
        assert!(engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Paused);

        assert!(engine.abandon_update().await.unwrap());
        assert!(!engine.is_paused());
        assert_eq!(engine.status(), SyncStatus::Synchronized);
        assert_eq!(
            *seen.lock().unwrap(),
            [SyncStatus::Paused, SyncStatus::Synchronized]
        );
    }

    #[tokio::test]
    async fn after_sign_in_clears_auth_blocks_and_wakes_the_runner() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let (listener, seen) = recording_listener();
        let status = SyncStatusBoard::with_initial(SyncStatus::SignInRequired, listener);
        let engine = SyncEngine::from_parts(pool, control.clone(), status);

        let waiter = control.clone();
        let waiting = tokio::spawn(async move { waiter.wait(Duration::from_secs(30)).await });
        tokio::task::yield_now().await;

        assert!(engine.after_sign_in());
        assert_eq!(engine.status(), SyncStatus::Synchronized);
        assert_eq!(*seen.lock().unwrap(), [SyncStatus::Synchronized]);
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("woken after sign-in")
            .unwrap();

        // Calling again when already Synchronized is a no-op.
        assert!(!engine.after_sign_in());
    }

    #[tokio::test]
    async fn only_a_successful_change_of_the_credentials_makes_the_state_neutral() {
        for before in [SyncStatus::SignInRequired, SyncStatus::Offline] {
            let pool = db::test_pool().await;
            let control = SyncControl::load(&pool).await.unwrap();
            let (listener, seen) = recording_listener();
            let status = SyncStatusBoard::with_initial(before, listener);
            let engine = SyncEngine::from_parts(pool, control, status);

            let failed: Result<(), &str> = engine.change_credentials(async { Err("locked") }).await;
            assert!(failed.is_err());
            assert_eq!(engine.status(), before);
            assert!(seen.lock().unwrap().is_empty());

            let changed: Result<(), &str> = engine.change_credentials(async { Ok(()) }).await;
            assert!(changed.is_ok());
            assert_eq!(engine.status(), SyncStatus::Synchronized);
        }
    }

    #[tokio::test]
    async fn the_state_is_neutral_before_the_runner_may_start_again() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        let blocked = Arc::new(Mutex::new(None));
        let (seen, watched) = (blocked.clone(), control.clone());
        let status = SyncStatusBoard::with_initial(
            SyncStatus::SignInRequired,
            Arc::new(move |_| *seen.lock().unwrap() = Some(watched.is_signing_out())),
        );
        let engine = SyncEngine::from_parts(pool, control.clone(), status);

        let changed: Result<(), &str> = engine.change_credentials(async { Ok(()) }).await;

        changed.unwrap();
        assert_eq!(*blocked.lock().unwrap(), Some(true));
        assert!(!control.is_signing_out());
    }

    #[tokio::test]
    async fn after_sign_in_does_not_clear_paused_or_offline() {
        let pool = db::test_pool().await;
        let (listener, seen) = recording_listener();
        let engine = SyncEngine::load(pool, listener).await.unwrap();

        engine.pause().await.unwrap();
        assert!(!engine.after_sign_in());
        assert_eq!(engine.status(), SyncStatus::Paused);
        assert_eq!(*seen.lock().unwrap(), [SyncStatus::Paused]);
    }
}
