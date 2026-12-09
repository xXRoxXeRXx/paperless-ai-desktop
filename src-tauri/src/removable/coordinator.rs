//! Reacts to removable volumes coming and going (ported from Lymic's `removable/coordinator.rs`).

use super::model::{ActiveRemovableVolumes, VolumeEvent, VolumeInfo, VolumeRemoval};
use crate::db::folders::{self, RemovableLocation};
use crate::watched_folders::availability::{ChangeListener, FolderAvailability};
use crate::watched_folders::paths::{FolderPath, Overlap};
use crate::watched_folders::scan_requests::ScanRequests;
use crate::watcher::FolderWatch;
use sqlx::SqlitePool;
use std::sync::Arc;

pub struct RemovableVolumeCoordinator {
    pool: SqlitePool,
    watcher: Arc<dyn FolderWatch>,
    scans: ScanRequests,
    availability: FolderAvailability,
    active_volumes: ActiveRemovableVolumes,
    on_change: ChangeListener,
}

impl RemovableVolumeCoordinator {
    pub fn new(
        pool: SqlitePool,
        watcher: Arc<dyn FolderWatch>,
        scans: ScanRequests,
        availability: FolderAvailability,
        active_volumes: ActiveRemovableVolumes,
        on_change: ChangeListener,
    ) -> Self {
        RemovableVolumeCoordinator {
            pool,
            watcher,
            scans,
            availability,
            active_volumes,
            on_change,
        }
    }

    pub async fn handle_event(&self, event: VolumeEvent) -> Result<(), String> {
        match event {
            VolumeEvent::Arrival(volume) => self.arrived(volume).await,
            VolumeEvent::Removal(removal) => self.removed(removal).await,
        }
    }

    /// A volume was mounted: its Watched Folders move to the current mount path (if the drive
    /// letter changed), are watched and scanned.
    async fn arrived(&self, volume: VolumeInfo) -> Result<(), String> {
        self.active_volumes.insert(volume.clone());
        let bound = folders::get_folders_on_volume(&self.pool, &volume.volume_id)
            .await
            .map_err(|error| error.to_string())?;
        if bound.is_empty() {
            return Ok(());
        }
        for folder in bound {
            let Some(location) = folder.removable.as_ref() else {
                continue;
            };
            let Some(mounted) = mounted_path(&volume.mount_path, &location.relative_path) else {
                continue;
            };
            let current = folder.folder_path();
            let same = current
                .as_ref()
                .and_then(|current| current.overlap_with(&mounted))
                == Some(Overlap::Same);
            let path = mounted.to_string();
            if !same {
                folders::update_path(&self.pool, folder.id, &path)
                    .await
                    .map_err(|error| {
                        format!("cannot move '{}' to '{path}': {error}", folder.path)
                    })?;
                // The old mount may already be gone; that must not keep the new path unwatched.
                if let Some(current) = &current {
                    let _ = self.watcher.unwatch(current);
                }
            }
            self.watcher.watch(&mounted)?;
            self.availability.mark(folder.id, true);
            // Scans the folder as stored now, at its new path.
            self.scans.request(folder.id);
        }
        (self.on_change)();
        Ok(())
    }

    /// A volume was removed: its Watched Folders are no longer watched and are not available.
    /// Their rows and Local Files stay.
    async fn removed(&self, removal: VolumeRemoval) -> Result<(), String> {
        let known = match &removal {
            VolumeRemoval::VolumeId(id) => self.active_volumes.get(id),
            VolumeRemoval::MountPath(path) => self.active_volumes.find_by_mount_path(path),
        };
        let volume_id = match (&known, &removal) {
            (Some(volume), _) => volume.volume_id.clone(),
            (None, VolumeRemoval::VolumeId(id)) => id.clone(),
            (None, VolumeRemoval::MountPath(path)) => path.clone(),
        };
        match &removal {
            VolumeRemoval::VolumeId(id) => self.active_volumes.remove(id),
            VolumeRemoval::MountPath(path) => self.active_volumes.remove_by_mount_path(path),
        }

        let bound = folders::get_folders_on_volume(&self.pool, &volume_id)
            .await
            .map_err(|error| error.to_string())?;
        if bound.is_empty() {
            return Ok(());
        }
        for folder in &bound {
            self.availability.mark(folder.id, false);
        }
        (self.on_change)();
        for folder in bound {
            let Some(path) = folder.folder_path() else {
                continue;
            };
            self.watcher.unwatch(&path).map_err(|error| {
                format!(
                    "Could not unwatch unavailable path '{}': {error}",
                    folder.path
                )
            })?;
        }
        Ok(())
    }
}

/// The location to store for a folder being added: the removable volume it lies on (the one with
/// the longest mount path) and its path inside the volume, `/`-separated.
pub fn detect_location(
    active_volumes: &ActiveRemovableVolumes,
    folder: &FolderPath,
) -> Option<RemovableLocation> {
    active_volumes
        .list()
        .into_iter()
        .filter_map(|volume| {
            let mount = FolderPath::parse(&volume.mount_path)?;
            let relative_path = folder.relative_to(&mount)?;
            Some((volume.mount_path.len(), volume.volume_id, relative_path))
        })
        .max_by_key(|(mount_length, _, _)| *mount_length)
        .map(|(_, volume_id, relative_path)| RemovableLocation {
            volume_id,
            relative_path,
        })
}

/// `relative_path` (as stored, `/`-separated) inside the volume mounted at `mount_path`.
fn mounted_path(mount_path: &str, relative_path: &str) -> Option<FolderPath> {
    if relative_path.is_empty() {
        FolderPath::parse(mount_path)
    } else {
        FolderPath::parse(&format!("{mount_path}/{relative_path}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;
    use crate::watched_folders::availability::tests::RecordingWatch;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const VOLUME_ID: &str = r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\";

    struct Deps {
        pool: SqlitePool,
        watch: RecordingWatch,
        scans: ScanRequests,
        availability: FolderAvailability,
        active: ActiveRemovableVolumes,
        changes: Arc<AtomicUsize>,
        coordinator: RemovableVolumeCoordinator,
    }

    async fn deps() -> Deps {
        let pool = test_pool().await;
        let watch = RecordingWatch::default();
        let scans = ScanRequests::default();
        let availability = FolderAvailability::default();
        let active = ActiveRemovableVolumes::default();
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = changes.clone();
        let coordinator = RemovableVolumeCoordinator::new(
            pool.clone(),
            Arc::new(watch.clone()),
            scans.clone(),
            availability.clone(),
            active.clone(),
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        Deps {
            pool,
            watch,
            scans,
            availability,
            active,
            changes,
            coordinator,
        }
    }

    fn volume(mount_path: &str) -> VolumeInfo {
        VolumeInfo {
            volume_id: VOLUME_ID.to_owned(),
            mount_path: mount_path.to_owned(),
            display_name: "SCANS".to_owned(),
        }
    }

    async fn bound_folder(pool: &SqlitePool, path: &str, relative_path: &str) -> i64 {
        let location = RemovableLocation {
            volume_id: VOLUME_ID.to_owned(),
            relative_path: relative_path.to_owned(),
        };
        folders::add_folder(pool, path, Some(&location))
            .await
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn windows_fixed_drive_is_not_treated_as_removable() {
        assert!(super::super::windows::get_volume_info_for_drive('C').is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_startup_seeds_currently_mounted_removable_volumes() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(26);
        let mounted = volume(r"E:\");
        super::super::windows::seed_mounted_removable_volumes(&tx, |drive_letter| {
            (drive_letter == 'E').then_some(mounted.clone())
        });
        assert_eq!(rx.try_recv().unwrap(), VolumeEvent::Arrival(mounted));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn arrival_and_removal_track_active_volumes() {
        let deps = deps().await;
        let usb = volume(r"E:\");

        deps.coordinator
            .handle_event(VolumeEvent::Arrival(usb.clone()))
            .await
            .unwrap();
        assert_eq!(deps.active.get(VOLUME_ID), Some(usb.clone()));

        deps.coordinator
            .handle_event(VolumeEvent::Removal(VolumeRemoval::MountPath(
                usb.mount_path.clone(),
            )))
            .await
            .unwrap();
        assert!(deps.active.get(VOLUME_ID).is_none());
        // No Watched Folder on it: nothing to show.
        assert_eq!(deps.changes.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn known_volume_under_a_new_drive_letter_remaps_watches_and_scans() {
        let deps = deps().await;
        let folder_id = bound_folder(&deps.pool, r"E:\Scans\Inbox", "Scans/Inbox").await;
        folders::update_exclusion_patterns(&deps.pool, folder_id, &["*.draft.pdf".to_owned()])
            .await
            .unwrap();
        crate::db::local_files::upsert_discovered(&deps.pool, folder_id, "2024/a.pdf", 1, 1)
            .await
            .unwrap();
        deps.availability.mark(folder_id, false);

        deps.coordinator
            .handle_event(VolumeEvent::Arrival(volume(r"F:\")))
            .await
            .unwrap();

        let folder = folders::get_folder(&deps.pool, folder_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(folder.path, r"F:\Scans\Inbox");
        assert_eq!(folder.exclusion_patterns, vec!["*.draft.pdf".to_owned()]);
        // Local File paths are relative to the folder, so they survive the move unchanged.
        let files = crate::db::local_files::list_for_folder(&deps.pool, folder_id)
            .await
            .unwrap();
        assert_eq!(files[0].relative_path, "2024/a.pdf");
        assert_eq!(
            *deps.watch.unwatched.lock().unwrap(),
            vec![r"E:\Scans\Inbox"]
        );
        assert_eq!(*deps.watch.watched.lock().unwrap(), vec![r"F:\Scans\Inbox"]);
        assert_eq!(deps.scans.take(), vec![folder_id]);
        assert!(deps.availability.is_available(folder_id));
        assert_eq!(deps.changes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn known_volume_at_the_same_mount_is_watched_and_scanned_without_remapping() {
        let deps = deps().await;
        let folder_id = bound_folder(&deps.pool, r"E:\Scans", "Scans").await;

        deps.coordinator
            .handle_event(VolumeEvent::Arrival(volume("e:/")))
            .await
            .unwrap();

        let folder = folders::get_folder(&deps.pool, folder_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(folder.path, r"E:\Scans");
        assert!(deps.watch.unwatched.lock().unwrap().is_empty());
        assert_eq!(*deps.watch.watched.lock().unwrap(), vec![r"E:\Scans"]);
        assert_eq!(deps.scans.take(), vec![folder_id]);
    }

    #[tokio::test]
    async fn a_volume_root_folder_is_remapped_to_the_new_root() {
        let deps = deps().await;
        let folder_id = bound_folder(&deps.pool, r"E:\", "").await;

        deps.coordinator
            .handle_event(VolumeEvent::Arrival(volume("f:/")))
            .await
            .unwrap();

        let folder = folders::get_folder(&deps.pool, folder_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(folder.path, r"F:\");
        assert_eq!(*deps.watch.watched.lock().unwrap(), vec![r"F:\"]);
    }

    #[tokio::test]
    async fn volume_removal_marks_bound_folders_unavailable_and_unwatches_without_deleting_rows() {
        let deps = deps().await;
        let folder_id = bound_folder(&deps.pool, r"E:\Scans", "Scans").await;
        let other = folders::add_folder(&deps.pool, r"C:\Documents", None)
            .await
            .unwrap();
        crate::db::local_files::upsert_discovered(&deps.pool, folder_id, "a.pdf", 1, 1)
            .await
            .unwrap();
        deps.active.insert(volume(r"E:\"));

        deps.coordinator
            .handle_event(VolumeEvent::Removal(VolumeRemoval::MountPath(
                r"E:\".to_owned(),
            )))
            .await
            .unwrap();

        assert!(deps.active.get(VOLUME_ID).is_none());
        assert!(!deps.availability.is_available(folder_id));
        assert!(deps.availability.is_available(other));
        assert_eq!(*deps.watch.unwatched.lock().unwrap(), vec![r"E:\Scans"]);
        assert_eq!(deps.changes.load(Ordering::SeqCst), 1);
        let folder = folders::get_folder(&deps.pool, folder_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(folder.removable.unwrap().volume_id, VOLUME_ID);
        assert_eq!(
            crate::db::local_files::list_for_folder(&deps.pool, folder_id)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn volume_removal_by_volume_id_clears_active_volumes_and_unwatches() {
        let deps = deps().await;
        bound_folder(&deps.pool, r"E:\DCIM", "DCIM").await;
        deps.active.insert(volume(r"E:\"));

        deps.coordinator
            .handle_event(VolumeEvent::Removal(VolumeRemoval::VolumeId(
                VOLUME_ID.to_owned(),
            )))
            .await
            .unwrap();

        assert!(deps.active.get(VOLUME_ID).is_none());
        assert_eq!(*deps.watch.unwatched.lock().unwrap(), vec![r"E:\DCIM"]);
    }

    #[tokio::test]
    async fn volume_removal_reports_an_unwatch_error_with_the_path() {
        let deps = deps().await;
        *deps.watch.unwatch_error.lock().unwrap() = Some("simulated unwatch failure".into());
        bound_folder(&deps.pool, "E:/DCIM", "DCIM").await;
        deps.active.insert(volume("E:/"));

        let result = deps
            .coordinator
            .handle_event(VolumeEvent::Removal(VolumeRemoval::VolumeId(
                VOLUME_ID.to_owned(),
            )))
            .await;

        assert_eq!(
            result.unwrap_err(),
            "Could not unwatch unavailable path 'E:/DCIM': simulated unwatch failure"
        );
    }

    #[test]
    fn adding_a_folder_on_a_removable_volume_detects_its_location() {
        let active = ActiveRemovableVolumes::default();
        active.insert(volume(r"G:\"));
        active.insert(VolumeInfo {
            volume_id: "mounted-inside".into(),
            mount_path: r"G:\Mounts\Card".into(),
            display_name: "CARD".into(),
        });

        let location =
            detect_location(&active, &FolderPath::parse(r"g:\Scans\2024").unwrap()).unwrap();
        assert_eq!(
            location,
            RemovableLocation {
                volume_id: VOLUME_ID.into(),
                relative_path: "Scans/2024".into(),
            }
        );

        // The longest mount wins.
        let nested = detect_location(&active, &FolderPath::parse(r"G:\Mounts\Card\DCIM").unwrap());
        assert_eq!(nested.unwrap().volume_id, "mounted-inside");

        // The volume root itself.
        let root = detect_location(&active, &FolderPath::parse(r"G:\").unwrap()).unwrap();
        assert_eq!(root.relative_path, "");

        // A folder on another drive is a plain path.
        assert_eq!(
            detect_location(&active, &FolderPath::parse(r"C:\Scans").unwrap()),
            None
        );
        // No volumes (macOS, Linux): always a plain path.
        assert_eq!(
            detect_location(
                &ActiveRemovableVolumes::default(),
                &FolderPath::parse("/media/anna/USB/Scans").unwrap()
            ),
            None
        );
    }
}
