//! Removable volumes as the platform monitor reports them (ported from Lymic's
//! `removable/model.rs`).

use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeInfo {
    /// Stays the same when the drive letter changes (Windows: the volume GUID path).
    pub volume_id: String,
    /// Where the volume is mounted now, e.g. `E:\`.
    pub mount_path: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeRemoval {
    MountPath(String),
    VolumeId(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeEvent {
    Arrival(VolumeInfo),
    Removal(VolumeRemoval),
}

/// The removable volumes mounted right now, by volume id. Shared as Tauri state.
#[derive(Debug, Clone, Default)]
pub struct ActiveRemovableVolumes(Arc<Mutex<HashMap<String, VolumeInfo>>>);

impl ActiveRemovableVolumes {
    pub fn insert(&self, volume: VolumeInfo) {
        self.lock().insert(volume.volume_id.clone(), volume);
    }

    pub fn remove(&self, volume_id: &str) {
        self.lock().remove(volume_id);
    }

    pub fn remove_by_mount_path(&self, mount_path: &str) {
        self.lock()
            .retain(|_, volume| volume.mount_path != mount_path);
    }

    pub fn get(&self, volume_id: &str) -> Option<VolumeInfo> {
        self.lock().get(volume_id).cloned()
    }

    pub fn list(&self) -> Vec<VolumeInfo> {
        self.lock().values().cloned().collect()
    }

    pub fn find_by_mount_path(&self, mount_path: &str) -> Option<VolumeInfo> {
        self.lock()
            .values()
            .find(|volume| volume.mount_path == mount_path)
            .cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, VolumeInfo>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
