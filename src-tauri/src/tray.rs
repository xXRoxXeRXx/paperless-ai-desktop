//! The system tray: an icon that shows the state of Synchronization and a menu with a state line,
//! Open, Pause all/Resume all and Quit. Closing the main window hides it; Quit in the menu exits. The
//! texts follow the Rust locale (per the Language setting).
//!
//! Ported from Lymic's `app/tray.rs` (menu built once, items kept in state and updated in place;
//! left click opens the window except on macOS, where it opens the menu). Lymic shows one icon;
//! here the icon changes with the state ([`TrayIconKind`]).
//!
//! The tray speaks for all Accounts at once: the most urgent state wins ([`TrayInput`]).
//!
//! [`view`] is the pure part: state in, texts and icon out. The rest applies it to Tauri.

use crate::account::AccountState;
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
    /// An Account is offline, needs a sign-in, cannot be opened or has Failed Synchronizations.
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

/// What the tray knows about one Account.
#[derive(Debug, Clone, PartialEq)]
pub struct TrayAccount {
    pub id: i64,
    /// The Account Name.
    pub name: String,
    pub state: AccountState,
    /// The state of Synchronization; only of a signed-in Account.
    pub status: SyncStatus,
    /// Number of Failed Synchronizations.
    pub failed: i64,
    /// `(done, total)` of the running Synchronization, from the last progress event.
    pub progress: Option<(u64, u64)>,
}

impl TrayAccount {
    fn set_status(&mut self, status: SyncStatus) {
        self.status = status;
        if status != SyncStatus::Synchronizing {
            self.progress = None;
        }
    }

    /// A paused Account still reports the uploads that were running; they do not count any more.
    fn set_progress(&mut self, done: u64, total: u64) {
        let counts = self.status == SyncStatus::Synchronizing && total > 0;
        self.progress = counts.then_some((done, total));
    }

    /// What needs the user's attention, if anything. As in the main window, Failed Synchronizations
    /// count only while nothing runs and the Account is not paused.
    fn problem(&self, texts: &Texts) -> Option<String> {
        let text = match (self.state, self.status) {
            (AccountState::Unavailable, _) => texts.account_unavailable,
            (AccountState::SignedOut, _) | (_, SyncStatus::SignInRequired) => {
                texts.sign_in_required
            }
            (_, SyncStatus::Offline) => texts.offline,
            (_, SyncStatus::HttpRefused) => texts.http_refused,
            (_, SyncStatus::ProxyRefused) => texts.proxy_refused,
            (_, SyncStatus::ClientCertificateMissing) => texts.certificate_missing,
            (_, SyncStatus::ClientCertificateRefused) => texts.certificate_refused,
            (_, SyncStatus::ClientCertificateExpired) => texts.certificate_expired,
            (_, SyncStatus::CompanionMode) => texts.companion_mode,
            (_, SyncStatus::Synchronized) if self.failed == 1 => texts.failed_one,
            (_, SyncStatus::Synchronized) if self.failed > 1 => {
                return Some(count(texts.failed_other, self.failed));
            }
            (_, SyncStatus::Synchronized | SyncStatus::Synchronizing | SyncStatus::Paused) => {
                return None;
            }
        };
        Some(text.to_owned())
    }
}

/// The state the tray reflects.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrayInput {
    /// Every Account, in the order they were added.
    pub accounts: Vec<TrayAccount>,
    /// Whether every signed-in Account is paused; `None` when there is none ([`Accounts::all_paused`]).
    pub all_paused: Option<bool>,
}

impl TrayInput {
    /// Shows `current`, the state just read. The Failed Synchronizations counted for an Account and
    /// the progress of its running Synchronization stay.
    fn show(&mut self, mut current: TrayInput) {
        for account in &mut current.accounts {
            if let Some(shown) = self.accounts.iter().find(|shown| shown.id == account.id) {
                account.failed = shown.failed;
                account.progress = shown.progress;
                account.set_status(account.status);
            }
        }
        *self = current;
    }

    fn account_mut(&mut self, id: i64) -> Option<&mut TrayAccount> {
        self.accounts.iter_mut().find(|account| account.id == id)
    }

    /// The most urgent state of all Accounts: a problem, then a running Synchronization. Paused only
    /// when every Account is.
    fn summary(&self, texts: &Texts) -> (TrayIconKind, String) {
        let problems: Vec<(&TrayAccount, String)> = self
            .accounts
            .iter()
            .filter_map(|account| Some((account, account.problem(texts)?)))
            .collect();
        match problems.as_slice() {
            [] => {}
            [(account, problem)] => {
                let line = format!("{}: {problem}", shortened(&account.name));
                return (TrayIconKind::Problem, line);
            }
            several => {
                let line = count(texts.problems, several.len());
                return (TrayIconKind::Problem, line);
            }
        }
        let is = |status| move |account: &TrayAccount| account.status == status;
        if self.accounts.iter().any(is(SyncStatus::Synchronizing)) {
            let (done, total) = self
                .accounts
                .iter()
                .filter_map(|account| account.progress)
                .fold((0, 0), |sum, (done, total)| (sum.0 + done, sum.1 + total));
            let line = if total > 0 {
                texts
                    .synchronizing_count
                    // The file being worked on is number done + 1, as in the main window.
                    .replace("{done}", &(done + 1).min(total).to_string())
                    .replace("{total}", &total.to_string())
            } else {
                texts.synchronizing.to_owned()
            };
            return (TrayIconKind::Synchronizing, line);
        }
        if !self.accounts.is_empty() && self.accounts.iter().all(is(SyncStatus::Paused)) {
            return (TrayIconKind::Paused, texts.paused.to_owned());
        }
        (TrayIconKind::Idle, texts.synchronized.to_owned())
    }
}

fn count(text: &str, count: impl ToString) -> String {
    text.replace("{count}", &count.to_string())
}

/// An Account Name of any length, short enough for a tooltip (Windows allows 127 characters).
fn shortened(name: &str) -> String {
    const MAX_CHARS: usize = 40;
    if name.chars().count() <= MAX_CHARS {
        return name.to_owned();
    }
    let start: String = name.chars().take(MAX_CHARS - 1).collect();
    format!("{}…", start.trim_end())
}

/// A text for a menu item, where a single `&` marks the next letter as its shortcut.
fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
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
    proxy_refused: &'static str,
    certificate_missing: &'static str,
    certificate_refused: &'static str,
    certificate_expired: &'static str,
    sign_in_required: &'static str,
    companion_mode: &'static str,
    account_unavailable: &'static str,
    failed_one: &'static str,
    /// `{count}` is replaced.
    failed_other: &'static str,
    /// Several Accounts have a problem; `{count}` is replaced.
    problems: &'static str,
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
    http_refused: "Not in your home network or VPN",
    proxy_refused: "Proxy refuses access",
    certificate_missing: "Client certificate required",
    certificate_refused: "Client certificate refused",
    certificate_expired: "Client certificate expired",
    sign_in_required: "Sign-in required",
    companion_mode: "Sign in to Paperless-ngx",
    account_unavailable: "The data of this account cannot be opened",
    failed_one: "1 file could not be synchronized",
    failed_other: "{count} files could not be synchronized",
    problems: "{count} accounts need attention",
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
    http_refused: "Nicht in deinem Heimnetz oder VPN",
    proxy_refused: "Proxy verweigert den Zugriff",
    certificate_missing: "Client-Zertifikat erforderlich",
    certificate_refused: "Client-Zertifikat abgelehnt",
    certificate_expired: "Client-Zertifikat abgelaufen",
    sign_in_required: "Anmeldung erforderlich",
    companion_mode: "Bei Paperless-ngx anmelden",
    account_unavailable: "Die Daten dieses Kontos können nicht geöffnet werden",
    failed_one: "1 Datei konnte nicht synchronisiert werden",
    failed_other: "{count} Dateien konnten nicht synchronisiert werden",
    problems: "Probleme bei {count} Konten",
    pause: "Alle pausieren",
    resume: "Alle fortsetzen",
    open: "Paperless-AI Desktop öffnen",
    quit: "Beenden",
};

const ES: Texts = Texts {
    synchronized: "Sincronizado",
    synchronizing: "Sincronizando…",
    synchronizing_count: "Sincronizando {done} de {total}",
    paused: "En pausa",
    offline: "Sin conexión",
    http_refused: "Fuera de tu red doméstica o VPN",
    proxy_refused: "El proxy deniega el acceso",
    certificate_missing: "Se necesita un certificado de cliente",
    certificate_refused: "Certificado de cliente rechazado",
    certificate_expired: "Certificado de cliente caducado",
    sign_in_required: "Es necesario iniciar sesión",
    companion_mode: "Inicia sesión en Paperless-ngx",
    account_unavailable: "No se pueden abrir los datos de esta cuenta",
    failed_one: "No se pudo sincronizar 1 archivo",
    failed_other: "No se pudieron sincronizar {count} archivos",
    problems: "{count} cuentas requieren tu atención",
    pause: "Pausar todo",
    resume: "Reanudar todo",
    open: "Abrir Paperless-AI Desktop",
    quit: "Salir",
};

const FR: Texts = Texts {
    synchronized: "Synchronisé",
    synchronizing: "Synchronisation…",
    synchronizing_count: "Synchronisation de {done} sur {total}",
    paused: "En pause",
    offline: "Hors ligne",
    http_refused: "Hors de votre réseau domestique ou VPN",
    proxy_refused: "Le proxy refuse l'accès",
    certificate_missing: "Certificat client requis",
    certificate_refused: "Certificat client refusé",
    certificate_expired: "Certificat client expiré",
    sign_in_required: "Connexion requise",
    companion_mode: "Se connecter à Paperless-ngx",
    account_unavailable: "Impossible d'ouvrir les données de ce compte",
    failed_one: "1 fichier n'a pas pu être synchronisé",
    failed_other: "{count} fichiers n'ont pas pu être synchronisés",
    problems: "{count} comptes requièrent votre attention",
    pause: "Tout mettre en pause",
    resume: "Tout reprendre",
    open: "Ouvrir Paperless-AI Desktop",
    quit: "Quitter",
};

const IT: Texts = Texts {
    synchronized: "Sincronizzato",
    synchronizing: "Sincronizzazione…",
    synchronizing_count: "Sincronizzazione di {done} su {total}",
    paused: "In pausa",
    offline: "Offline",
    http_refused: "Fuori dalla tua rete domestica o VPN",
    proxy_refused: "Il proxy nega l'accesso",
    certificate_missing: "Certificato client necessario",
    certificate_refused: "Certificato client rifiutato",
    certificate_expired: "Certificato client scaduto",
    sign_in_required: "Accesso richiesto",
    companion_mode: "Accedi a Paperless-ngx",
    account_unavailable: "Impossibile aprire i dati di questo account",
    failed_one: "Impossibile sincronizzare 1 file",
    failed_other: "Impossibile sincronizzare {count} file",
    problems: "{count} account richiedono attenzione",
    pause: "Metti tutto in pausa",
    resume: "Riprendi tutto",
    open: "Apri Paperless-AI Desktop",
    quit: "Esci",
};

const NL: Texts = Texts {
    synchronized: "Gesynchroniseerd",
    synchronizing: "Synchroniseren…",
    synchronizing_count: "{done} van {total} synchroniseren",
    paused: "Gepauzeerd",
    offline: "Offline",
    http_refused: "Niet in je thuisnetwerk of VPN",
    proxy_refused: "Proxy weigert toegang",
    certificate_missing: "Clientcertificaat vereist",
    certificate_refused: "Clientcertificaat geweigerd",
    certificate_expired: "Clientcertificaat verlopen",
    sign_in_required: "Inloggen vereist",
    companion_mode: "Log in bij Paperless-ngx",
    account_unavailable: "De gegevens van dit account kunnen niet worden geopend",
    failed_one: "1 bestand kon niet worden gesynchroniseerd",
    failed_other: "{count} bestanden konden niet worden gesynchroniseerd",
    problems: "{count} accounts vragen je aandacht",
    pause: "Alles pauzeren",
    resume: "Alles hervatten",
    open: "Paperless-AI Desktop openen",
    quit: "Afsluiten",
};

// "Nie udało się" and "Problemy z" take the same plural form after every number from 2.
const PL: Texts = Texts {
    synchronized: "Zsynchronizowano",
    synchronizing: "Synchronizowanie…",
    synchronizing_count: "Synchronizowanie {done} z {total}",
    paused: "Wstrzymano",
    offline: "Offline",
    http_refused: "Poza Twoją siecią domową lub VPN",
    proxy_refused: "Proxy odmawia dostępu",
    certificate_missing: "Wymagany certyfikat klienta",
    certificate_refused: "Certyfikat klienta odrzucony",
    certificate_expired: "Certyfikat klienta wygasł",
    sign_in_required: "Wymagane logowanie",
    companion_mode: "Zaloguj się do Paperless-ngx",
    account_unavailable: "Nie można otworzyć danych tego konta",
    failed_one: "Nie udało się zsynchronizować 1 pliku",
    failed_other: "Nie udało się zsynchronizować {count} plików",
    problems: "Problemy z {count} kontami",
    pause: "Wstrzymaj wszystko",
    resume: "Wznów wszystko",
    open: "Otwórz Paperless-AI Desktop",
    quit: "Zakończ",
};

const PT_BR: Texts = Texts {
    synchronized: "Sincronizado",
    synchronizing: "Sincronizando…",
    synchronizing_count: "Sincronizando {done} de {total}",
    paused: "Em pausa",
    offline: "Off-line",
    http_refused: "Fora da sua rede doméstica ou VPN",
    proxy_refused: "O proxy recusa o acesso",
    certificate_missing: "Certificado de cliente necessário",
    certificate_refused: "Certificado de cliente recusado",
    certificate_expired: "Certificado de cliente expirado",
    sign_in_required: "É necessário entrar",
    companion_mode: "Entre no Paperless-ngx",
    account_unavailable: "Não é possível abrir os dados desta conta",
    failed_one: "Não foi possível sincronizar 1 arquivo",
    failed_other: "Não foi possível sincronizar {count} arquivos",
    problems: "{count} contas precisam de atenção",
    pause: "Pausar tudo",
    resume: "Retomar tudo",
    open: "Abrir o Paperless-AI Desktop",
    quit: "Sair",
};

const ZH_HANS: Texts = Texts {
    synchronized: "已同步",
    synchronizing: "正在同步…",
    synchronizing_count: "正在同步第 {done} 个，共 {total} 个",
    paused: "已暂停",
    offline: "离线",
    http_refused: "不在您的家庭网络或 VPN 中",
    proxy_refused: "代理拒绝访问",
    certificate_missing: "需要客户端证书",
    certificate_refused: "客户端证书被拒绝",
    certificate_expired: "客户端证书已过期",
    sign_in_required: "需要登录",
    companion_mode: "请登录 Paperless-ngx",
    account_unavailable: "无法打开此账号的数据",
    failed_one: "1 个文件未能同步",
    failed_other: "{count} 个文件未能同步",
    problems: "{count} 个账号需要处理",
    pause: "全部暂停",
    resume: "全部继续",
    open: "打开 Paperless-AI Desktop",
    quit: "退出",
};

const JA: Texts = Texts {
    synchronized: "同期済み",
    synchronizing: "同期しています…",
    synchronizing_count: "同期しています（{done}/{total}）",
    paused: "一時停止中",
    offline: "オフライン",
    http_refused: "ホームネットワークまたは VPN の外です",
    proxy_refused: "プロキシがアクセスを拒否しています",
    certificate_missing: "クライアント証明書が必要です",
    certificate_refused: "クライアント証明書が拒否されました",
    certificate_expired: "クライアント証明書の有効期限が切れています",
    sign_in_required: "サインインが必要です",
    companion_mode: "Paperless-ngx にサインインしてください",
    account_unavailable: "このアカウントのデータを開けません",
    failed_one: "1 件のファイルを同期できませんでした",
    failed_other: "{count} 件のファイルを同期できませんでした",
    problems: "{count} 件のアカウントで対応が必要です",
    pause: "すべて一時停止",
    resume: "すべて再開",
    open: "Paperless-AI Desktop を開く",
    quit: "終了",
};

fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &EN,
        Locale::De => &DE,
        Locale::Es => &ES,
        Locale::Fr => &FR,
        Locale::It => &IT,
        Locale::Nl => &NL,
        Locale::Pl => &PL,
        Locale::PtBr => &PT_BR,
        Locale::ZhHans => &ZH_HANS,
        Locale::Ja => &JA,
    }
}

/// The icon, menu texts and tooltip for a state, in a language.
pub fn view(input: &TrayInput, locale: Locale) -> TrayView {
    let texts = texts(locale);
    let (icon, status_line) = input.summary(texts);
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
    let status = MenuItem::with_id(
        app,
        STATUS_ID,
        menu_text(&initial.status_line),
        false,
        None::<&str>,
    )?;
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
    refresh(app.handle());
    Ok(())
}

/// The state of Account `id` changed. A run that ends may have added Failed Synchronizations, so
/// they are counted again.
pub fn on_status(app: &AppHandle, id: i64, status: SyncStatus) {
    update(app, |input| {
        input.all_paused = app.state::<Accounts>().all_paused();
        if let Some(account) = input.account_mut(id) {
            account.set_status(status);
        }
    });
    refresh_failed(app, id);
}

/// Progress of the running Synchronization of Account `id`.
pub fn on_progress(app: &AppHandle, id: i64, progress: &SyncProgress) {
    update_account(app, id, |account| {
        account.set_progress(progress.done, progress.total);
    });
}

/// The Accounts changed (added, renamed, signed in or out, removed): shows them as they are now.
pub fn refresh(app: &AppHandle) {
    // Read while the tray's state is locked, so a status event in between is not overwritten.
    update(app, |input| input.show(current_input(app)));
    for entry in app.state::<Accounts>().last_list() {
        refresh_failed(app, entry.account.id);
    }
}

/// The state of every Account, before its Failed Synchronizations are counted.
fn current_input(app: &AppHandle) -> TrayInput {
    let accounts = app.state::<Accounts>();
    TrayInput {
        accounts: accounts
            .last_list()
            .into_iter()
            .map(|entry| TrayAccount {
                id: entry.account.id,
                status: accounts
                    .get(entry.account.id)
                    .map(|runtime| runtime.engine.status())
                    .unwrap_or_default(),
                name: entry.account.name,
                state: entry.state,
                failed: 0,
                progress: None,
            })
            .collect(),
        all_paused: accounts.all_paused(),
    }
}

/// Reads the number of Failed Synchronizations of Account `id` and shows it.
pub fn refresh_failed(app: &AppHandle, id: i64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(account) = app.state::<Accounts>().get(id) else {
            return;
        };
        if let Ok(failed) = crate::db::local_files::count_failed(&account.pool).await {
            update_account(&app, id, |account| account.failed = failed);
        }
    });
}

/// Changes what the tray knows about Account `id`, unless it is gone by now.
fn update_account(app: &AppHandle, id: i64, change: impl FnOnce(&mut TrayAccount)) {
    update(app, |input| {
        if let Some(account) = input.account_mut(id) {
            change(account);
        }
    });
}

fn update(app: &AppHandle, change: impl FnOnce(&mut TrayInput)) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    {
        let mut input = tray.input.lock().unwrap_or_else(|p| p.into_inner());
        let before = input.clone();
        change(&mut input);
        if *input == before {
            return;
        }
    }
    apply(app);
}

/// Shows the current state in the current language. Always on the main thread, and the state is read
/// there: calls from several threads run one after the other, so the last one shows the newest state.
/// (A lock instead could deadlock, since the setters of the menu items wait for the main thread.)
fn apply(app: &AppHandle) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || apply_now(&handle)) {
        log::warn!("the tray cannot be updated: {error}");
    }
}

fn apply_now(app: &AppHandle) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let input = tray.input.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let locale = app
        .try_state::<CurrentLocale>()
        .map(|current| current.get())
        .unwrap_or_default();
    let view = view(&input, locale);
    let _ = tray.status.set_text(menu_text(&view.status_line));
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
    refresh(app);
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

    const LOCALES: [Locale; 10] = [
        Locale::En,
        Locale::De,
        Locale::Es,
        Locale::Fr,
        Locale::It,
        Locale::Nl,
        Locale::Pl,
        Locale::PtBr,
        Locale::ZhHans,
        Locale::Ja,
    ];

    fn account(id: i64, status: SyncStatus) -> TrayAccount {
        TrayAccount {
            id,
            name: ["Private", "Company", "Club"][id as usize - 1].to_owned(),
            state: AccountState::SignedIn,
            status,
            failed: 0,
            progress: None,
        }
    }

    fn of(accounts: Vec<TrayAccount>) -> TrayInput {
        let signed_in = |account: &&TrayAccount| account.state == AccountState::SignedIn;
        let paused = |account: &TrayAccount| account.status == SyncStatus::Paused;
        let all_paused = accounts.iter().filter(signed_in).all(paused);
        TrayInput {
            all_paused: accounts.iter().any(|a| signed_in(&a)).then_some(all_paused),
            accounts,
        }
    }

    /// One Account.
    fn input(status: SyncStatus) -> TrayInput {
        of(vec![account(1, status)])
    }

    fn with_failures(failed: i64, status: SyncStatus) -> TrayInput {
        of(vec![TrayAccount {
            failed,
            ..account(1, status)
        }])
    }

    /// Icon and status line of Accounts in these states.
    fn combined(accounts: Vec<TrayAccount>) -> (TrayIconKind, String) {
        let view = view(&of(accounts), Locale::En);
        (view.icon, view.status_line)
    }

    #[test]
    fn showing_the_accounts_again_keeps_their_progress_and_failures() {
        let running = TrayAccount {
            failed: 2,
            progress: Some((3, 10)),
            ..account(1, SyncStatus::Synchronizing)
        };
        let mut shown = of(vec![running.clone()]);
        let renamed = TrayAccount {
            name: "Home".into(),
            ..account(1, SyncStatus::Synchronizing)
        };
        shown.show(of(vec![renamed, account(2, SyncStatus::Paused)]));
        let first = &shown.accounts[0];
        assert_eq!(first.name, "Home");
        assert_eq!((first.failed, first.progress), (2, Some((3, 10))));
        assert_eq!(shown.accounts[1], account(2, SyncStatus::Paused));

        shown.show(input(SyncStatus::Paused));
        let first = &shown.accounts[0];
        assert_eq!((first.failed, first.progress), (2, None));
        assert_eq!(shown.all_paused, Some(true));
        assert_eq!(shown.accounts.len(), 1, "the other was removed");
    }

    #[test]
    fn the_most_urgent_state_of_all_accounts_wins() {
        use SyncStatus::{Paused, SignInRequired, Synchronized, Synchronizing};
        let states = |states: &[SyncStatus]| {
            let accounts = states.iter().zip(1..);
            combined(accounts.map(|(state, id)| account(id, *state)).collect())
        };
        for (accounts, icon, line) in [
            (
                vec![Synchronized, Synchronized],
                TrayIconKind::Idle,
                "Synchronized",
            ),
            (
                vec![Synchronized, Paused],
                TrayIconKind::Idle,
                "Synchronized",
            ),
            (vec![Paused, Paused], TrayIconKind::Paused, "Paused"),
            (
                vec![Paused, Synchronizing],
                TrayIconKind::Synchronizing,
                "Synchronizing…",
            ),
            (
                vec![Synchronized, SignInRequired, Synchronizing],
                TrayIconKind::Problem,
                "Company: Sign-in required",
            ),
            (
                vec![SignInRequired, SyncStatus::Offline, Paused],
                TrayIconKind::Problem,
                "2 accounts need attention",
            ),
        ] {
            assert_eq!(states(&accounts), (icon, line.to_owned()), "{accounts:?}");
        }
        assert_eq!(combined(Vec::new()).0, TrayIconKind::Idle);
    }

    #[test]
    fn an_account_that_is_signed_out_or_cannot_be_opened_is_a_problem() {
        for (state, line) in [
            (AccountState::SignedOut, "Company: Sign-in required"),
            (
                AccountState::Unavailable,
                "Company: The data of this account cannot be opened",
            ),
        ] {
            let broken = TrayAccount {
                state,
                ..account(2, SyncStatus::Synchronized)
            };
            assert_eq!(
                combined(vec![account(1, SyncStatus::Synchronizing), broken.clone()]),
                (TrayIconKind::Problem, line.to_owned())
            );
            assert!(!view(&of(vec![broken]), Locale::En).toggle_enabled);
        }
    }

    #[test]
    fn failures_count_only_while_nothing_runs() {
        let icon = |status| view(&with_failures(3, status), Locale::En).icon;
        assert_eq!(icon(SyncStatus::Synchronized), TrayIconKind::Problem);
        assert_eq!(icon(SyncStatus::Synchronizing), TrayIconKind::Synchronizing);
        assert_eq!(icon(SyncStatus::Paused), TrayIconKind::Paused);
    }

    #[test]
    fn status_lines_in_english_and_german() {
        for (input, en, de) in [
            (
                input(SyncStatus::Synchronized),
                "Synchronized",
                "Synchronisiert",
            ),
            (
                input(SyncStatus::Synchronizing),
                "Synchronizing…",
                "Synchronisiere …",
            ),
            (input(SyncStatus::Paused), "Paused", "Pausiert"),
            (
                input(SyncStatus::Offline),
                "Private: Offline",
                "Private: Offline",
            ),
            (
                input(SyncStatus::HttpRefused),
                "Private: Not in your home network or VPN",
                "Private: Nicht in deinem Heimnetz oder VPN",
            ),
            (
                input(SyncStatus::ProxyRefused),
                "Private: Proxy refuses access",
                "Private: Proxy verweigert den Zugriff",
            ),
            (
                input(SyncStatus::ClientCertificateMissing),
                "Private: Client certificate required",
                "Private: Client-Zertifikat erforderlich",
            ),
            (
                input(SyncStatus::ClientCertificateRefused),
                "Private: Client certificate refused",
                "Private: Client-Zertifikat abgelehnt",
            ),
            (
                input(SyncStatus::ClientCertificateExpired),
                "Private: Client certificate expired",
                "Private: Client-Zertifikat abgelaufen",
            ),
            (
                input(SyncStatus::SignInRequired),
                "Private: Sign-in required",
                "Private: Anmeldung erforderlich",
            ),
            (
                input(SyncStatus::CompanionMode),
                "Private: Sign in to Paperless-ngx",
                "Private: Bei Paperless-ngx anmelden",
            ),
            (
                with_failures(1, SyncStatus::Synchronized),
                "Private: 1 file could not be synchronized",
                "Private: 1 Datei konnte nicht synchronisiert werden",
            ),
            (
                with_failures(12, SyncStatus::Synchronized),
                "Private: 12 files could not be synchronized",
                "Private: 12 Dateien konnten nicht synchronisiert werden",
            ),
            (
                of(vec![
                    account(1, SyncStatus::Offline),
                    account(2, SyncStatus::Offline),
                ]),
                "2 accounts need attention",
                "Probleme bei 2 Konten",
            ),
        ] {
            assert_eq!(view(&input, Locale::En).status_line, en);
            assert_eq!(view(&input, Locale::De).status_line, de);
        }
    }

    #[test]
    fn progress_is_added_up_and_counts_the_file_being_worked_on() {
        let line = |progress: &[Option<(u64, u64)>]| {
            let running = progress.iter().zip(1..).map(|(progress, id)| TrayAccount {
                progress: *progress,
                ..account(id, SyncStatus::Synchronizing)
            });
            combined(running.collect()).1
        };
        assert_eq!(line(&[Some((2, 10))]), "Synchronizing 3 of 10");
        assert_eq!(
            line(&[Some((2, 10)), Some((5, 20))]),
            "Synchronizing 8 of 30"
        );
        assert_eq!(line(&[Some((2, 10)), None]), "Synchronizing 3 of 10");
        assert_eq!(line(&[Some((10, 10))]), "Synchronizing 10 of 10");
        assert_eq!(line(&[Some((0, 0))]), "Synchronizing…");
    }

    #[test]
    fn the_last_progress_of_a_paused_account_is_not_added_up() {
        let mut paused = account(1, SyncStatus::Synchronizing);
        paused.set_progress(2, 10);
        paused.set_status(SyncStatus::Paused);
        // Its running upload finishes after the pause.
        paused.set_progress(3, 3);
        let mut running = account(2, SyncStatus::Synchronizing);
        running.set_progress(2, 10);
        assert_eq!(combined(vec![paused, running]).1, "Synchronizing 3 of 10");
    }

    #[test]
    fn every_language_has_texts_that_fit_the_tooltip() {
        for locale in LOCALES {
            let texts = texts(locale);
            for (text, placeholders) in [
                (texts.synchronizing_count, vec!["{done}", "{total}"]),
                (texts.failed_other, vec!["{count}"]),
                (texts.problems, vec!["{count}"]),
            ] {
                for placeholder in placeholders {
                    assert!(text.contains(placeholder), "{locale:?}: {text}");
                }
            }
            for text in [texts.synchronized, texts.pause, texts.resume, texts.quit] {
                assert!(!text.is_empty(), "{locale:?}");
            }
            assert!(texts.open.contains(crate::PRODUCT_NAME), "{locale:?}");

            for (state, status, failed) in [
                (AccountState::Unavailable, SyncStatus::Synchronized, 0),
                (AccountState::SignedOut, SyncStatus::Synchronized, 0),
                (AccountState::SignedIn, SyncStatus::Offline, 0),
                (AccountState::SignedIn, SyncStatus::HttpRefused, 0),
                (AccountState::SignedIn, SyncStatus::ProxyRefused, 0),
                (
                    AccountState::SignedIn,
                    SyncStatus::ClientCertificateMissing,
                    0,
                ),
                (
                    AccountState::SignedIn,
                    SyncStatus::ClientCertificateRefused,
                    0,
                ),
                (
                    AccountState::SignedIn,
                    SyncStatus::ClientCertificateExpired,
                    0,
                ),
                (AccountState::SignedIn, SyncStatus::CompanionMode, 0),
                (AccountState::SignedIn, SyncStatus::Synchronized, 1),
                (AccountState::SignedIn, SyncStatus::Synchronized, 99_999),
            ] {
                let account = TrayAccount {
                    name: "x".repeat(300),
                    state,
                    failed,
                    ..account(1, status)
                };
                let tooltip = view(&of(vec![account]), locale).tooltip;
                let length = tooltip.encode_utf16().count();
                assert!(length <= 127, "{locale:?}, {length}: {tooltip}");
            }
        }
    }

    #[test]
    fn a_long_name_fits_the_tooltip_and_an_ampersand_stays_visible() {
        let long = TrayAccount {
            name: "x".repeat(300),
            state: AccountState::Unavailable,
            ..account(1, SyncStatus::Synchronized)
        };
        let tooltip = view(&of(vec![long]), Locale::De).tooltip;
        assert!(tooltip.chars().count() <= 127, "{tooltip}");
        assert!(tooltip.contains("x…: "), "{tooltip}");
        assert_eq!(
            menu_text("Miller & Sons: Offline"),
            "Miller && Sons: Offline"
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

        let another_runs = of(vec![
            account(1, SyncStatus::Paused),
            account(2, SyncStatus::Synchronized),
        ]);
        assert_eq!(
            view(&another_runs, Locale::De).toggle_label,
            "Alle pausieren"
        );
        assert!(!view(&TrayInput::default(), Locale::En).toggle_enabled);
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
