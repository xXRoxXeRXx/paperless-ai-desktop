//! Watched Folders on removable drives (ported from Lymic's `src-tauri/src/removable`).
//!
//! A Watched Folder added on a removable volume stores the volume id and its path inside the
//! volume. When the volume comes back under another drive letter, the folder's path is moved
//! there, watched and scanned again. Detection works on Windows; on macOS and Linux no volume is
//! reported, so every Watched Folder behaves like a plain path (PRD US-011).
//!
//! Lymic also asks the user about unknown volumes and resets failed queue items on reconnect;
//! neither exists here (a volume becomes a Watched Folder only by adding a folder on it, and no
//! Failed Synchronization is created for an unavailable folder).

pub mod coordinator;
pub mod model;
pub mod monitor;

#[cfg(target_os = "windows")]
pub mod windows;

pub use coordinator::{detect_location, RemovableVolumeCoordinator};
pub use model::{ActiveRemovableVolumes, VolumeEvent, VolumeInfo, VolumeRemoval};
pub use monitor::RemovableMediaMonitor;

/// The monitor for this platform: device notifications on Windows, nothing elsewhere.
pub fn create_platform_monitor() -> Box<dyn RemovableMediaMonitor> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsRemovableMediaMonitor::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Box::new(monitor::NoRemovableMediaMonitor)
    }
}

/// Starts the platform monitor and hands its events to `coordinator` until its Account stops
/// (the monitor ends when this future is dropped).
pub async fn run(coordinator: RemovableVolumeCoordinator) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    let monitor = create_platform_monitor();
    if let Err(error) = monitor.start(tx) {
        log::warn!("cannot watch for removable drives: {error}");
        return;
    }
    while let Some(event) = rx.recv().await {
        if let Err(error) = coordinator.handle_event(event).await {
            log::warn!("removable drive: {error}");
        }
    }
}
