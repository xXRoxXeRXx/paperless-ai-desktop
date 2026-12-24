//! The system tray: an icon that shows the state of Synchronization and a menu with a state line,
//! Open, Pause all/Resume all and Quit. Closing the main window hides it; Quit in the menu exits. The
//! texts follow the Rust locale (German or English per the Language setting).
//!
//! Ported from Lymic's `app/tray.rs` (menu built once, items kept in state and updated in place;
//! left click opens the window except on macOS, where it opens the menu). Lymic shows one icon;
//! here the icon changes with the state ([`TrayIconKind`]).
//!
//! [`view`] is the pure part: state in, texts and icon out. The rest applies it to Tauri.

use crate::account::AccountStatus;
use crate::accounts::Accounts;
use crate::locale::{CurrentLocale, Locale};
use crate::sync::progress::SyncProgress;
use crate::sync::SyncStatus;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// Menu item ids.
const STATUS_ID: &str = "status";
const TOGGLE_ID: &str = "toggle";
const OPEN_ID: &str = "open";
const QUIT_ID: &str = "quit";

/// Which icon the tray shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    /// Everything is synchronized.
    Idle,
    Synchronizing,
    Paused,
    /// Offline, sign-in required, or Failed Synchronizations are waiting.
    Problem,
}

impl TrayIconKind {
    /// The PNG for this state (`scripts/generate-tray-icons.py`).
    pub fn png(self) -> &'static [u8] {
        match self {
            Self::Idle => include_bytes!("../icons/tray/idle.png"),
            Self::Synchronizing => include_bytes!("../icons/tray/synchronizing.png"),
            Self::Paused => include_bytes!("../icons/tray/paused.png"),
            Self::Problem => include_bytes!("../icons/tray/problem.png"),
        }
    }
}

/// What the "Pause all"/"Resume all" item does, for every signed-in Account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayToggle {
    Pause,
    Resume,
}

/// What the tray shows for one state: everything [`apply`] needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub icon: TrayIconKind,
    /// The first, disabled menu item.
    pub status_line: String,
    pub tooltip: String,
    pub toggle: TrayToggle,
    pub toggle_label: String,
    /// Only a signed-in Account can be paused or resumed.
    pub toggle_enabled: bool,
    pub open_label: String,
    pub quit_label: String,
}

/// Whether there is an Account whose state the tray can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayAccount {
    #[default]
    Open,
    SignedOut,
    /// Signed in, but its database cannot be opened.
    Unavailable,
}

/// The state the tray reflects.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TrayInput {
    /// The id of the open Account; events of any other Account do not count.
    pub id: Option<i64>,
    pub account: TrayAccount,
    /// The state of an open Account.
    pub status: SyncStatus,
    /// Number of Failed Synchronizations.
    pub failed: i64,
    /// `(done, total)` of the running Synchronization, from the last progress event.
    pub progress: Option<(u64, u64)>,
    /// Whether every signed-in Account is paused; `None` when there is none ([`Accounts::all_paused`]).
    pub all_paused: Option<bool>,
}

impl TrayInput {
    /// Shows `current`, the state just read. For the same Account the count of Failed
    /// Synchronizations and a running Synchronization's progress stay.
    fn show(&mut self, current: TrayInput) {
        if current.id.is_some() && current.id == self.id {
            self.set_status(current.status);
            self.all_paused = current.all_paused;
        } else {
            *self = current;
        }
    }

    fn set_status(&mut self, status: SyncStatus) {
        self.status = status;
        if status != SyncStatus::Synchronizing {
            self.progress = None;
        }
    }
}

/// The texts of the tray in one language. The wording matches the main window (`status_*` keys).
struct Texts {
    synchronized: &'static str,
    synchronizing: &'static str,
    /// `{done}` and `{total}` are replaced.
    synchronizing_count: &'static str,
    paused: &'static str,
    offline: &'static str,
    http_refused: &'static str,
    sign_in_required: &'static str,
    companion_mode: &'static str,
    account_unavailable: &'static str,
    failed_one: &'static str,
    /// `{count}` is replaced.
    failed_other: &'static str,
    pause: &'static str,
    resume: &'static str,
    open: &'static str,
    quit: &'static str,
}

const EN: Texts = Texts {
    synchronized: "Synchronized",
    synchronizing: "Synchronizing…",
    synchronizing_count: "Synchronizing {done} of {total}",
    paused: "Paused",
    offline: "Offline",
    http_refused: "Not in your home network",
    sign_in_required: "Sign-in required",
    companion_mode: "Sign in to Paperless-ngx",
    account_unavailable: "The data of this account cannot be opened",
    failed_one: "1 file could not be synchronized",
    failed_other: "{count} files could not be synchronized",
    pause: "Pause all",
    resume: "Resume all",
    open: "Open Paperless-AI Desktop",
    quit: "Quit",
};

const DE: Texts = Texts {
    synchronized: "Synchronisiert",
    synchronizing: "Synchronisiere …",
    synchronizing_count: "Synchronisiere {done} von {total}",
    paused: "Pausiert",
    offline: "Offline",
    http_refused: "Nicht in deinem Heimnetz",
    sign_in_required: "Anmeldung erforderlich",
    companion_mode: "Bei Paperless-ngx anmelden",
    account_unavailable: "Die Daten dieses Kontos können nicht geöffnet werden",
    failed_one: "1 Datei konnte nicht synchronisiert werden",
    failed_other: "{count} Dateien konnten nicht synchronisiert werden",
    pause: "Alle pausieren",
    resume: "Alle fortsetzen",
    open: "Paperless-AI Desktop öffnen",
    quit: "Beenden",
};

fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &EN,
        Locale::De => &DE,
    }
}

/// The icon, menu texts and tooltip for a state, in a language.
pub fn view(input: &TrayInput, locale: Locale) -> TrayView {
    let texts = texts(locale);
    let (icon, status_line) = match input.status {
        _ if input.account == TrayAccount::Unavailable => {
            (TrayIconKind::Problem, texts.account_unavailable.to_owned())
        }
        SyncStatus::Synchronizing => (
            TrayIconKind::Synchronizing,
            match input.progress {
                Some((done, total)) if total > 0 => texts
                    .synchronizing_count
                    // The file being worked on is number done + 1, as in the main window.
                    .replace("{done}", &(done + 1).min(total).to_string())
                    .replace("{total}", &total.to_string()),
                _ => texts.synchronizing.to_owned(),
            },
        ),
        SyncStatus::Paused => (TrayIconKind::Paused, texts.paused.to_owned()),
        SyncStatus::Offline => (TrayIconKind::Problem, texts.offline.to_owned()),
        SyncStatus::HttpRefused => (TrayIconKind::Problem, texts.http_refused.to_owned()),
        SyncStatus::SignInRequired => (TrayIconKind::Problem, texts.sign_in_required.to_owned()),
        SyncStatus::CompanionMode => (TrayIconKind::Problem, texts.companion_mode.to_owned()),
        SyncStatus::Synchronized if input.failed == 1 => {
            (TrayIconKind::Problem, texts.failed_one.to_owned())
        }
        SyncStatus::Synchronized if input.failed > 1 => (
            TrayIconKind::Problem,
            texts
                .failed_other
                .replace("{count}", &input.failed.to_string()),
        ),
        SyncStatus::Synchronized => (TrayIconKind::Idle, texts.synchronized.to_owned()),
    };
    let toggle = match input.all_paused {
        Some(true) => TrayToggle::Resume,
        _ => TrayToggle::Pause,
    };
    TrayView {
        icon,
        tooltip: format!("{} – {status_line}", crate::PRODUCT_NAME),
        status_line,
        toggle,
        toggle_label: match toggle {
            TrayToggle::Pause => texts.pause,
            TrayToggle::Resume => texts.resume,
        }
        .to_owned(),
        toggle_enabled: input.all_paused.is_some(),
        open_label: texts.open.to_owned(),
        quit_label: texts.quit.to_owned(),
    }
}

/// The tray's handles and the state it shows (Tauri state).
struct Tray {
    icon: TrayIcon,
    status: MenuItem<tauri::Wry>,
    toggle: MenuItem<tauri::Wry>,
    open: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    input: Mutex<TrayInput>,
    /// The icon set last, so it is replaced only on a change.
    shown_icon: Mutex<Option<TrayIconKind>>,
}

/// Builds the tray. Call once in `setup`, after the Accounts and the locale are managed.
pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    let input = current_input(app.handle());
    let initial = view(&input, app.state::<CurrentLocale>().get());
    let status = MenuItem::with_id(app, STATUS_ID, &initial.status_line, false, None::<&str>)?;
    let toggle = MenuItem::with_id(
        app,
        TOGGLE_ID,
        &initial.toggle_label,
        initial.toggle_enabled,
        None::<&str>,
    )?;
    let open = MenuItem::with_id(app, OPEN_ID, &initial.open_label, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT_ID, &initial.quit_label, true, None::<&str>)?;
    let separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    let separator2 = tauri::menu::PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&status, &separator, &toggle, &open, &separator2, &quit],
    )?;

    let builder = TrayIconBuilder::with_id("main")
        .icon(Image::from_bytes(initial.icon.png())?)
        .tooltip(&initial.tooltip)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            QUIT_ID => app.exit(0),
            OPEN_ID => show_main_window(app),
            TOGGLE_ID => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { toggle_pause(&app).await });
            }
            _ => {}
        })
        .on_tray_icon_event(|_tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                #[cfg(not(target_os = "macos"))]
                show_main_window(_tray.app_handle());
            }
        });
    // macOS opens the menu on a left click, as menu bar items do; elsewhere a left click opens
    // the window and the right click the menu.
    let builder = builder.show_menu_on_left_click(cfg!(target_os = "macos"));
    let icon = builder.build(app)?;

    app.manage(Tray {
        icon,
        status,
        toggle,
        open,
        quit,
        input: Mutex::new(input),
        shown_icon: Mutex::new(Some(initial.icon)),
    });

    let handle = app.handle().clone();
    app.state::<CurrentLocale>()
        .subscribe(std::sync::Arc::new(move |_| apply(&handle)));
    // Again, since a change before the tray was managed did not reach it.
    show_current(app.handle());
    Ok(())
}

/// The overall state of Account `id` changed. Of any Account this can change what "Pause all" does;
/// the rest shows only the current one. For that one it also re-counts the Failed Synchronizations,
/// since a run that ends may have added some.
pub fn on_status(app: &AppHandle, id: i64, status: SyncStatus) {
    let accounts = app.state::<Accounts>();
    update(app, |input| {
        input.all_paused = accounts.all_paused();
        if input.id == Some(id) {
            input.set_status(status);
        }
    });
    if accounts.is_current(id) {
        refresh_failed(app);
    }
}

/// Progress of the running Synchronization of Account `id`.
pub fn on_progress(app: &AppHandle, id: i64, progress: &SyncProgress) {
    let value = (progress.total > 0).then_some((progress.done, progress.total));
    update_account(app, id, |input| input.progress = value);
}

/// Another Account may be current now, or none: shows its state.
pub fn show_current(app: &AppHandle) {
    // Read while the tray's state is locked, so a status event in between is not overwritten.
    update(app, |input| input.show(current_input(app)));
    refresh_failed(app);
}

/// The state of the current Account, before its Failed Synchronizations are counted.
fn current_input(app: &AppHandle) -> TrayInput {
    let accounts = app.state::<Accounts>();
    if let Some(current) = accounts.current() {
        return TrayInput {
            id: Some(current.id),
            account: TrayAccount::Open,
            status: current.engine.status(),
            all_paused: accounts.all_paused(),
            ..TrayInput::default()
        };
    }
    let account = match accounts.last_status() {
        AccountStatus::Unavailable { .. } => TrayAccount::Unavailable,
        _ => TrayAccount::SignedOut,
    };
    TrayInput {
        account,
        ..TrayInput::default()
    }
}

/// Reads the number of Failed Synchronizations and shows it.
pub fn refresh_failed(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(account) = app.state::<Accounts>().current() else {
            return;
        };
        if let Ok(failed) = crate::db::local_files::count_failed(&account.pool).await {
            update_account(&app, account.id, |input| input.failed = failed);
        }
    });
}

/// Changes the state of Account `id`, unless the tray shows another one by now.
fn update_account(app: &AppHandle, id: i64, change: impl FnOnce(&mut TrayInput)) {
    update(app, |input| {
        if input.id == Some(id) {
            change(input);
        }
    });
}

fn update(app: &AppHandle, change: impl FnOnce(&mut TrayInput)) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    {
        let mut input = tray.input.lock().unwrap_or_else(|p| p.into_inner());
        let before = *input;
        change(&mut input);
        if *input == before {
            return;
        }
    }
    apply(app);
}

/// Shows the current state in the current language.
fn apply(app: &AppHandle) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let input = *tray.input.lock().unwrap_or_else(|p| p.into_inner());
    let locale = app
        .try_state::<CurrentLocale>()
        .map(|current| current.get())
        .unwrap_or_default();
    let view = view(&input, locale);
    let _ = tray.status.set_text(&view.status_line);
    let _ = tray.toggle.set_text(&view.toggle_label);
    let _ = tray.toggle.set_enabled(view.toggle_enabled);
    let _ = tray.open.set_text(&view.open_label);
    let _ = tray.quit.set_text(&view.quit_label);
    let _ = tray.icon.set_tooltip(Some(&view.tooltip));
    let mut shown = tray.shown_icon.lock().unwrap_or_else(|p| p.into_inner());
    if *shown != Some(view.icon) {
        if let Ok(image) = Image::from_bytes(view.icon.png()) {
            if tray.icon.set_icon(Some(image)).is_ok() {
                *shown = Some(view.icon);
            }
        }
    }
}

/// "Pause all" or "Resume all", depending on the current state.
async fn toggle_pause(app: &AppHandle) {
    let accounts = app.state::<Accounts>().inner().clone();
    accounts.toggle_pause_all().await;
    // Resuming an Account whose state is not "Paused" sends no event.
    show_current(app);
}

/// Closing the main window hides it; the app keeps running in the tray.
pub fn hide_on_close(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        let _ = window.hide();
        api.prevent_close();
    }
}

/// Shows, unminimizes and focuses the main window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(status: SyncStatus) -> TrayInput {
        TrayInput {
            status,
            all_paused: Some(status == SyncStatus::Paused),
            ..TrayInput::default()
        }
    }

    #[test]
    fn showing_the_same_account_again_keeps_its_progress_and_failures() {
        let current = |id, status| TrayInput {
            id: Some(id),
            ..input(status)
        };
        let mut shown = TrayInput {
            failed: 2,
            progress: Some((3, 10)),
            ..current(1, SyncStatus::Synchronizing)
        };
        shown.show(current(1, SyncStatus::Synchronizing));
        assert_eq!((shown.failed, shown.progress), (2, Some((3, 10))));

        shown.show(current(1, SyncStatus::Paused));
        assert_eq!((shown.status, shown.failed), (SyncStatus::Paused, 2));
        assert_eq!(shown.all_paused, Some(true));
        assert_eq!(shown.progress, None);

        shown.show(current(2, SyncStatus::Synchronized));
        assert_eq!(shown, current(2, SyncStatus::Synchronized));

        let signed_out = TrayInput {
            account: TrayAccount::SignedOut,
            ..TrayInput::default()
        };
        shown.show(signed_out);
        assert_eq!(shown, signed_out);
    }

    #[test]
    fn each_state_has_its_icon() {
        let icon = |input: TrayInput| view(&input, Locale::En).icon;
        assert_eq!(icon(input(SyncStatus::Synchronized)), TrayIconKind::Idle);
        assert_eq!(
            icon(input(SyncStatus::Synchronizing)),
            TrayIconKind::Synchronizing
        );
        assert_eq!(icon(input(SyncStatus::Paused)), TrayIconKind::Paused);
        assert_eq!(icon(input(SyncStatus::Offline)), TrayIconKind::Problem);
        assert_eq!(icon(input(SyncStatus::HttpRefused)), TrayIconKind::Problem);
        assert_eq!(
            icon(input(SyncStatus::SignInRequired)),
            TrayIconKind::Problem
        );
        assert_eq!(
            icon(input(SyncStatus::CompanionMode)),
            TrayIconKind::Problem
        );
        let failed = TrayInput {
            failed: 2,
            ..input(SyncStatus::Synchronized)
        };
        assert_eq!(icon(failed), TrayIconKind::Problem);
    }

    #[test]
    fn a_running_or_paused_sync_is_not_hidden_by_failures() {
        let with_failures = |status| TrayInput {
            failed: 3,
            ..input(status)
        };
        assert_eq!(
            view(&with_failures(SyncStatus::Synchronizing), Locale::En).icon,
            TrayIconKind::Synchronizing
        );
        assert_eq!(
            view(&with_failures(SyncStatus::Paused), Locale::En).icon,
            TrayIconKind::Paused
        );
    }

    #[test]
    fn status_lines_in_english() {
        let line = |input: TrayInput| view(&input, Locale::En).status_line;
        assert_eq!(line(input(SyncStatus::Synchronized)), "Synchronized");
        assert_eq!(line(input(SyncStatus::Synchronizing)), "Synchronizing…");
        assert_eq!(line(input(SyncStatus::Paused)), "Paused");
        assert_eq!(line(input(SyncStatus::Offline)), "Offline");
        assert_eq!(
            line(input(SyncStatus::HttpRefused)),
            "Not in your home network"
        );
        assert_eq!(line(input(SyncStatus::SignInRequired)), "Sign-in required");
        assert_eq!(
            line(input(SyncStatus::CompanionMode)),
            "Sign in to Paperless-ngx"
        );
        let failed = |failed| TrayInput {
            failed,
            ..input(SyncStatus::Synchronized)
        };
        assert_eq!(line(failed(1)), "1 file could not be synchronized");
        assert_eq!(line(failed(12)), "12 files could not be synchronized");
    }

    #[test]
    fn status_lines_in_german() {
        let line = |input: TrayInput| view(&input, Locale::De).status_line;
        assert_eq!(line(input(SyncStatus::Synchronized)), "Synchronisiert");
        assert_eq!(line(input(SyncStatus::Paused)), "Pausiert");
        assert_eq!(
            line(input(SyncStatus::HttpRefused)),
            "Nicht in deinem Heimnetz"
        );
        assert_eq!(
            line(input(SyncStatus::SignInRequired)),
            "Anmeldung erforderlich"
        );
        assert_eq!(
            line(input(SyncStatus::CompanionMode)),
            "Bei Paperless-ngx anmelden"
        );
        let failed = TrayInput {
            failed: 2,
            ..input(SyncStatus::Synchronized)
        };
        assert_eq!(
            line(failed),
            "2 Dateien konnten nicht synchronisiert werden"
        );
    }

    #[test]
    fn progress_counts_the_file_being_worked_on() {
        let running = |progress| TrayInput {
            progress,
            ..input(SyncStatus::Synchronizing)
        };
        assert_eq!(
            view(&running(Some((2, 10))), Locale::En).status_line,
            "Synchronizing 3 of 10"
        );
        assert_eq!(
            view(&running(Some((10, 10))), Locale::De).status_line,
            "Synchronisiere 10 von 10"
        );
        assert_eq!(
            view(&running(Some((0, 0))), Locale::En).status_line,
            "Synchronizing…"
        );
    }

    #[test]
    fn only_a_signed_in_account_can_be_paused() {
        let shown = |account| {
            let input = TrayInput {
                account,
                all_paused: (account == TrayAccount::Open).then_some(false),
                ..TrayInput::default()
            };
            let view = view(&input, Locale::En);
            (view.icon, view.toggle_enabled)
        };
        assert_eq!(shown(TrayAccount::Open), (TrayIconKind::Idle, true));
        assert_eq!(shown(TrayAccount::SignedOut), (TrayIconKind::Idle, false));
        assert_eq!(
            shown(TrayAccount::Unavailable),
            (TrayIconKind::Problem, false)
        );
    }

    #[test]
    fn toggle_is_resume_only_while_all_accounts_are_paused() {
        for status in [
            SyncStatus::Synchronized,
            SyncStatus::Synchronizing,
            SyncStatus::Offline,
            SyncStatus::SignInRequired,
        ] {
            let shown = view(&input(status), Locale::En);
            assert_eq!(shown.toggle, TrayToggle::Pause);
            assert_eq!(shown.toggle_label, "Pause all");
        }
        let paused = view(&input(SyncStatus::Paused), Locale::De);
        assert_eq!(paused.toggle, TrayToggle::Resume);
        assert_eq!(paused.toggle_label, "Alle fortsetzen");

        let another_runs = TrayInput {
            all_paused: Some(false),
            ..input(SyncStatus::Paused)
        };
        assert_eq!(
            view(&another_runs, Locale::De).toggle_label,
            "Alle pausieren"
        );
    }

    #[test]
    fn menu_items_follow_the_language() {
        let en = view(&input(SyncStatus::Synchronized), Locale::En);
        assert_eq!(en.open_label, "Open Paperless-AI Desktop");
        assert_eq!(en.quit_label, "Quit");
        assert_eq!(en.tooltip, "Paperless-AI Desktop – Synchronized");
        let de = view(&input(SyncStatus::Synchronized), Locale::De);
        assert_eq!(de.open_label, "Paperless-AI Desktop öffnen");
        assert_eq!(de.quit_label, "Beenden");
        assert_eq!(de.tooltip, "Paperless-AI Desktop – Synchronisiert");
    }

    #[test]
    fn every_icon_is_a_valid_png() {
        for kind in [
            TrayIconKind::Idle,
            TrayIconKind::Synchronizing,
            TrayIconKind::Paused,
            TrayIconKind::Problem,
        ] {
            let image = Image::from_bytes(kind.png()).expect("decodes");
            assert_eq!((image.width(), image.height()), (32, 32));
        }
    }
}
