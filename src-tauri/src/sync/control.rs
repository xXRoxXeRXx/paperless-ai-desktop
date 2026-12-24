//! Pause and resume of Synchronization (Lymic: `sync/lifecycle.rs` pause/resume and the pause flag
//! of `sync/runtime.rs`).
//!
//! `sync_state.paused` is the durable answer, so a restart keeps a paused sync paused. The
//! in-memory flag lets the queue runner stop starting files at once instead of at the next block;
//! files already running finish. Resuming wakes the waiting runner so it does not sit out its
//! poll interval.
//!
//! There is no "in progress" state on disk: a Local File stays `pending` until its outcome is
//! written, so work cut off by a crash or reboot is simply pending again at the next start. A
//! new file that reached the Instance before the crash is answered from the `Idempotency-Key`
//! (its SHA-256) when it is sent again (Built-in Archive).

use crate::db::sync_state;
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

/// Whether the start refresh has re-read what the Instance allows (archive mode, API version).
/// The queue runner's first run waits for it, so it does not work with the values the previous
/// app run stored (a Paperless-AI Instance switched to Companion Mode, a Paperless-ngx upgraded
/// to 3.x). Cheap to clone.
#[derive(Clone)]
pub struct StartRefresh {
    done: Arc<tokio::sync::watch::Sender<bool>>,
}

impl StartRefresh {
    /// Not refreshed yet.
    pub fn pending() -> Self {
        Self {
            done: Arc::new(tokio::sync::watch::Sender::new(false)),
        }
    }

    /// Already refreshed (or nothing to wait for).
    #[cfg(test)]
    pub fn finished() -> Self {
        let start = Self::pending();
        start.finish();
        start
    }

    /// The start refresh is over, whether or not the Instance answered.
    pub fn finish(&self) {
        self.done.send_replace(true);
    }

    /// Waits until [`Self::finish`], at most `timeout` (an Instance that does not answer at start
    /// must not hold Synchronization back for long). Returns whether it finished.
    pub async fn wait(&self, timeout: Duration) -> bool {
        let mut done = self.done.subscribe();
        tokio::time::timeout(timeout, done.wait_for(|done| *done))
            .await
            .is_ok_and(|finished| finished.is_ok())
    }
}

/// Shared pause flag and wake-up signal of the queue runner. Cheap to clone.
#[derive(Clone, Default)]
pub struct SyncControl {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    paused: AtomicBool,
    wake: Notify,
    /// Local Files being worked on right now (hash, upload, outcome).
    running: AtomicUsize,
    /// Signalled when `running` drops to zero.
    idle: Notify,
    /// Sign-outs since the app started; a run stops when it changes (see [`SyncControl::begin_sign_out`]).
    sign_outs: AtomicU64,
    /// Sign-outs in progress; no run starts meanwhile.
    signing_out: AtomicUsize,
}

/// A sign-out in progress (or an Account being stopped), until dropped (see [`SyncControl::begin_sign_out`]).
pub struct SigningOut {
    inner: Arc<Inner>,
}

impl Drop for SigningOut {
    fn drop(&mut self) {
        // Counted again, so a run that started while the credentials were removed stops too.
        self.inner.sign_outs.fetch_add(1, Ordering::SeqCst);
        self.inner.signing_out.fetch_sub(1, Ordering::SeqCst);
        self.inner.wake.notify_one();
    }
}

/// Counts one running Local File until dropped (see [`SyncControl::track_file`]).
pub struct RunningFile {
    inner: Arc<Inner>,
}

impl Drop for RunningFile {
    fn drop(&mut self) {
        if self.inner.running.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.inner.idle.notify_waiters();
        }
    }
}

impl SyncControl {
    /// The control as the database left it at the last run.
    pub async fn load(pool: &SqlitePool) -> Result<Self, sqlx::Error> {
        let control = Self::default();
        control
            .inner
            .paused
            .store(sync_state::get(pool).await?.paused, Ordering::SeqCst);
        Ok(control)
    }

    pub fn is_paused(&self) -> bool {
        self.inner.paused.load(Ordering::SeqCst)
    }

    /// Pauses Synchronization: stored first, so a crash right after still finds it paused.
    pub async fn pause(&self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        sync_state::set_paused(pool, true).await?;
        self.inner.paused.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Resumes Synchronization and wakes the runner.
    pub async fn resume(&self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        sync_state::set_paused(pool, false).await?;
        self.inner.paused.store(false, Ordering::SeqCst);
        self.wake();
        Ok(())
    }

    /// Lets a waiting runner look for work now.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    /// A sign-out begins: the running run stops (no new file or call starts) and no run starts
    /// until the returned guard is dropped.
    pub fn begin_sign_out(&self) -> SigningOut {
        self.inner.signing_out.fetch_add(1, Ordering::SeqCst);
        self.inner.sign_outs.fetch_add(1, Ordering::SeqCst);
        SigningOut {
            inner: self.inner.clone(),
        }
    }

    /// Whether a sign-out is in progress.
    pub fn is_signing_out(&self) -> bool {
        self.inner.signing_out.load(Ordering::SeqCst) > 0
    }

    /// The sign-outs so far; a run takes it before it takes its client.
    pub fn sign_outs(&self) -> u64 {
        self.inner.sign_outs.load(Ordering::SeqCst)
    }

    /// Whether a sign-out began since [`Self::sign_outs`] answered `seen`.
    pub fn signed_out_since(&self, seen: u64) -> bool {
        self.sign_outs() != seen
    }

    /// Marks a Local File as running until the returned guard is dropped.
    pub fn track_file(&self) -> RunningFile {
        self.inner.running.fetch_add(1, Ordering::SeqCst);
        RunningFile {
            inner: self.inner.clone(),
        }
    }

    /// Number of Local Files being worked on right now.
    pub fn running_files(&self) -> usize {
        self.inner.running.load(Ordering::SeqCst)
    }

    /// Waits until no Local File is running, at most `timeout`. Returns whether it got there.
    pub async fn wait_until_idle(&self, timeout: Duration) -> bool {
        let wait = async {
            loop {
                let notified = self.inner.idle.notified();
                tokio::pin!(notified);
                // Registered before the check, so a file finishing in between is not missed.
                notified.as_mut().enable();
                if self.running_files() == 0 {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(timeout, wait).await.is_ok()
    }

    /// Waits for `timeout` or until [`Self::wake`] is called, whichever comes first. A wake-up
    /// that came while nobody waited is kept for the next wait.
    pub async fn wait(&self, timeout: Duration) {
        let _ = tokio::time::timeout(timeout, self.inner.wake.notified()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[tokio::test]
    async fn pause_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = db::account_database_path(dir.path(), 1);

        let pool = db::open_account(&path).await.unwrap();
        let control = SyncControl::load(&pool).await.unwrap();
        assert!(!control.is_paused());
        control.pause(&pool).await.unwrap();
        assert!(control.is_paused());
        pool.close().await;

        // Restart: a new pool and a new control read the stored flag.
        let pool = db::open_account(&path).await.unwrap();
        let control = SyncControl::load(&pool).await.unwrap();
        assert!(control.is_paused());
        assert!(sync_state::get(&pool).await.unwrap().paused);

        control.resume(&pool).await.unwrap();
        pool.close().await;
        let pool = db::open_account(&path).await.unwrap();
        assert!(!SyncControl::load(&pool).await.unwrap().is_paused());
        pool.close().await;
    }

    #[tokio::test]
    async fn waits_until_running_files_finish() {
        let control = SyncControl::default();
        assert!(control.wait_until_idle(Duration::from_millis(10)).await);

        let first = control.track_file();
        let second = control.track_file();
        assert_eq!(control.running_files(), 2);
        assert!(!control.wait_until_idle(Duration::from_millis(30)).await);

        let waiter = {
            let control = control.clone();
            tokio::spawn(async move { control.wait_until_idle(Duration::from_secs(5)).await })
        };
        drop(first);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished(), "one file still runs");
        drop(second);
        assert!(waiter.await.unwrap());
        assert_eq!(control.running_files(), 0);
    }

    #[tokio::test]
    async fn resume_wakes_a_waiting_runner() {
        let pool = db::test_pool().await;
        let control = SyncControl::load(&pool).await.unwrap();
        control.pause(&pool).await.unwrap();

        let waiter = control.clone();
        let started = std::time::Instant::now();
        let waiting = tokio::spawn(async move { waiter.wait(Duration::from_secs(30)).await });
        tokio::task::yield_now().await;
        control.resume(&pool).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("woken before the timeout")
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn wait_ends_after_the_timeout_without_a_wake() {
        let control = SyncControl::default();
        let started = std::time::Instant::now();
        control.wait(Duration::from_millis(50)).await;
        assert!(started.elapsed() >= Duration::from_millis(45));
    }

    #[tokio::test(start_paused = true)]
    async fn start_refresh_lets_the_first_run_wait_until_it_finished() {
        let start = StartRefresh::pending();
        let waiting = tokio::spawn({
            let start = start.clone();
            async move { start.wait(Duration::from_secs(30)).await }
        });
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert!(!waiting.is_finished());
        start.finish();
        assert!(waiting.await.unwrap());
        // Finished once, it stays finished.
        assert!(start.wait(Duration::ZERO).await);
        assert!(StartRefresh::finished().wait(Duration::ZERO).await);
    }

    #[tokio::test(start_paused = true)]
    async fn start_refresh_that_does_not_finish_holds_back_only_until_the_timeout() {
        let start = StartRefresh::pending();
        assert!(!start.wait(Duration::from_secs(30)).await);
    }

    #[test]
    fn a_sign_out_stops_runs_that_took_their_client_before_and_while_it_ran() {
        let control = SyncControl::default();
        let before = control.sign_outs();
        assert!(!control.signed_out_since(before));

        let signing_out = control.begin_sign_out();
        assert!(control.is_signing_out());
        assert!(control.signed_out_since(before));
        // A run that took its client while the credentials were still being removed.
        let during = control.sign_outs();

        drop(signing_out);
        assert!(!control.is_signing_out());
        assert!(control.signed_out_since(during));
        let after = control.sign_outs();
        assert!(!control.signed_out_since(after));
    }
}
