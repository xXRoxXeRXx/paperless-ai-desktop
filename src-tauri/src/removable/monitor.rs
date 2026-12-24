//! The platform seam that reports removable volumes (ported from Lymic's `removable/monitor.rs`).

use super::model::VolumeEvent;
use tokio::sync::mpsc::Sender;

/// Reports until it is dropped.
pub trait RemovableMediaMonitor: Send + Sync {
    /// Starts reporting: first the volumes mounted now, then arrivals and removals.
    fn start(&self, tx: Sender<VolumeEvent>) -> Result<(), String>;
}

/// macOS and Linux: no volumes are reported, Watched Folders are plain paths.
#[derive(Debug, Default)]
pub struct NoRemovableMediaMonitor;

impl RemovableMediaMonitor for NoRemovableMediaMonitor {
    fn start(&self, _tx: Sender<VolumeEvent>) -> Result<(), String> {
        Ok(())
    }
}
