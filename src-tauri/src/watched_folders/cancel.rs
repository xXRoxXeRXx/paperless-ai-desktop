//! Cancellation of queued and running work per Watched Folder.
//!
//! Work for a Watched Folder (scanning, hashing, uploading) takes a [`CancelToken`] for the folder
//! and checks it between steps. Removing the folder cancels the token, so work already taken from
//! the queue stops before it reaches the Instance. Pending `local_files` rows go away with the
//! folder row (cascade), so nothing is left in the queue either.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Set once the Watched Folder it belongs to was removed.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// One token per Watched Folder id, shared as Tauri state.
#[derive(Debug, Clone, Default)]
pub struct FolderCancellations {
    tokens: Arc<Mutex<Tokens>>,
}

#[derive(Debug, Default)]
struct Tokens {
    by_folder: HashMap<i64, CancelToken>,
    /// Set by [`FolderCancellations::cancel_all`]: tokens taken later are cancelled too.
    all_cancelled: bool,
}

impl FolderCancellations {
    /// The token work for `folder_id` checks. Folder ids are never reused, so a removed folder's
    /// token stays cancelled for everybody who holds it.
    pub fn token(&self, folder_id: i64) -> CancelToken {
        let mut tokens = self.lock();
        let token = tokens.by_folder.entry(folder_id).or_default().clone();
        if tokens.all_cancelled {
            token.cancel();
        }
        token
    }

    /// The token work for Sent Files checks: they belong to no Watched Folder, so only
    /// [`Self::cancel_all`] cancels it.
    pub fn sent_files_token(&self) -> CancelToken {
        // No Watched Folder has this id: they start at 1.
        self.token(0)
    }

    /// Cancels all work for `folder_id`.
    pub fn cancel(&self, folder_id: i64) {
        let token = self.lock().by_folder.remove(&folder_id).unwrap_or_default();
        token.cancel();
    }

    /// Cancels all work for every Watched Folder, also work that asks for its token later: the
    /// Account stops.
    pub fn cancel_all(&self) {
        let mut tokens = self.lock();
        tokens.all_cancelled = true;
        for token in tokens.by_folder.values() {
            token.cancel();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Tokens> {
        // A panic while holding the lock cannot leave the map half-updated.
        self.tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reaches_every_holder_of_the_folder_token_only() {
        let cancellations = FolderCancellations::default();
        let first = cancellations.token(1);
        let second = cancellations.token(1);
        let other = cancellations.token(2);

        cancellations.cancel(1);

        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
        assert!(!other.is_cancelled());
    }

    #[test]
    fn cancel_all_reaches_tokens_taken_before_and_after() {
        let cancellations = FolderCancellations::default();
        let before = cancellations.token(1);
        cancellations.cancel_all();
        assert!(before.is_cancelled());
        assert!(cancellations.token(1).is_cancelled());
        assert!(cancellations.token(2).is_cancelled());
    }

    #[test]
    fn cancelling_an_unknown_folder_is_harmless() {
        FolderCancellations::default().cancel(42);
    }
}
