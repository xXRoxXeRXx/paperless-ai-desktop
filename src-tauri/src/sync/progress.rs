//! Progress of a queue run for the frontend: the current file, done/total and the upload rate.
//!
//! The rate follows Lymic's `sync/progress.rs` (`TransferStatsTracker`): bytes recorded in the
//! last [`RATE_WINDOW`] divided by the time since the oldest of them. The client here does not
//! report bytes while a file is being sent, so a file's size counts when its upload finishes.
//! Events are throttled like Lymic's current-file updates; the last event of a run always goes out.
//! Local Files are worked on one at a time, so an event goes out when a file starts (with the
//! counts of the ones before it), not when it finishes: the next file starts right after.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The Tauri event that carries [`SyncProgress`].
pub const SYNC_PROGRESS_EVENT: &str = "sync-progress";

/// Window of recent uploads the rate is calculated from (Lymic: `TRANSFER_RATE_WINDOW`).
pub const RATE_WINDOW: Duration = Duration::from_secs(3);
/// Minimum time between two events (Lymic: `CURRENT_FILE_THROTTLE`).
pub const EVENT_THROTTLE: Duration = Duration::from_millis(100);

/// What the frontend shows while Synchronization runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    /// Path of the Local File being worked on (inside its Watched Folder), `None` when idle.
    pub current_file: Option<String>,
    /// Local Files finished in this run.
    pub done: u64,
    /// `done` plus the Local Files still due.
    pub total: u64,
    pub bytes_per_second: f64,
}

/// Receives progress events; in the app it emits [`SYNC_PROGRESS_EVENT`].
pub type ProgressSink = Arc<dyn Fn(SyncProgress) + Send + Sync>;

/// A sink that drops every event.
pub fn no_progress() -> ProgressSink {
    Arc::new(|_| {})
}

struct State {
    current: Option<String>,
    done: u64,
    remaining: u64,
    samples: VecDeque<(Instant, u64)>,
    last_emission: Option<Instant>,
}

/// Shared by the workers of one run.
#[derive(Clone)]
pub struct ProgressTracker {
    state: Arc<Mutex<State>>,
    sink: ProgressSink,
}

impl ProgressTracker {
    pub fn new(sink: ProgressSink) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                current: None,
                done: 0,
                remaining: 0,
                samples: VecDeque::new(),
                last_emission: None,
            })),
            sink,
        }
    }

    /// The number of Local Files still due, read at each block.
    pub fn set_remaining(&self, remaining: u64) {
        self.lock().remaining = remaining;
        self.emit(false);
    }

    /// Work started on `relative_path`.
    pub fn started(&self, relative_path: &str) {
        self.lock().current = Some(relative_path.to_owned());
        self.emit(false);
    }

    /// Work on `relative_path` finished; `uploaded_bytes` is the size sent, 0 when nothing was.
    /// Sends no event: the next [`Self::started`] or [`Self::idle`] carries the new counts.
    pub fn finished(&self, relative_path: &str, uploaded_bytes: u64) {
        let mut state = self.lock();
        if state.current.as_deref() == Some(relative_path) {
            state.current = None;
        }
        state.done += 1;
        state.remaining = state.remaining.saturating_sub(1);
        if uploaded_bytes > 0 {
            let now = Instant::now();
            state.samples.push_back((now, uploaded_bytes));
            prune(&mut state.samples, now);
        }
    }

    /// The run is over: always sends a last event, without a current file.
    pub fn idle(&self) {
        {
            let mut state = self.lock();
            state.current = None;
            state.remaining = 0;
        }
        self.emit(true);
    }

    pub fn snapshot(&self) -> SyncProgress {
        let mut state = self.lock();
        let now = Instant::now();
        prune(&mut state.samples, now);
        SyncProgress {
            current_file: state.current.clone(),
            done: state.done,
            total: state.done + state.remaining,
            bytes_per_second: rate(&state.samples, now),
        }
    }

    fn emit(&self, always: bool) {
        let now = Instant::now();
        {
            let mut state = self.lock();
            let due = state
                .last_emission
                .is_none_or(|last| now.duration_since(last) >= EVENT_THROTTLE);
            if !always && !due {
                return;
            }
            state.last_emission = Some(now);
        }
        (self.sink)(self.snapshot());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn prune(samples: &mut VecDeque<(Instant, u64)>, now: Instant) {
    while samples
        .front()
        .is_some_and(|(at, _)| now.duration_since(*at) > RATE_WINDOW)
    {
        samples.pop_front();
    }
}

/// Bytes in the window per second since the oldest sample (Lymic's `calculate_rate`). A single
/// sample, or samples recorded at one instant, count over at least 1 s.
fn rate(samples: &VecDeque<(Instant, u64)>, now: Instant) -> f64 {
    let Some((first, _)) = samples.front() else {
        return 0.0;
    };
    let elapsed = now.duration_since(*first).as_secs_f64().max(1.0);
    samples.iter().map(|(_, bytes)| *bytes as f64).sum::<f64>() / elapsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> (ProgressTracker, Arc<Mutex<Vec<SyncProgress>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let tracker = ProgressTracker::new(Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        }));
        (tracker, events)
    }

    #[test]
    fn counts_done_and_total_and_names_the_current_file() {
        let (tracker, _) = recording();
        tracker.set_remaining(3);
        tracker.started("a.pdf");
        assert_eq!(
            tracker.snapshot(),
            SyncProgress {
                current_file: Some("a.pdf".into()),
                done: 0,
                total: 3,
                bytes_per_second: 0.0
            }
        );
        tracker.finished("a.pdf", 0);
        let snapshot = tracker.snapshot();
        assert_eq!((snapshot.done, snapshot.total), (1, 3));
        assert_eq!(snapshot.current_file, None);
    }

    #[test]
    fn the_rate_counts_uploaded_bytes_in_the_window() {
        let mut samples = VecDeque::new();
        let start = Instant::now();
        samples.push_back((start, 1_000));
        samples.push_back((start + Duration::from_secs(1), 3_000));
        assert_eq!(rate(&samples, start + Duration::from_secs(2)), 2_000.0);
        // One sample counts over one second.
        assert_eq!(rate(&VecDeque::from([(start, 500)]), start), 500.0);
        prune(&mut samples, start + Duration::from_secs(5));
        assert!(samples.is_empty());
        assert_eq!(rate(&samples, start), 0.0);
    }

    #[test]
    fn events_are_throttled_but_the_last_one_always_goes_out() {
        let (tracker, events) = recording();
        tracker.set_remaining(100);
        for index in 0..100 {
            let path = format!("{index}.pdf");
            tracker.started(&path);
            tracker.finished(&path, 10);
        }
        tracker.idle();
        let events = events.lock().unwrap();
        assert!(events.len() < 20, "{} events", events.len());
        let last = events.last().unwrap();
        assert_eq!(
            (last.done, last.total, last.current_file.clone()),
            (100, 100, None)
        );
        assert!(last.bytes_per_second > 0.0);
    }

    #[test]
    fn the_event_serializes_in_camel_case() {
        let json = serde_json::to_value(SyncProgress {
            current_file: Some("a.pdf".into()),
            done: 1,
            total: 2,
            bytes_per_second: 3.5,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"currentFile": "a.pdf", "done": 1, "total": 2, "bytesPerSecond": 3.5})
        );
    }
}
