//! Progress of a queue run for the frontend: the current file, done/total in Local Files and in
//! bytes, and the upload rate.
//!
//! The rate follows Lymic's `sync/progress.rs` (`TransferStatsTracker`): bytes recorded in the
//! last [`RATE_WINDOW`] divided by the time since the oldest of them. The client reports the bytes
//! while it sends a file ([`crate::instance::report_sent_bytes`]).
//!
//! In `done_bytes` a Local File counts with the size it was queued with: while it is sent, as far as
//! it was sent, and in full once it is finished. That includes one that needed no upload (a
//! Duplicate), which is only known when its turn comes; the rate counts only what was sent. One that
//! was put aside leaves the total, and one whose run was interrupted stays due ([`Finished`]).
//!
//! Events are throttled like Lymic's current-file updates; what a throttled event would have said
//! follows once the throttle is over. The last event of a run always goes out.

use crate::instance::SentBytes;
use crate::logging;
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
    /// Bytes of the finished Local Files and what was sent of the ones being uploaded.
    pub done_bytes: u64,
    /// Bytes of all `total` Local Files.
    pub total_bytes: u64,
    pub bytes_per_second: f64,
}

/// Receives progress events; in the app it emits [`SYNC_PROGRESS_EVENT`].
pub type ProgressSink = Arc<dyn Fn(SyncProgress) + Send + Sync>;

/// A sink that drops every event.
pub fn no_progress() -> ProgressSink {
    Arc::new(|_| {})
}

/// How a worker left a Local File, for the counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finished {
    /// It has an outcome, or was sent and waits for one.
    Done,
    /// Nothing more to do for it in this run: put aside until later, or no longer there.
    Dropped,
    /// The run was interrupted before it had an outcome; it is still due.
    StillDue,
}

/// A Local File a worker is on.
struct Current {
    id: i64,
    relative_path: String,
    size: u64,
    /// Sent by the current attempt; the client may send a file a second time.
    sent: u64,
    /// The most any attempt sent, up to `size`, so progress never goes back.
    counted: u64,
}

struct State {
    current: Vec<Current>,
    done: u64,
    /// Still due, with the files in `current`.
    remaining: u64,
    done_bytes: u64,
    /// The bytes of `remaining`.
    remaining_bytes: u64,
    samples: VecDeque<(Instant, u64)>,
    last_emission: Option<Instant>,
    /// An event was throttled and a task is waiting to send it.
    trailing: bool,
}

/// Shared by the workers of one run.
#[derive(Clone)]
pub struct ProgressTracker {
    state: Arc<Mutex<State>>,
    /// Whether the last event went out. Held while an event is sent, so none follows the last one.
    ended: Arc<Mutex<bool>>,
    sink: ProgressSink,
}

impl ProgressTracker {
    pub fn new(sink: ProgressSink) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                current: Vec::new(),
                done: 0,
                remaining: 0,
                done_bytes: 0,
                remaining_bytes: 0,
                samples: VecDeque::new(),
                last_emission: None,
                trailing: false,
            })),
            ended: Arc::new(Mutex::new(false)),
            sink,
        }
    }

    /// The number of Local Files still due and their size, read at each block.
    pub fn set_remaining(&self, remaining: u64, bytes: u64) {
        {
            let mut state = self.lock();
            state.remaining = remaining;
            state.remaining_bytes = bytes;
        }
        self.emit();
    }

    /// A worker started on the Local File `id` of `size` bytes.
    pub fn started(&self, id: i64, relative_path: &str, size: u64) {
        self.lock().current.push(Current {
            id,
            relative_path: relative_path.to_owned(),
            size,
            sent: 0,
            counted: 0,
        });
        self.emit();
    }

    /// Where the upload of the Local File `id` reports what it sent.
    pub fn sent_bytes(&self, id: i64) -> SentBytes {
        let tracker = self.clone();
        Arc::new(move |sent| tracker.sent(id, sent))
    }

    fn sent(&self, id: i64, sent: u64) {
        {
            let mut state = self.lock();
            let Some(file) = state.current.iter_mut().find(|file| file.id == id) else {
                return;
            };
            // Less than before: a new attempt, which starts at the beginning of the file.
            let new = sent.checked_sub(file.sent).unwrap_or(sent);
            file.sent = sent;
            file.counted = file.counted.max(sent.min(file.size));
            let now = Instant::now();
            state.samples.push_back((now, new));
            prune(&mut state.samples, now);
        }
        self.emit();
    }

    /// A worker finished the Local File `id`, whether it was uploaded or not.
    pub fn finished(&self, id: i64, how: Finished) {
        {
            let mut state = self.lock();
            if let Some(index) = state.current.iter().position(|file| file.id == id) {
                let file = state.current.remove(index);
                if how != Finished::StillDue {
                    state.remaining = state.remaining.saturating_sub(1);
                    state.remaining_bytes = state.remaining_bytes.saturating_sub(file.size);
                }
                if how == Finished::Done {
                    state.done += 1;
                    state.done_bytes += file.size;
                }
            }
        }
        self.emit();
    }

    /// The run stopped early: always sends a last event, without a current file. What is still due
    /// stays in the total, because the user may see it until the next run starts.
    pub fn stopped(&self) {
        self.lock().current.clear();
        self.send(true);
    }

    /// Nothing is due any more: always sends a last event, without a current file.
    pub fn idle(&self) {
        {
            let mut state = self.lock();
            state.current.clear();
            state.remaining = 0;
            state.remaining_bytes = 0;
        }
        self.send(true);
    }

    pub fn snapshot(&self) -> SyncProgress {
        let mut state = self.lock();
        let now = Instant::now();
        prune(&mut state.samples, now);
        let in_flight = state.current.iter().map(|file| file.counted).sum::<u64>();
        SyncProgress {
            current_file: state.current.last().map(|file| file.relative_path.clone()),
            done: state.done,
            total: state.done + state.remaining,
            done_bytes: state.done_bytes + in_flight.min(state.remaining_bytes),
            total_bytes: state.done_bytes + state.remaining_bytes,
            bytes_per_second: rate(&state.samples, now),
        }
    }

    fn emit(&self) {
        let now = Instant::now();
        {
            let mut state = self.lock();
            let wait = state
                .last_emission
                .map(|last| EVENT_THROTTLE.saturating_sub(now.duration_since(last)))
                .unwrap_or_default();
            if !wait.is_zero() {
                self.emit_after(wait, &mut state);
                return;
            }
            state.last_emission = Some(now);
        }
        self.send(false);
    }

    /// Sends the state after `wait`, unless a task is about to do so already.
    fn emit_after(&self, wait: Duration, state: &mut State) {
        if state.trailing {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        state.trailing = true;
        let tracker = self.clone();
        runtime.spawn(logging::in_same_account(async move {
            tokio::time::sleep(wait).await;
            {
                let mut state = tracker.lock();
                state.trailing = false;
                state.last_emission = Some(Instant::now());
            }
            tracker.send(false);
        }));
    }

    fn send(&self, last: bool) {
        let mut ended = self
            .ended
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *ended {
            return;
        }
        *ended = last;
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
        tracker.set_remaining(3, 600);
        tracker.started(1, "a.pdf", 100);
        assert_eq!(
            tracker.snapshot(),
            SyncProgress {
                current_file: Some("a.pdf".into()),
                done: 0,
                total: 3,
                done_bytes: 0,
                total_bytes: 600,
                bytes_per_second: 0.0
            }
        );
        tracker.finished(1, Finished::Done);
        let snapshot = tracker.snapshot();
        assert_eq!((snapshot.done, snapshot.total), (1, 3));
        // It needed no upload: its bytes are done, but none were sent.
        assert_eq!((snapshot.done_bytes, snapshot.total_bytes), (100, 600));
        assert_eq!(snapshot.bytes_per_second, 0.0);
        assert_eq!(snapshot.current_file, None);
    }

    #[test]
    fn the_bytes_of_running_uploads_count_and_never_go_back() {
        let (tracker, _) = recording();
        tracker.set_remaining(2, 1_000);
        tracker.started(1, "a/scan.pdf", 600);
        tracker.started(2, "b/scan.pdf", 400);
        let bytes = || {
            let snapshot = tracker.snapshot();
            (snapshot.done_bytes, snapshot.total_bytes)
        };
        let first = tracker.sent_bytes(1);
        first(500);
        tracker.sent_bytes(2)(100);
        assert_eq!(bytes(), (600, 1_000));
        // The client sends the file again; the rate counts both attempts.
        first(50);
        assert_eq!(bytes(), (600, 1_000));
        assert_eq!(tracker.snapshot().bytes_per_second, 650.0);
        // The file grew after it was queued.
        first(700);
        assert_eq!(bytes(), (700, 1_000));
        tracker.finished(1, Finished::Done);
        assert_eq!(bytes(), (700, 1_000));
        // The connection may still report after the answer.
        first(700);
        tracker.finished(2, Finished::Done);
        assert_eq!(bytes(), (1_000, 1_000));
    }

    #[test]
    fn a_file_put_aside_leaves_the_total_and_an_interrupted_one_stays_due() {
        let (tracker, events) = recording();
        tracker.set_remaining(3, 1_000);
        tracker.started(1, "growing.pdf", 700);
        tracker.finished(1, Finished::Dropped);
        tracker.started(2, "a.pdf", 100);
        tracker.finished(2, Finished::Done);
        tracker.started(3, "b.pdf", 200);
        tracker.sent_bytes(3)(150);
        tracker.finished(3, Finished::StillDue);
        tracker.stopped();
        let last = events.lock().unwrap().last().cloned().unwrap();
        assert_eq!((last.done, last.total), (1, 2));
        assert_eq!((last.done_bytes, last.total_bytes), (100, 300));
        assert_eq!(last.current_file, None);
    }

    #[tokio::test]
    async fn a_throttled_event_follows_but_never_after_the_last_one() {
        let (tracker, events) = recording();
        tracker.set_remaining(1, 100);
        tracker.started(1, "a.pdf", 100);
        tracker.sent_bytes(1)(100);
        assert_eq!(events.lock().unwrap().last().unwrap().done_bytes, 0);
        // The Instance takes its time to answer; nothing else happens meanwhile.
        tokio::time::sleep(EVENT_THROTTLE * 3).await;
        assert_eq!(events.lock().unwrap().last().unwrap().done_bytes, 100);

        tracker.sent_bytes(1)(100);
        tracker.sent_bytes(1)(100);
        tracker.finished(1, Finished::Done);
        tracker.idle();
        let sent = events.lock().unwrap().len();
        tokio::time::sleep(EVENT_THROTTLE * 3).await;
        assert_eq!(events.lock().unwrap().len(), sent);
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
        tracker.set_remaining(100, 1_000);
        for index in 0..100 {
            let path = format!("{index}.pdf");
            tracker.started(index, &path, 10);
            tracker.sent_bytes(index)(10);
            tracker.finished(index, Finished::Done);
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
            done_bytes: 30,
            total_bytes: 40,
            bytes_per_second: 3.5,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "currentFile": "a.pdf", "done": 1, "total": 2,
                "doneBytes": 30, "totalBytes": 40, "bytesPerSecond": 3.5
            })
        );
    }
}
