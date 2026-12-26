//! The events about one Account as the window receives them. Each carries the Account's id, so the
//! desktop adapter can hand it to the ports of that Account only.

use crate::accounts::AccountEvent;
use crate::sync::{progress::SYNC_PROGRESS_EVENT, SYNC_STATUS_EVENT};
use serde_json::{json, Value};

/// A Watched Folder became available or unavailable, or moved to another drive letter, or a scan
/// changed its Local Files: the window reloads the Watched Folders and the Failed Synchronizations of
/// that Account.
pub const WATCHED_FOLDERS_CHANGED: &str = "watched-folders-changed";

/// The name and payload of the event the window gets for `event` of the Account `id`; `None` when it
/// is not told.
pub fn window_event(id: i64, event: &AccountEvent) -> Option<(&'static str, Value)> {
    match event {
        AccountEvent::Status(status) => Some((
            SYNC_STATUS_EVENT,
            json!({ "accountId": id, "status": status }),
        )),
        AccountEvent::Progress(progress) => Some((
            SYNC_PROGRESS_EVENT,
            json!({ "accountId": id, "progress": progress }),
        )),
        AccountEvent::WatchedFoldersChanged => {
            Some((WATCHED_FOLDERS_CHANGED, json!({ "accountId": id })))
        }
        AccountEvent::CredentialsFound | AccountEvent::CredentialsLost => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::{progress::SyncProgress, SyncStatus};

    #[test]
    fn every_event_names_its_account() {
        assert_eq!(
            window_event(7, &AccountEvent::Status(SyncStatus::SignInRequired)),
            Some((
                "sync-status",
                json!({ "accountId": 7, "status": "signInRequired" })
            ))
        );
        let progress = SyncProgress {
            current_file: Some("a.pdf".into()),
            done: 1,
            total: 3,
            done_bytes: 20,
            total_bytes: 60,
            bytes_per_second: 10.0,
        };
        assert_eq!(
            window_event(8, &AccountEvent::Progress(progress)),
            Some((
                "sync-progress",
                json!({
                    "accountId": 8,
                    "progress": {
                        "currentFile": "a.pdf", "done": 1, "total": 3,
                        "doneBytes": 20, "totalBytes": 60, "bytesPerSecond": 10.0
                    }
                })
            ))
        );
        assert_eq!(
            window_event(9, &AccountEvent::WatchedFoldersChanged),
            Some(("watched-folders-changed", json!({ "accountId": 9 })))
        );
        assert_eq!(window_event(9, &AccountEvent::CredentialsFound), None);
        assert_eq!(window_event(9, &AccountEvent::CredentialsLost), None);
    }
}
