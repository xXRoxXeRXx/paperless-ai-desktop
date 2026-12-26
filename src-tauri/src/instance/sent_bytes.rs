//! How much of a file an upload has sent so far.
//!
//! The caller runs the upload in [`report_sent_bytes`]; the client picks the receiver up with
//! [`receiver`] when it opens the file. So neither [`super::InstanceClient`] nor the clients behind
//! it need an argument for it. Outside [`report_sent_bytes`] nothing is reported.

use std::future::Future;
use std::sync::Arc;

/// Receives the bytes of the file sent so far. Starts again at the beginning when the client sends
/// the file once more.
pub type SentBytes = Arc<dyn Fn(u64) + Send + Sync>;

tokio::task_local! {
    static RECEIVER: SentBytes;
}

/// Runs `work`; the uploads in it report to `receiver`.
pub async fn report_sent_bytes<F: Future>(receiver: SentBytes, work: F) -> F::Output {
    RECEIVER.scope(receiver, work).await
}

/// Who wants to know about the upload of the current task. Ask in the task of the upload: the body
/// is read in a task of the HTTP client.
pub(super) fn receiver() -> Option<SentBytes> {
    RECEIVER.try_with(Clone::clone).ok()
}
