//! The overall Synchronization state the main window and the tray show.

use crate::instance::CertificateProblem;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The app event that carries each change of [`SyncStatus`].
pub const SYNC_STATUS_EVENT: &str = "sync-status";

/// Overall state of Synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    /// Nothing is due.
    #[default]
    Synchronized,
    /// Local Files are being worked on (also while waiting out a 429).
    Synchronizing,
    Paused,
    /// The Instance cannot be reached (network error or 5xx); the runner waits and tries again.
    Offline,
    /// The address is `http://` and its host is outside the user's network now: nothing is sent
    /// until it is local again.
    HttpRefused,
    /// A proxy in front of the Instance answers instead of it: the runner tries again, and the user
    /// can change the Proxy Headers by signing in again.
    ProxyRefused,
    /// The server wants a Client Certificate and the Account has none: as for
    /// [`Self::ProxyRefused`], the runner tries again, and the user changes it by signing in again.
    ClientCertificateMissing,
    /// The server does not accept the Account's Client Certificate.
    ClientCertificateRefused,
    /// The Account's Client Certificate has expired.
    ClientCertificateExpired,
    /// The Instance answered 401; nothing runs until the user signs in again.
    SignInRequired,
    /// The signed-in Paperless-AI Instance now reports Companion Mode (its archive is Paperless-ngx):
    /// nothing runs; the user signs in to that Paperless-ngx instead.
    CompanionMode,
}

impl From<CertificateProblem> for SyncStatus {
    fn from(problem: CertificateProblem) -> Self {
        match problem {
            CertificateProblem::Missing => SyncStatus::ClientCertificateMissing,
            CertificateProblem::Refused => SyncStatus::ClientCertificateRefused,
            CertificateProblem::Expired => SyncStatus::ClientCertificateExpired,
        }
    }
}

impl SyncStatus {
    /// No call gets through right now, so the state stays until a run does.
    pub fn is_blocked(self) -> bool {
        matches!(
            self,
            SyncStatus::Offline
                | SyncStatus::HttpRefused
                | SyncStatus::ProxyRefused
                | SyncStatus::ClientCertificateMissing
                | SyncStatus::ClientCertificateRefused
                | SyncStatus::ClientCertificateExpired
        )
    }
}

/// Called with the new state on every change.
pub type StatusListener = Arc<dyn Fn(SyncStatus) + Send + Sync>;

/// The current [`SyncStatus`], shared between the queue runner and the commands. Cheap to clone.
#[derive(Clone)]
pub struct SyncStatusBoard {
    current: Arc<Mutex<SyncStatus>>,
    /// A run with due work is going on (see [`SyncStatusBoard::begin_run`]).
    running: Arc<AtomicBool>,
    listener: StatusListener,
}

/// A run that works on due Local Files, until dropped (see [`SyncStatusBoard::begin_run`]).
pub struct ActiveRun {
    running: Arc<AtomicBool>,
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Default for SyncStatusBoard {
    fn default() -> Self {
        Self::new(Arc::new(|_| {}))
    }
}

impl SyncStatusBoard {
    pub fn new(listener: StatusListener) -> Self {
        Self::with_initial(SyncStatus::default(), listener)
    }

    pub fn with_initial(initial: SyncStatus, listener: StatusListener) -> Self {
        Self {
            current: Arc::new(Mutex::new(initial)),
            running: Arc::default(),
            listener,
        }
    }

    pub fn get(&self) -> SyncStatus {
        *self.lock()
    }

    /// Sets the state; tells the listener only when it changed.
    pub fn set(&self, status: SyncStatus) {
        let previous = {
            let mut current = self.lock();
            std::mem::replace(&mut *current, status)
        };
        self.report(previous, status);
    }

    fn report(&self, previous: SyncStatus, status: SyncStatus) {
        if previous != status {
            log::info!("Synchronization state: {previous:?} -> {status:?}");
            (self.listener)(status);
        }
    }

    /// Synchronization was paused. "Sign-in required" and Companion Mode stay: resuming would not
    /// help there, and the user has to see what does.
    pub fn set_paused(&self) {
        let previous = {
            let mut current = self.lock();
            if matches!(
                *current,
                SyncStatus::SignInRequired | SyncStatus::CompanionMode
            ) {
                return;
            }
            std::mem::replace(&mut *current, SyncStatus::Paused)
        };
        self.report(previous, SyncStatus::Paused);
    }

    /// The queue runner starts on due work: `Synchronizing`, unless the state is blocked. Keep the
    /// returned guard until the run is over; [`Self::clear_paused`] relies on it.
    pub fn begin_run(&self) -> ActiveRun {
        self.running.store(true, Ordering::SeqCst);
        if !self.get().is_blocked() {
            self.set(SyncStatus::Synchronizing);
        }
        ActiveRun {
            running: self.running.clone(),
        }
    }

    /// Synchronization was resumed: `Paused` no longer holds. A run whose uploads outlasted the
    /// pause just goes on and does not report itself again, so the state is `Synchronizing` then.
    pub fn clear_paused(&self) {
        let status = {
            let mut current = self.lock();
            if *current != SyncStatus::Paused {
                return;
            }
            *current = if self.running.load(Ordering::SeqCst) {
                SyncStatus::Synchronizing
            } else {
                // The runner, woken by the resume, reports Synchronizing when work is due.
                SyncStatus::Synchronized
            };
            *current
        };
        self.report(SyncStatus::Paused, status);
    }

    /// After a sign-in: a pending "Sign-in required" (or a refused `http://` address, a refusing proxy or the start
    /// check's Companion Mode, which the next run checks again) no longer holds. Returns whether one did.
    pub fn clear_after_sign_in(&self) -> bool {
        let cleared = {
            let mut current = self.lock();
            let was = *current;
            let clear = matches!(
                was,
                SyncStatus::SignInRequired
                    | SyncStatus::CompanionMode
                    | SyncStatus::HttpRefused
                    | SyncStatus::ProxyRefused
                    | SyncStatus::ClientCertificateMissing
                    | SyncStatus::ClientCertificateRefused
                    | SyncStatus::ClientCertificateExpired
            );
            if clear {
                *current = SyncStatus::Synchronized;
            }
            clear.then_some(was)
        };
        if let Some(was) = cleared {
            log::info!(
                "Synchronization state: {was:?} -> {:?} (signed in again)",
                SyncStatus::Synchronized
            );
            (self.listener)(SyncStatus::Synchronized);
        }
        cleared.is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SyncStatus> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> (SyncStatusBoard, Arc<Mutex<Vec<SyncStatus>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (
            SyncStatusBoard::new(Arc::new(move |status| sink.lock().unwrap().push(status))),
            seen,
        )
    }

    #[test]
    fn changes_are_reported_once() {
        let (board, seen) = recording();
        assert_eq!(board.get(), SyncStatus::Synchronized);
        board.set(SyncStatus::Synchronizing);
        board.set(SyncStatus::Synchronizing);
        board.set(SyncStatus::Offline);
        board.set(SyncStatus::Synchronized);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                SyncStatus::Synchronizing,
                SyncStatus::Offline,
                SyncStatus::Synchronized
            ]
        );
    }

    #[test]
    fn only_states_that_depend_on_the_account_are_cleared_by_a_sign_in() {
        let (board, seen) = recording();
        board.set(SyncStatus::Offline);
        assert!(!board.clear_after_sign_in());
        assert_eq!(board.get(), SyncStatus::Offline);

        board.set(SyncStatus::SignInRequired);
        assert!(board.clear_after_sign_in());
        assert_eq!(board.get(), SyncStatus::Synchronized);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                SyncStatus::Offline,
                SyncStatus::SignInRequired,
                SyncStatus::Synchronized
            ]
        );

        for status in [
            SyncStatus::CompanionMode,
            SyncStatus::HttpRefused,
            SyncStatus::ProxyRefused,
            SyncStatus::ClientCertificateMissing,
            SyncStatus::ClientCertificateRefused,
            SyncStatus::ClientCertificateExpired,
        ] {
            board.set(status);
            assert!(board.clear_after_sign_in());
            assert_eq!(board.get(), SyncStatus::Synchronized);
        }
    }

    #[test]
    fn serializes_in_camel_case() {
        assert_eq!(
            serde_json::to_value(SyncStatus::SignInRequired).unwrap(),
            "signInRequired"
        );
        assert_eq!(
            serde_json::to_value(SyncStatus::Offline).unwrap(),
            "offline"
        );
        assert_eq!(
            serde_json::to_value(SyncStatus::HttpRefused).unwrap(),
            "httpRefused"
        );
        assert_eq!(
            serde_json::to_value(SyncStatus::ProxyRefused).unwrap(),
            "proxyRefused"
        );
    }
}
