pub mod account;
pub mod accounts;
pub mod autostart;
pub mod background;
mod commands;
pub mod credentials;
pub mod db;
pub mod failure;
pub mod file_types;
#[cfg(target_os = "macos")]
mod finder_service;
pub mod hashing;
pub mod identity_provider;
pub mod instance;
pub mod instance_session;
pub mod instance_settings;
pub mod locale;
pub mod logging;
pub mod preferences;
pub mod private_folder;
pub mod problems;
pub mod remote_index;
pub mod removable;
pub mod scanner;
pub mod sent_files;
pub mod single_sign_on;
pub mod store_package;
pub mod sync;
pub mod system_browser;
pub mod tray;
pub mod update;
pub mod watched_folders;
pub mod watcher;
pub mod window_events;

use accounts::{AccountEvent, Accounts};
use tauri::{Emitter, Manager};

/// The product name shown in window titles and installers.
pub const PRODUCT_NAME: &str = "Paperless-AI Desktop";

/// Starts the Tauri application.
pub fn run() {
    let mut context = tauri::generate_context!();
    // Before anything uses a folder or looks for the running copy.
    let config = context.config_mut();
    config.identifier =
        store_package::identifier(&config.identifier, store_package::is_store_package());
    tauri::Builder::default()
        // First: a second start ends in here, before it opens the log file or a database.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            on_second_start(app, &args, std::path::Path::new(&cwd));
        }))
        // Before the rest, so the other plugins' and the setup's lines reach the log file.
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
        .manage(sent_files::FilesToSend::default())
        .manage(instance::client_certificate::CheckedCertificates::default())
        .setup(|app| {
            log::info!(
                "{PRODUCT_NAME} {} starting on {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            );
            app.manage(single_sign_on::SingleSignOn::new(std::sync::Arc::new(
                system_browser::DefaultBrowser(app.handle().clone()),
            )));
            let data_dir = app.path().app_data_dir()?;
            // Before the databases. On macOS the log has a folder of its own.
            private_folder::prepare(&data_dir);
            private_folder::prepare(&app.path().app_log_dir()?);
            let app_pool =
                tauri::async_runtime::block_on(db::open_app(&db::app_database_path(&data_dir)))?;
            // The Rust-side locale (tray menu) follows the Language setting from the start.
            let stored = tauri::async_runtime::block_on(preferences::load(&app_pool));
            app.manage(locale::CurrentLocale::new(locale::for_setting(
                stored.language,
            )));
            app.manage(commands::AppDatabase(app_pool.clone()));
            // The window asks for them once it has loaded.
            app.state::<sent_files::FilesToSend>()
                .add(tauri::async_runtime::block_on(sent_files::paths_at_start(
                    &app_pool,
                    &std::env::args_os().collect::<Vec<_>>(),
                    &std::env::current_dir().unwrap_or_default(),
                )));
            let handle = app.handle().clone();
            let accounts = tauri::async_runtime::block_on(Accounts::load(accounts::Shared {
                credentials: std::sync::Arc::new(credentials::KeyringStore::new(&data_dir)),
                data_dir,
                app_pool,
                connector: std::sync::Arc::new(instance_session::HttpConnector),
                hasher: hashing::Hasher::default(),
                events: std::sync::Arc::new(move |id, event| on_account_event(&handle, id, event)),
            }))?;
            app.manage(accounts.clone());
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                finder_service::register(move |files| {
                    log::info!("{} files sent from the Finder", files.len());
                    tray::show_main_window(&handle);
                    // Reads directories, which can take a while on a network share.
                    let handle = handle.clone();
                    std::thread::spawn(move || {
                        hand_to_window(&handle, finder_service::as_on_disk(&files));
                    });
                });
            }
            // The tray reads the Accounts and the locale managed above.
            tray::setup(app)?;
            show_window_unless_hidden(app.handle(), stored.start_with_system);
            accounts.refresh_at_start();
            store_package::restart_after_update();
            Ok(())
        })
        // Closing the window keeps the app running in the tray; Quit in the tray menu exits.
        .on_window_event(tray::hide_on_close)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_version,
            commands::updates_itself,
            commands::check_instance,
            commands::get_stored_options,
            commands::read_client_certificate,
            commands::forget_client_certificates,
            commands::default_device_name,
            commands::list_accounts,
            commands::sign_in,
            commands::sign_in_with_code,
            commands::wait_for_single_sign_on,
            commands::continue_single_sign_on,
            commands::open_single_sign_on_again,
            commands::stop_single_sign_on,
            commands::finish_single_sign_on,
            commands::confirm_single_sign_on,
            commands::get_single_sign_on_address,
            commands::sign_in_with_api_key,
            commands::sign_in_with_api_token,
            commands::sign_in_with_ngx_password,
            commands::accept_other_user,
            commands::decline_other_user,
            commands::sign_out,
            commands::remove_account,
            commands::list_watched_folders,
            commands::add_watched_folder,
            commands::find_shared_folders,
            commands::find_shared_folders_to_copy,
            commands::copy_watched_folders,
            commands::remove_watched_folder,
            commands::set_exclusion_patterns,
            commands::set_folder_tag,
            commands::get_sync_paused,
            commands::pause_sync,
            commands::resume_sync,
            commands::get_sync_status,
            commands::get_instance_info,
            commands::set_tika_enabled,
            commands::open_repository,
            commands::open_issues,
            commands::open_log_folder,
            commands::prepare_update,
            commands::before_update_install,
            commands::abandon_update,
            commands::list_failed_synchronizations,
            commands::retry_failed_synchronizations,
            commands::reveal_local_file,
            commands::take_files_to_send,
            commands::send_files,
            commands::forget_sent_file,
            commands::list_activity,
            commands::open_document,
            commands::get_preferences,
            commands::set_preferences
        ])
        .build(context)
        .expect("error while running Paperless-AI Desktop")
        .run(|app, event| match event {
            // Quit in the tray menu and the restart after an update both end here.
            tauri::RunEvent::Exit => {
                if let Some(accounts) = app.try_state::<Accounts>() {
                    tauri::async_runtime::block_on(accounts.decline_before_exit());
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                for url in urls {
                    on_browser_return(app, url.as_str());
                }
                tray::show_main_window(app);
            }
            _ => {}
        });
}

/// The app was started again while it runs. The second copy ends itself; this one
/// shows its window, unless the login item started the second copy, and takes over the files the
/// user sent. On Windows and Linux the browser returns from a single sign-on this way, too.
fn on_second_start(app: &tauri::AppHandle, args: &[String], directory: &std::path::Path) {
    let by_system = autostart::is_system_start(args);
    log::info!("started again while running (by the system: {by_system})");
    if !by_system {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::show_main_window(&handle));
    }
    // The system passes the address as the only argument. Behind `--send` it would be a file.
    if let [_, address] = args {
        if single_sign_on::is_callback(address) {
            on_browser_return(app, address);
            return;
        }
    }
    hand_to_window(app, sent_files::paths_to_send(args, directory));
}

/// The system opened the app with an address of its URL scheme.
fn on_browser_return(app: &tauri::AppHandle, address: &str) {
    // A copy that is still starting waits for no sign-in.
    if let Some(sso) = app.try_state::<single_sign_on::SingleSignOn>() {
        sso.on_callback(address);
    }
}

/// Keeps the files the user sent until the window takes them, and tells it. A window that is still
/// loading misses that, but asks for them itself.
fn hand_to_window(app: &tauri::AppHandle, files: Vec<String>) {
    if !files.is_empty() {
        app.state::<sent_files::FilesToSend>().add(files);
        let _ = app.emit(sent_files::FILES_TO_SEND, ());
    }
}

/// Shows an Account's event in the tray and tells the window.
fn on_account_event(app: &tauri::AppHandle, id: i64, event: AccountEvent) {
    // Not managed yet while the Accounts load: the tray and the window read the state themselves.
    let Some(accounts) = app.try_state::<Accounts>() else {
        return;
    };
    match &event {
        AccountEvent::CredentialsFound | AccountEvent::CredentialsLost => {
            let found = event == AccountEvent::CredentialsFound;
            let (app, accounts) = (app.clone(), accounts.inner().clone());
            tauri::async_runtime::spawn(async move {
                let changed = if found {
                    accounts.credentials_found(id).await
                } else {
                    accounts.credentials_lost(id).await
                };
                if changed {
                    tray::refresh(&app);
                    let _ = app.emit(commands::ACCOUNTS_CHANGED, ());
                }
            });
        }
        AccountEvent::Status(status) => {
            tray::on_status(app, id, *status);
        }
        AccountEvent::Progress(progress) => {
            tray::on_progress(app, id, progress);
        }
        // A scan may have forgotten Failed Synchronizations.
        AccountEvent::WatchedFoldersChanged => tray::refresh_failed(app, id),
    }
    if let Some((name, payload)) = window_events::window_event(id, &event) {
        let _ = app.emit(name, payload);
    }
}

/// The window starts invisible (`tauri.conf.json`). It shows unless the login item started the
/// app with `--hidden` while an Account that can be opened is signed in; then the app waits in the
/// tray, which also shows a problem of any other Account. Also brings the login item and the
/// setting together (release builds only).
fn show_window_unless_hidden(app: &tauri::AppHandle, start_with_system: bool) {
    let args = std::env::args_os().collect::<Vec<_>>();
    // When none can synchronize, the user has to see that at once.
    let signed_in = app.state::<Accounts>().current().is_some();
    let by_system = autostart::is_system_start(&args) || autostart::is_startup_task_start();
    if !autostart::should_start_hidden(by_system, signed_in) {
        // Queued: `setup` runs before the event loop, and showing the window here blocks it.
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::show_main_window(&handle));
    }
    if autostart::RECONCILE_AT_START {
        match autostart::reconcile(app, start_with_system) {
            Ok(enabled) if enabled != start_with_system => {
                log::info!("start with the system: {enabled}, as chosen in the system's settings");
                // Before the window asks for the settings.
                let pool = &app.state::<commands::AppDatabase>().0;
                if let Err(error) = tauri::async_runtime::block_on(
                    preferences::save_start_with_system(pool, enabled),
                ) {
                    log::warn!("start with the system: {error}");
                }
            }
            Ok(_) => {}
            Err(error) => log::warn!("start with the system: {error}"),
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
    fn finder_entry_is_declared_and_translated() {
        let plist = include_str!("../Info.plist");
        // The selector in `finder_service` starts with it.
        assert!(plist.contains("<string>sendFiles</string>"));
        assert!(plist.contains(&format!("<string>{PRODUCT_NAME}</string>")));
        let title = format!("Send to {PRODUCT_NAME}");
        assert!(plist.contains(&format!("<string>{title}</string>")));

        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let files = config["bundle"]["macOS"]["files"].as_object().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let languages = std::fs::read_dir(root.join("../src/lib/i18n"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "language-tags.json")
            .filter_map(|name| name.strip_suffix(".json").map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(languages.len(), files.len());
        for language in languages {
            let source = files[&format!("Resources/{language}.lproj")]
                .as_str()
                .unwrap();
            let strings =
                std::fs::read_to_string(root.join(source).join("ServicesMenu.strings")).unwrap();
            let translation = strings
                .trim()
                .strip_prefix(&format!("\"{title}\" = \""))
                .and_then(|rest| rest.strip_suffix("\";"))
                .unwrap_or_else(|| panic!("{language}: {strings}"));
            assert!(translation.contains(PRODUCT_NAME), "{language}");
        }
    }

    #[test]
    fn linux_entries_are_installed_and_translated() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let files = config["bundle"]["linux"]["deb"]["files"]
            .as_object()
            .unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |target: &str| {
            std::fs::read_to_string(root.join(files[target].as_str().unwrap()))
                .unwrap()
                // A checkout on Windows can have them.
                .replace("\r\n", "\n")
        };
        let command = format!(
            "\nExec={} {} %F\n",
            env!("CARGO_PKG_NAME"),
            sent_files::SEND_ARGUMENT
        );

        // In the "Send To" menu, so the name of the app is enough.
        let thunar = read("/usr/share/Thunar/sendto/paperless-ai-desktop.desktop");
        assert!(thunar.contains(&command));
        assert!(thunar.contains(&format!("\nName={PRODUCT_NAME}\n")));

        let dolphin = read("/usr/share/kio/servicemenus/paperless-ai-desktop.desktop");
        let nemo = read("/usr/share/nemo/actions/paperless-ai-desktop.nemo_action");
        let nautilus = read("/usr/share/nautilus-python/extensions/paperless_ai_desktop.py");
        assert!(dolphin.contains(&command));
        assert!(nemo.contains(&command));
        assert!(nautilus.contains(&format!(
            "[\"{}\", \"{}\", *paths]",
            env!("CARGO_PKG_NAME"),
            sent_files::SEND_ARGUMENT
        )));

        // The same titles as in the Finder.
        for entry in std::fs::read_dir(root.join("macos")).unwrap() {
            let directory = entry.unwrap().path();
            let language = directory.file_stem().unwrap().to_str().unwrap().to_owned();
            let strings = std::fs::read_to_string(directory.join("ServicesMenu.strings")).unwrap();
            let title = strings.trim().rsplit('"').nth(1).unwrap();
            let locale = match language.as_str() {
                "pt-BR" => "pt",
                "zh-Hans" => "zh_CN",
                other => other,
            };
            let key = match locale {
                "en" => "Name".to_owned(),
                other => format!("Name[{other}]"),
            };
            for file in [&dolphin, &nemo] {
                assert!(file.contains(&format!("\n{key}={title}\n")), "{language}");
            }
            assert!(
                nautilus.contains(&format!("\"{locale}\": \"{title}\"")),
                "{language}"
            );
        }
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
