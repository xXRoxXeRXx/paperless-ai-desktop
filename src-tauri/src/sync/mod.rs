//! Synchronization: what happens to each Local File once it is hashed.

pub mod control;
pub mod decide;
pub mod engine;
pub mod outcomes;
pub mod process;
pub mod progress;
pub mod queue_runner;
pub mod retry;
pub mod status;

pub use decide::{decide, Action, Checksums};
pub use engine::SyncEngine;
pub use process::{process, Processed};
