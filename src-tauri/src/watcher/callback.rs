//! The native watcher callback: turns `notify` events into [`WatcherInput`]s (ported from Lymic's
//! `watcher/callback.rs`).
//!
//! Create and modify events go on; delete and rename-away events are dropped (FR-12: a local
//! deletion changes nothing). Ambiguous events and backend errors ask for a rescan, and so does a
//! full channel, because single paths are no longer trustworthy then.

use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, RecommendedWatcher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};

/// What the native watcher hands to the batching stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatcherInput {
    /// A file or folder appeared at these paths (created, or renamed or moved in).
    Created(Vec<PathBuf>),
    /// The file or folder at these paths was written.
    Changed(Vec<PathBuf>),
    /// Something happened at these paths, but not what: rescan the Watched Folders holding them.
    Ambiguous(Vec<PathBuf>),
    /// Events were lost: rescan every Watched Folder.
    Overflow,
}

/// Raised when the channel was full; the batching stage rescans everything.
#[derive(Debug, Default)]
pub struct RescanSignal {
    requested: AtomicBool,
    notify: Notify,
}

impl RescanSignal {
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
        // Notify keeps a permit while nobody waits, so a late overflow is never lost.
        self.notify.notify_one();
    }

    /// Whether a rescan was requested since the last call; clears the request.
    pub fn take(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }

    pub async fn notified(&self) {
        self.notify.notified().await;
    }
}

/// The input an event stands for, or `None` for events that are ignored.
pub fn classify(event: Event) -> Option<WatcherInput> {
    match event.kind {
        // Renamed away: the file is gone from here, like a deletion.
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => None,
        // A rename with both paths: only the new one matters.
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => event
            .paths
            .last()
            .map(|path| WatcherInput::Created(vec![path.clone()])),
        // Renamed in (or a rename whose side is unknown; a path that is gone is dropped later).
        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            (!event.paths.is_empty()).then_some(WatcherInput::Created(event.paths))
        }
        EventKind::Modify(_) => {
            (!event.paths.is_empty()).then_some(WatcherInput::Changed(event.paths))
        }
        EventKind::Any | EventKind::Other if event.need_rescan() || event.paths.is_empty() => {
            Some(WatcherInput::Overflow)
        }
        EventKind::Any | EventKind::Other => Some(WatcherInput::Ambiguous(event.paths)),
        EventKind::Remove(_) | EventKind::Access(_) => None,
    }
}

/// Forwards one native event, falling back to a full rescan when the channel is full.
pub fn dispatch(event: Event, tx: &mpsc::Sender<WatcherInput>, rescan: &RescanSignal) {
    let input = if event.need_rescan() {
        Some(WatcherInput::Overflow)
    } else {
        classify(event)
    };
    if let Some(input) = input {
        if tx.try_send(input).is_err() {
            rescan.request();
        }
    }
}

/// The platform watcher, feeding `tx`. It does not watch behind symbolic links inside a Watched
/// Folder (notify's default on Linux), like the scanner.
pub fn create_watcher(
    tx: mpsc::Sender<WatcherInput>,
    rescan: Arc<RescanSignal>,
) -> notify::Result<RecommendedWatcher> {
    use notify::Watcher;
    RecommendedWatcher::new(
        move |result: notify::Result<Event>| match result {
            Ok(event) => dispatch(event, &tx, &rescan),
            // notify reports overflows and backend failures as errors: reconcile.
            Err(_) => {
                if tx.try_send(WatcherInput::Overflow).is_err() {
                    rescan.request();
                }
            }
        },
        Config::default().with_follow_symlinks(false),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange, Flag, RemoveKind};

    fn event(kind: EventKind, paths: &[&str]) -> Event {
        paths
            .iter()
            .fold(Event::new(kind), |event, path| event.add_path(path.into()))
    }

    #[test]
    fn create_and_modify_events_name_their_paths() {
        assert_eq!(
            classify(event(EventKind::Create(CreateKind::File), &["a.pdf"])),
            Some(WatcherInput::Created(vec!["a.pdf".into()]))
        );
        assert_eq!(
            classify(event(
                EventKind::Modify(ModifyKind::Data(DataChange::Content)),
                &["b.pdf"]
            )),
            Some(WatcherInput::Changed(vec!["b.pdf".into()]))
        );
    }

    #[test]
    fn a_rename_counts_only_for_the_new_name() {
        assert_eq!(
            classify(event(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["old.pdf", "new.pdf"]
            )),
            Some(WatcherInput::Created(vec!["new.pdf".into()]))
        );
        assert_eq!(
            classify(event(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                &["new.pdf"]
            )),
            Some(WatcherInput::Created(vec!["new.pdf".into()]))
        );
    }

    #[test]
    fn deletes_and_renames_away_are_ignored() {
        assert_eq!(
            classify(event(EventKind::Remove(RemoveKind::File), &["gone.pdf"])),
            None
        );
        assert_eq!(
            classify(event(
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                &["old.pdf"]
            )),
            None
        );
    }

    #[test]
    fn ambiguous_events_ask_for_a_rescan() {
        assert_eq!(
            classify(event(EventKind::Other, &["x"])),
            Some(WatcherInput::Ambiguous(vec!["x".into()]))
        );
        assert_eq!(
            classify(event(EventKind::Any, &[])),
            Some(WatcherInput::Overflow)
        );
        let flagged = event(EventKind::Other, &["x"]).set_flag(Flag::Rescan);
        assert_eq!(classify(flagged), Some(WatcherInput::Overflow));
    }

    #[tokio::test]
    async fn a_full_channel_requests_a_full_rescan() {
        let (tx, mut rx) = mpsc::channel(1);
        let rescan = RescanSignal::default();
        dispatch(
            event(EventKind::Create(CreateKind::File), &["a"]),
            &tx,
            &rescan,
        );
        assert!(!rescan.take());
        dispatch(
            event(EventKind::Create(CreateKind::File), &["b"]),
            &tx,
            &rescan,
        );
        assert!(rescan.take());
        assert!(!rescan.take());
        assert_eq!(
            rx.recv().await,
            Some(WatcherInput::Created(vec!["a".into()]))
        );
        // The permit stays until somebody waits.
        tokio::time::timeout(std::time::Duration::from_secs(1), rescan.notified())
            .await
            .expect("notified");
    }
}
