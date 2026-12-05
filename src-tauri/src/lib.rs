pub mod account;
pub mod autostart;
pub mod binding;
mod commands;
pub mod credentials;
pub mod db;
pub mod file_types;
pub mod hashing;
pub mod instance;
pub mod instance_settings;
pub mod locale;
pub mod logging;
pub mod preferences;
pub mod problems;
pub mod remote_index;
pub mod removable;
pub mod scanner;
pub mod sync;
pub mod tray;
pub mod update;
pub mod watched_folders;
pub mod watcher;

use tauri::{Emitter, Manager};

/// The product name shown in window titles and installers.
pub const PRODUCT_NAME: &str = "Paperless-AI Desktop";

/// Starts the Tauri application.
pub fn run() {
    tauri::Builder::default()
        // First, so the other plugins' and the setup's lines reach the log file.
        .plugin(logging::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(autostart::HIDDEN_ARGUMENT)
                .build(),
        )
        .setup(|app| {
            log::info!(
                "{PRODUCT_NAME} {} starting on {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            );
            let pool = tauri::async_runtime::block_on(db::init(app.handle()))?;
            // The Rust-side locale (tray menu) follows the Language setting from the start.
            let stored = tauri::async_runtime::block_on(preferences::load(&pool));
            app.manage(locale::CurrentLocale::new(locale::for_setting(
                stored.language,
            )));
            app.manage(pool);
            let credentials: commands::SharedCredentialStore =
                std::sync::Arc::new(credentials::KeyringStore::default());
            app.manage(credentials);
            let cancellations = watched_folders::cancel::FolderCancellations::default();
            let scans = watched_folders::scan_requests::ScanRequests::default();
            app.manage(cancellations.clone());
            app.manage(scans.clone());
            let scan_pool = app.state::<sqlx::SqlitePool>().inner().clone();
            let (folder_watcher, watch_pipeline) =
                watcher::start(scan_pool.clone(), scans.clone())?;
            app.manage(folder_watcher.clone());
            tauri::async_runtime::spawn(watch_pipeline);

            let availability = watched_folders::availability::FolderAvailability::default();
            let volumes = removable::ActiveRemovableVolumes::default();
            app.manage(availability.clone());
            app.manage(volumes.clone());
            // One shared limit of parallel hashes for every caller (the queue runner).
            let hasher = hashing::Hasher::default();
            app.manage(hasher.clone());
            // The remote checksum index: refreshed before each full scan (commands::scan_all)
            // and every 10 minutes while the app runs.
            let remote_index = remote_index::RemoteIndex::default();
            app.manage(remote_index.clone());
            let index_app = app.handle().clone();
            tauri::async_runtime::spawn(remote_index.run_periodic(scan_pool.clone(), move || {
                let app = index_app.clone();
                async move { commands::bound_client(&app).await }
            }));
            let handle = app.handle().clone();
            let on_change: watched_folders::availability::ChangeListener =
                std::sync::Arc::new(move || {
                    let _ = handle.emit(commands::WATCHED_FOLDERS_CHANGED, ());
                });
            let watch: std::sync::Arc<dyn watcher::FolderWatch> =
                std::sync::Arc::new(folder_watcher);
            tauri::async_runtime::spawn(watched_folders::availability::run(
                scan_pool.clone(),
                availability.clone(),
                watch.clone(),
                scans.clone(),
                on_change.clone(),
            ));
            tauri::async_runtime::spawn(removable::run(
                removable::RemovableVolumeCoordinator::new(
                    scan_pool.clone(),
                    watch,
                    scans.clone(),
                    availability,
                    volumes,
                    on_change,
                ),
            ));
            // Queued Synchronization: works through the pending Local Files while signed in.
            let progress_app = app.handle().clone();
            let progress: sync::progress::ProgressSink = std::sync::Arc::new(move |event| {
                tray::on_progress(&progress_app, &event);
                let _ = progress_app.emit(sync::progress::SYNC_PROGRESS_EVENT, event);
            });
            // Pause/resume: the stored flag survives restarts (sync_state.paused). A sync paused
            // only to install an update resumes now.
            if let Err(error) =
                tauri::async_runtime::block_on(update::resume_after_restart(&scan_pool))
            {
                log::warn!("resume after update: {error}");
            }
            let sync_control =
                tauri::async_runtime::block_on(sync::control::SyncControl::load(&scan_pool))?;
            app.manage(sync_control.clone());
            // Overall state (Synchronized / Synchronizing / Paused / Offline / Sign-in required).
            let status_app = app.handle().clone();
            let sync_status =
                sync::status::SyncStatusBoard::new(std::sync::Arc::new(move |status| {
                    tray::on_status(&status_app, status);
                    let _ = status_app.emit(sync::status::SYNC_STATUS_EVENT, status);
                }));
            app.manage(sync_status.clone());
            let queue_app = app.handle().clone();
            let service = sync::queue_runner::ServiceContext {
                pool: scan_pool.clone(),
                hasher,
                cancellations: cancellations.clone(),
                availability: app
                    .state::<watched_folders::availability::FolderAvailability>()
                    .inner()
                    .clone(),
                progress,
                control: sync_control,
                status: sync_status,
            };
            tauri::async_runtime::spawn(sync::queue_runner::run_service(service, move || {
                let app = queue_app.clone();
                async move {
                    commands::bound_client(&app)
                        .await
                        .map(|client| client as std::sync::Arc<dyn instance::InstanceClient>)
                }
            }));
            tauri::async_runtime::spawn(scanner::run(scan_pool, scans, cancellations));
            // The tray reads the status board, the control and the locale managed above.
            tray::setup(app)?;
            show_window_unless_hidden(app.handle(), stored.start_with_system);
            commands::refresh_at_start(app.handle());
            Ok(())
        })
        // Closing the window keeps the app running in the tray; Quit in the tray menu exits.
        .on_window_event(tray::hide_on_close)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_version,
            commands::check_instance,
            commands::default_device_name,
            commands::get_account,
            commands::sign_in,
            commands::sign_in_with_code,
            commands::sign_in_with_api_key,
            commands::sign_in_with_api_token,
            commands::reset_sync_history,
            commands::sign_out,
            commands::list_watched_folders,
            commands::add_watched_folder,
            commands::remove_watched_folder,
            commands::set_exclusion_patterns,
            commands::companion_warning_needed,
            commands::dismiss_companion_warning,
            commands::get_sync_paused,
            commands::pause_sync,
            commands::resume_sync,
            commands::get_sync_status,
            commands::get_archive_mode,
            commands::get_instance_info,
            commands::open_repository,
            commands::open_log_folder,
            commands::prepare_update,
            commands::abandon_update,
            commands::list_failed_synchronizations,
            commands::retry_failed_synchronizations,
            commands::reveal_local_file,
            commands::list_activity,
            commands::open_document,
            commands::get_preferences,
            commands::set_preferences
        ])
        .run(tauri::generate_context!())
        .expect("error while running Paperless-AI Desktop");
}

/// The window starts invisible (`tauri.conf.json`). It shows unless the login item started the
/// app with `--hidden` while an Account is signed in; then the app waits in the tray. Also makes
/// the login item follow the setting (release builds only).
fn show_window_unless_hidden(app: &tauri::AppHandle, start_with_system: bool) {
    let args = std::env::args_os().collect::<Vec<_>>();
    let signed_in = matches!(
        app.state::<commands::SharedCredentialStore>().load(),
        Ok(Some(_))
    );
    if !autostart::should_start_hidden(&args, signed_in) {
        // Queued: `setup` runs before the event loop, and showing the window here blocks it.
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::show_main_window(&handle));
    }
    if autostart::RECONCILE_AT_START {
        if let Err(error) = autostart::apply(app, start_with_system) {
            log::warn!("start with the system: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tauri_config_matches_product() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        assert_eq!(config["productName"], PRODUCT_NAME);
        assert_eq!(
            config["identifier"],
            "io.github.xxroxxerxx.paperless-ai-desktop"
        );
        // Hidden until `show_window_unless_hidden` decides, so a start from the login item
        // never flashes the window.
        assert_eq!(config["app"]["windows"][0]["visible"], false);
    }

    #[test]
    fn updater_reads_github_releases_with_a_minisign_key() {
        use base64::Engine;
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        // The release build signs the updater artifacts and writes latest.json only with this.
        assert_eq!(config["bundle"]["createUpdaterArtifacts"], true);
        let updater = &config["plugins"]["updater"];
        assert_eq!(
            updater["endpoints"],
            serde_json::json!([
                "https://github.com/xXRoxXeRXx/paperless-ai-desktop/releases/latest/download/latest.json"
            ])
        );
        let key = base64::engine::general_purpose::STANDARD
            .decode(updater["pubkey"].as_str().unwrap())
            .unwrap();
        assert!(String::from_utf8(key)
            .unwrap()
            .starts_with("untrusted comment: minisign public key"));
    }
}
