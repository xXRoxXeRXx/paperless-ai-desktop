//! Synchronization: what happens to each Local File once it is hashed.

pub(crate) mod control;
mod decide;
mod engine;
mod outcomes;
mod process;
pub mod progress;
pub mod queue_runner;
mod retry;
mod status;

pub use engine::{SyncEngine, SIGN_OUT_WAIT};
pub use status::{SyncStatus, SYNC_STATUS_EVENT};

use decide::{decide, Action, Checksums};
use process::{process, Processed};
