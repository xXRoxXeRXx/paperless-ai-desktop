//! Requests to scan a Watched Folder again: after it was added and after its Exclusion Patterns
//! changed. The scanner (US-024) waits on [`ScanRequests::wait`] and takes the folder ids.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

/// Pending scan requests by Watched Folder id, shared as Tauri state. Requests for the same
/// folder that arrive before the scanner takes them are merged.
#[derive(Debug, Clone, Default)]
pub struct ScanRequests {
    inner: Arc<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    pending: Mutex<BTreeSet<i64>>,
    notify: Notify,
}

impl ScanRequests {
    pub fn request(&self, folder_id: i64) {
        self.lock().insert(folder_id);
        self.inner.notify.notify_one();
    }

    /// The requested folder ids, oldest id first; empties the list.
    pub fn take(&self) -> Vec<i64> {
        std::mem::take(&mut *self.lock()).into_iter().collect()
    }

    /// Waits until a request was made since the last [`take`](Self::take).
    pub async fn wait(&self) {
        if self.lock().is_empty() {
            self.inner.notify.notified().await;
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<i64>> {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn requests_are_merged_per_folder() {
        let scans = ScanRequests::default();
        scans.request(2);
        scans.request(1);
        scans.request(2);
        assert_eq!(scans.take(), vec![1, 2]);
        assert!(scans.take().is_empty());
    }

    #[tokio::test]
    async fn wait_returns_once_a_scan_is_requested() {
        let scans = ScanRequests::default();
        let waiter = scans.clone();
        let task = tokio::spawn(async move {
            waiter.wait().await;
            waiter.take()
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        scans.request(7);
        let taken = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("woken")
            .unwrap();
        assert_eq!(taken, vec![7]);
    }
}
