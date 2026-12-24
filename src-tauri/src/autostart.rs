//! Start with the system: a login item (`tauri-plugin-autostart`: the `HKCU\…\Run` key on Windows,
//! a LaunchAgent on macOS, an XDG autostart entry on Linux) that starts the app with
//! [`HIDDEN_ARGUMENT`], so it comes up in the tray without a window.
//!
//! Ported from Lymic's `app/autostart.rs` (login-item path only; Lymic's MSIX StartupTask path has
//! no counterpart here). The decisions are plain functions over a [`LoginItem`] port, tested with
//! a fake; the plugin is the thin adapter.

use std::ffi::{OsStr, OsString};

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

/// Whether the login item started the app with these arguments, rather than the user.
pub fn is_system_start<S: AsRef<OsStr>>(args: &[S]) -> bool {
    args.iter().any(|arg| arg.as_ref() == HIDDEN_ARGUMENT)
}

/// Whether this launch keeps the window hidden: started by the login item, and signed in. Without
/// an Account there is nothing to do in the background, so the window shows.
pub fn should_start_hidden(args: &[OsString], signed_in: bool) -> bool {
    signed_in && is_system_start(args)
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
    set_enabled(&PluginLoginItem(&app.autolaunch()), enabled)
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

    fn args(extra: &[&str]) -> Vec<OsString> {
        std::iter::once("paperless-ai-desktop")
            .chain(extra.iter().copied())
            .map(OsString::from)
            .collect()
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
        assert!(should_start_hidden(&args(&[HIDDEN_ARGUMENT]), true));
        assert!(!should_start_hidden(&args(&[HIDDEN_ARGUMENT]), false));
        assert!(!should_start_hidden(&args(&[]), true));
        assert!(!should_start_hidden(&args(&["--hidden-not"]), true));
    }
}
