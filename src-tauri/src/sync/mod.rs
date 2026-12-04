//! Synchronization: what happens to each Local File once it is hashed.

pub mod decide;

pub use decide::{decide, Action};
