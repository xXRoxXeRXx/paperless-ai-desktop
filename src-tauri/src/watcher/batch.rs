//! Debounce: native inputs are collected into one [`Batch`] that is released after 2 seconds
//! without a new event (ported from Lymic's `WatcherIngestion::next_batch`).

use super::callback::{RescanSignal, WatcherInput};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

/// One quiet period's worth of native events.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Batch {
    /// Files and folders that appeared: a folder among them is walked for its files.
    pub created: BTreeSet<PathBuf>,
    /// Written files and folders (folder writes are ignored later).
    pub changed: BTreeSet<PathBuf>,
    /// Paths of ambiguous events: their Watched Folders are rescanned.
    pub rescan_paths: BTreeSet<PathBuf>,
    /// Events were lost: every Watched Folder is rescanned.
    pub rescan_all: bool,
}

impl Batch {
    fn record(&mut self, input: WatcherInput) {
        match input {
            WatcherInput::Created(paths) => self.created.extend(paths),
            WatcherInput::Changed(paths) => self.changed.extend(paths),
            WatcherInput::Ambiguous(paths) => self.rescan_paths.extend(paths),
            WatcherInput::Overflow => self.rescan_all = true,
        }
    }

    fn is_empty(&self) -> bool {
        self.created.is_empty()
            && self.changed.is_empty()
            && self.rescan_paths.is_empty()
            && !self.rescan_all
    }
}

/// Waits for the first input, then collects until `debounce` passes without another. A full
/// rescan request ends the batch at once: single paths do not matter any more. Returns `None`
/// once the native watcher is gone.
pub async fn next_batch(
    receiver: &mut mpsc::Receiver<WatcherInput>,
    rescan: &RescanSignal,
    debounce: Duration,
) -> Option<Batch> {
    let mut batch = Batch {
        rescan_all: rescan.take(),
        ..Batch::default()
    };
    while batch.is_empty() {
        tokio::select! {
            input = receiver.recv() => batch.record(input?),
            _ = rescan.notified() => batch.rescan_all = rescan.take(),
        }
    }
    if batch.rescan_all {
        return Some(batch);
    }
    let quiet = tokio::time::sleep(debounce);
    tokio::pin!(quiet);
    loop {
        tokio::select! {
            input = receiver.recv() => match input {
                Some(input) => {
                    batch.record(input);
                    quiet.as_mut().reset(tokio::time::Instant::now() + debounce);
                }
                None => break,
            },
            _ = rescan.notified() => {
                if rescan.take() {
                    batch.rescan_all = true;
                    break;
                }
            }
            _ = &mut quiet => break,
        }
    }
    Some(batch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEBOUNCE: Duration = Duration::from_secs(2);

    fn changed(path: &str) -> WatcherInput {
        WatcherInput::Changed(vec![path.into()])
    }

    #[tokio::test(start_paused = true)]
    async fn events_are_held_until_two_quiet_seconds_pass() {
        let (tx, mut rx) = mpsc::channel(8);
        let rescan = std::sync::Arc::new(RescanSignal::default());
        let signal = rescan.clone();
        let task = tokio::spawn(async move { next_batch(&mut rx, &signal, DEBOUNCE).await });

        tx.send(WatcherInput::Created(vec!["a.pdf".into()]))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        tx.send(changed("a.pdf")).await.unwrap();
        tx.send(changed("b.pdf")).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1_900)).await;
        assert!(!task.is_finished(), "released before two quiet seconds");

        tokio::time::sleep(Duration::from_millis(200)).await;
        let batch = task.await.unwrap().unwrap();
        assert_eq!(
            batch.changed,
            BTreeSet::from(["a.pdf".into(), "b.pdf".into()])
        );
        assert_eq!(batch.created, BTreeSet::from(["a.pdf".into()]));
        assert!(!batch.rescan_all);
    }

    #[tokio::test(start_paused = true)]
    async fn ambiguous_paths_are_collected_for_a_folder_rescan() {
        let (tx, mut rx) = mpsc::channel(8);
        let rescan = RescanSignal::default();
        tx.send(WatcherInput::Ambiguous(vec!["x".into()]))
            .await
            .unwrap();
        let batch = next_batch(&mut rx, &rescan, DEBOUNCE).await.unwrap();
        assert_eq!(batch.rescan_paths, BTreeSet::from(["x".into()]));
        assert!(!batch.rescan_all);
    }

    #[tokio::test(start_paused = true)]
    async fn an_overflow_during_debounce_ends_the_batch_with_a_full_rescan() {
        let (tx, mut rx) = mpsc::channel(8);
        let rescan = std::sync::Arc::new(RescanSignal::default());
        let signal = rescan.clone();
        let task = tokio::spawn(async move { next_batch(&mut rx, &signal, DEBOUNCE).await });
        tx.send(changed("partial.pdf")).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;

        rescan.request();

        let batch = task.await.unwrap().unwrap();
        assert!(batch.rescan_all);
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_channel_ends_the_stream() {
        let (tx, mut rx) = mpsc::channel::<WatcherInput>(1);
        drop(tx);
        assert_eq!(
            next_batch(&mut rx, &RescanSignal::default(), DEBOUNCE).await,
            None
        );
    }
}
