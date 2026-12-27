//! Start with the system: a login item (`tauri-plugin-autostart`: the `HKCU\…\Run` key on Windows,
//! a LaunchAgent on macOS, an XDG autostart entry on Linux) that starts the app with
//! [`HIDDEN_ARGUMENT`], so it comes up in the tray without a window.
//!
//! In the Microsoft Store package it is the startup task of the package instead ([`startup_task`]):
//! Windows does not see a `Run` key that a packaged app writes.
//!
//! Ported from Lymic's `app/autostart.rs`. The decisions are plain functions over a [`LoginItem`] port, tested with
//! a fake; the plugin is the thin adapter.

use std::ffi::OsStr;

/// Argument the login item passes, so that the app starts hidden in the tray.
pub const HIDDEN_ARGUMENT: &str = "--hidden";

/// The OS login item.
pub trait LoginItem {
    fn is_enabled(&self) -> Result<bool, String>;
    fn enable(&self) -> Result<(), String>;
    fn disable(&self) -> Result<(), String>;
}

/// Turns the login item on or off. Touches the OS only when it differs, and reads the outcome
/// back rather than assuming it.
pub fn set_enabled(item: &impl LoginItem, enabled: bool) -> Result<(), String> {
    if item.is_enabled()? == enabled {
        return Ok(());
    }
    if enabled {
        item.enable()?;
    } else {
        item.disable()?;
    }
    if item.is_enabled()? != enabled {
        return Err(format!(
            "the system did not {} starting with the system",
            if enabled { "turn on" } else { "turn off" }
        ));
    }
    Ok(())
}

/// Brings the login item and the stored setting together at start and returns the setting to keep.
/// `chosen` is what the user or a policy decided in the system's own settings, which wins. Without
/// such a choice the login item follows the setting.
pub fn reconcile_with(
    item: &impl LoginItem,
    chosen: Option<bool>,
    stored: bool,
) -> Result<bool, String> {
    if let Some(chosen) = chosen {
        return Ok(chosen);
    }
    set_enabled(item, stored)?;
    Ok(stored)
}

/// Whether the login item started the app with these arguments, rather than the user.
pub fn is_system_start<S: AsRef<OsStr>>(args: &[S]) -> bool {
    args.iter().any(|arg| arg.as_ref() == HIDDEN_ARGUMENT)
}

/// Whether this launch keeps the window hidden: started by the login item, and signed in. Without
/// an Account there is nothing to do in the background, so the window shows.
pub fn should_start_hidden(by_system: bool, signed_in: bool) -> bool {
    signed_in && by_system
}

/// The startup task in `msix/AppxManifest.template.xml`.
pub const STARTUP_TASK_ID: &str = "PaperlessAiDesktopStartup";

/// Whether the startup task of the Store package started the app. It passes no arguments. Windows
/// answers this only once, so call it once at start.
pub fn is_startup_task_start() -> bool {
    #[cfg(windows)]
    return crate::store_package::is_store_package() && startup_task::started_the_app();
    #[cfg(not(windows))]
    false
}

/// The startup task of the Store package as a [`LoginItem`]. When the user turned it off in the
/// Windows settings or a policy forbids it, Windows keeps it off, which [`set_enabled`] reports.
#[cfg(windows)]
mod startup_task {
    use super::{LoginItem, STARTUP_TASK_ID};
    use windows::core::{Result as WinResult, HSTRING};
    use windows::ApplicationModel::{
        Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState,
    };

    pub struct PackageStartupTask;

    fn task() -> WinResult<StartupTask> {
        StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK_ID))?.join()
    }

    fn state() -> Result<StartupTaskState, String> {
        task()
            .and_then(|task| task.State())
            .map_err(|error| error.to_string())
    }

    /// What was decided in the Windows settings or by a policy.
    pub fn chosen() -> Result<Option<bool>, String> {
        state().map(choice)
    }

    /// `Disabled` is no choice: the task is in this state before the app turns it on for the first
    /// time, and after the app turned it off. An enabled task that the setting has as off was
    /// turned on in the Windows settings.
    pub(super) fn choice(state: StartupTaskState) -> Option<bool> {
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Some(true),
            StartupTaskState::DisabledByUser | StartupTaskState::DisabledByPolicy => Some(false),
            _ => None,
        }
    }

    impl LoginItem for PackageStartupTask {
        fn is_enabled(&self) -> Result<bool, String> {
            Ok(choice(state()?) == Some(true))
        }

        fn enable(&self) -> Result<(), String> {
            task()
                .and_then(|task| task.RequestEnableAsync()?.join())
                .map(|_| ())
                .map_err(|error| error.to_string())
        }

        fn disable(&self) -> Result<(), String> {
            task()
                .and_then(|task| task.Disable())
                .map_err(|error| error.to_string())
        }
    }

    pub fn started_the_app() -> bool {
        AppInstance::GetActivatedEventArgs()
            .and_then(|args| args.Kind())
            .is_ok_and(|kind| kind == ActivationKind::StartupTask)
    }
}

/// Whether the login item is made to follow the setting at start. Only for release builds: a
/// debug build would register `target/debug/…` to start with the system.
pub const RECONCILE_AT_START: bool = !cfg!(debug_assertions);

/// The plugin's manager as a [`LoginItem`].
pub struct PluginLoginItem<'a>(pub &'a tauri_plugin_autostart::AutoLaunchManager);

impl LoginItem for PluginLoginItem<'_> {
    fn is_enabled(&self) -> Result<bool, String> {
        self.0.is_enabled().map_err(|error| error.to_string())
    }

    fn enable(&self) -> Result<(), String> {
        self.0.enable().map_err(|error| error.to_string())
    }

    fn disable(&self) -> Result<(), String> {
        self.0.disable().map_err(|error| error.to_string())
    }
}

/// Turns the app's login item on or off.
pub fn apply<R: tauri::Runtime>(app: &tauri::AppHandle<R>, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    #[cfg(windows)]
    if crate::store_package::is_store_package() {
        return on_own_thread(move || set_enabled(&startup_task::PackageStartupTask, enabled));
    }
    set_enabled(&PluginLoginItem(&app.autolaunch()), enabled)
}

/// Makes the login item follow the `stored` setting at start and returns the setting to keep. The
/// startup task of the Store package is always listed in the Windows settings, so there the
/// setting follows what the user chose in Windows.
pub fn reconcile<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    stored: bool,
) -> Result<bool, String> {
    #[cfg(windows)]
    if crate::store_package::is_store_package() {
        return on_own_thread(move || {
            let chosen = startup_task::chosen()?;
            reconcile_with(&startup_task::PackageStartupTask, chosen, stored)
        });
    }
    apply(app, stored)?;
    Ok(stored)
}

/// Waiting for Windows could block the thread of the window.
#[cfg(windows)]
fn on_own_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    std::thread::spawn(work)
        .join()
        .unwrap_or_else(|_| Err("the startup task could not be read or changed".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A login item; `stuck` models a system that ignores the change.
    #[derive(Default)]
    struct FakeLoginItem {
        enabled: Cell<bool>,
        stuck: bool,
        fails: bool,
        writes: Cell<u32>,
    }

    impl LoginItem for FakeLoginItem {
        fn is_enabled(&self) -> Result<bool, String> {
            if self.fails {
                return Err("registry unavailable".into());
            }
            Ok(self.enabled.get())
        }
        fn enable(&self) -> Result<(), String> {
            self.writes.set(self.writes.get() + 1);
            if !self.stuck {
                self.enabled.set(true);
            }
            Ok(())
        }
        fn disable(&self) -> Result<(), String> {
            self.writes.set(self.writes.get() + 1);
            if !self.stuck {
                self.enabled.set(false);
            }
            Ok(())
        }
    }

    #[test]
    fn turns_the_login_item_on_and_off() {
        let item = FakeLoginItem::default();
        set_enabled(&item, true).unwrap();
        assert!(item.enabled.get());
        set_enabled(&item, false).unwrap();
        assert!(!item.enabled.get());
        assert_eq!(item.writes.get(), 2);
    }

    #[test]
    fn leaves_the_system_alone_when_it_already_matches() {
        let item = FakeLoginItem::default();
        set_enabled(&item, false).unwrap();
        item.enabled.set(true);
        set_enabled(&item, true).unwrap();
        assert_eq!(item.writes.get(), 0);
    }

    #[test]
    fn a_change_the_system_did_not_take_is_an_error() {
        let item = FakeLoginItem {
            stuck: true,
            ..FakeLoginItem::default()
        };
        let error = set_enabled(&item, true).unwrap_err();
        assert!(error.contains("turn on"), "{error}");
    }

    #[test]
    fn a_choice_in_the_system_settings_wins_at_start() {
        for chosen in [true, false] {
            let item = FakeLoginItem::default();
            item.enabled.set(chosen);
            assert_eq!(reconcile_with(&item, Some(chosen), !chosen), Ok(chosen));
            assert_eq!(item.writes.get(), 0);
        }
    }

    #[test]
    fn without_a_choice_the_login_item_follows_the_setting_at_start() {
        let item = FakeLoginItem::default();
        assert_eq!(reconcile_with(&item, None, true), Ok(true));
        assert!(item.enabled.get());
    }

    #[cfg(windows)]
    #[test]
    fn a_task_only_the_app_turned_off_is_no_choice() {
        use windows::ApplicationModel::StartupTaskState as State;
        for (state, expected) in [
            (State::Disabled, None),
            (State::DisabledByUser, Some(false)),
            (State::DisabledByPolicy, Some(false)),
            (State::Enabled, Some(true)),
            (State::EnabledByPolicy, Some(true)),
        ] {
            assert_eq!(startup_task::choice(state), expected, "{state:?}");
        }
    }

    #[test]
    fn a_failing_system_call_is_surfaced() {
        let item = FakeLoginItem {
            fails: true,
            ..FakeLoginItem::default()
        };
        assert!(set_enabled(&item, true).is_err());
    }

    #[test]
    fn tells_a_start_by_the_system_from_one_by_the_user() {
        assert!(is_system_start(&["paperless-ai-desktop", HIDDEN_ARGUMENT]));
        assert!(!is_system_start(&["paperless-ai-desktop"]));
        assert!(!is_system_start(&["paperless-ai-desktop", "--hidden-not"]));
        assert!(!is_system_start::<&str>(&[]));
    }

    #[test]
    fn starts_hidden_only_from_the_login_item_and_signed_in() {
        assert!(should_start_hidden(true, true));
        assert!(!should_start_hidden(true, false));
        assert!(!should_start_hidden(false, true));
    }

    #[test]
    fn a_test_was_not_started_by_the_startup_task() {
        assert!(!is_startup_task_start());
    }

    /// Without the package Windows answers with an error, not a crash.
    #[cfg(windows)]
    #[test]
    fn the_startup_task_fails_cleanly_outside_the_package() {
        assert!(startup_task::PackageStartupTask.is_enabled().is_err());
    }
}
