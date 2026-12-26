//! The application log: a rotating file in the app's log directory, plus stdout in dev builds.
//!
//! - Windows: `%LOCALAPPDATA%\io.github.xxroxxerxx.paperless-ai-desktop\logs`; macOS:
//!   `~/Library/Logs/io.github.xxroxxerxx.paperless-ai-desktop`; Linux:
//!   `~/.local/share/io.github.xxroxxerxx.paperless-ai-desktop/logs`.
//! - The app's own lines are kept from `debug` up (HTTP status from the Instance, watcher events),
//!   and the updater's (update check and install); other crates from `info` up.
//! - Never logged: the API Key, passwords, two-factor codes and tickets, file contents (US-010).
//!   Paths, Document ids, HTTP methods, paths and statuses are fine.
//! - Work for one Account runs in [`for_account`], and each of its lines starts with
//!   `Account <id>: `. A message logged there does not name the Account itself. A task spawned from
//!   such work starts without the Account: spawn it with [`in_same_account`].

use log::LevelFilter;
use std::future::Future;
use tauri::plugin::TauriPlugin;
use tauri::Runtime;
use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};

/// The log file's name, without its `.log` extension.
const LOG_FILE_NAME: &str = "paperless-ai-desktop";

/// A log file is rotated at this size.
const MAX_FILE_SIZE: u128 = 5 * 1024 * 1024;

/// Rotated log files kept besides the current one.
const KEPT_FILES: usize = 5;

/// The `log` target of this crate's own lines.
const OWN_TARGET: &str = "paperless_ai_desktop_lib";

/// The `log` target of the updater plugin, whose update checks log at `debug`.
const UPDATER_TARGET: &str = "tauri_plugin_updater";

/// The level of the targets whose debug lines are kept, and of every other target.
const DEBUG_LEVEL: LevelFilter = LevelFilter::Debug;
const OTHER_LEVEL: LevelFilter = LevelFilter::Info;

/// Whether a line of `target` at `level` goes into the log, as [`plugin`] filters.
#[cfg(test)]
fn kept(target: &str, level: log::Level) -> bool {
    let limit = if [OWN_TARGET, UPDATER_TARGET]
        .iter()
        .any(|kept| target.starts_with(kept))
    {
        DEBUG_LEVEL
    } else {
        OTHER_LEVEL
    };
    level <= limit
}

tokio::task_local! {
    /// The id of the Account the current task works for.
    static ACCOUNT: i64;
}

/// Runs `work` for the Account `id`: its log lines name the Account.
pub async fn for_account<F: Future>(id: i64, work: F) -> F::Output {
    ACCOUNT.scope(id, work).await
}

/// `work` for a new task that belongs to the Account of the current one, if there is any.
pub fn in_same_account<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let account = ACCOUNT.try_with(|id| *id).ok();
    async move {
        match account {
            Some(id) => for_account(id, work).await,
            None => work.await,
        }
    }
}

/// What a log line starts its message with: the Account the current task works for.
fn account_prefix() -> String {
    ACCOUNT
        .try_with(|id| format!("Account {id}: "))
        .unwrap_or_default()
}

/// The log plugin as the app registers it.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    let mut targets = vec![Target::new(TargetKind::LogDir {
        file_name: Some(LOG_FILE_NAME.to_owned()),
    })];
    if cfg!(debug_assertions) {
        targets.push(Target::new(TargetKind::Stdout));
    }
    tauri_plugin_log::Builder::new()
        .clear_targets()
        .targets(targets)
        .level(OTHER_LEVEL)
        .level_for(OWN_TARGET, DEBUG_LEVEL)
        .level_for(UPDATER_TARGET, DEBUG_LEVEL)
        .max_file_size(MAX_FILE_SIZE)
        .rotation_strategy(RotationStrategy::KeepSome(KEPT_FILES))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        // After the time zone, which sets a format of its own: the same one without the Account.
        .format(|out, message, record| {
            let now = TimezoneStrategy::UseLocal.get_now();
            out.finish(format_args!(
                "[{}-{:02}-{:02}][{:02}:{:02}:{:02}][{}][{}] {}{message}",
                now.year(),
                u8::from(now.month()),
                now.day(),
                now.hour(),
                now.minute(),
                now.second(),
                record.level(),
                record.target(),
                account_prefix(),
            ))
        })
        .build()
}

/// A logger for tests that keeps every line in memory. The `log` facade has one logger per
/// process, so lines of tests running at the same time end up together: assert on values unique
/// to the test.
#[cfg(test)]
pub mod capture {
    use std::sync::{Mutex, Once};

    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static INSTALL: Once = Once::new();

    struct Capture;

    impl log::Log for Capture {
        /// The same levels as [`super::plugin`] keeps.
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            super::kept(metadata.target(), metadata.level())
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let line = format!(
                "{} {} {}{}",
                record.level(),
                record.target(),
                super::account_prefix(),
                record.args()
            );
            lock().push(line);
        }

        fn flush(&self) {}
    }

    fn lock() -> std::sync::MutexGuard<'static, Vec<String>> {
        LINES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Starts keeping log lines (once per test process).
    pub fn install() {
        INSTALL.call_once(|| {
            log::set_logger(&Capture).expect("no other logger in tests");
            log::set_max_level(log::LevelFilter::Trace);
        });
    }

    /// Every line logged so far in this process.
    pub fn lines() -> Vec<String> {
        lock().clone()
    }

    /// The lines logged so far that contain `needle`.
    pub fn lines_with(needle: &str) -> Vec<String> {
        lock()
            .iter()
            .filter(|line| line.contains(needle))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::capture;
    use crate::account::{self, Credentials, SignInOutcome};
    use crate::instance::{
        ConnectionSettings, HttpInstanceClient, PaperlessAiClient, ProxyHeader, UploadStatus,
    };
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const API_KEY: &str = "pai_leakcheck_7f3e9a41";
    const PASSWORD: &str = "hunter2-leakcheck";
    const TICKET: &str = "ticket-leakcheck-51c2";
    const CODE: &str = "804215";
    const PROXY_SECRET: &str = "proxy-leakcheck-c07d";

    fn with_proxy_header(address: String) -> ConnectionSettings {
        let mut connection = ConnectionSettings::new(address);
        connection.secrets.proxy_headers = vec![ProxyHeader {
            name: "X-Proxy-Auth".into(),
            value: PROXY_SECRET.into(),
        }];
        connection
    }

    fn token() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "token": API_KEY, "keyId": 12, "scopes": ["read", "write", "upload"],
            "user": { "id": 3, "username": "anna", "displayName": null, "role": "member", "avatarUrl": null }
        }))
    }

    async fn server(token_answer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/token"))
            .respond_with(token_answer)
            .mount(&server)
            .await;
        server
    }

    #[test]
    fn the_app_and_the_updater_keep_debug_lines_and_others_info() {
        use log::Level;
        assert!(super::kept("paperless_ai_desktop_lib::sync", Level::Debug));
        assert!(super::kept("tauri_plugin_updater::updater", Level::Debug));
        assert!(!super::kept("paperless_ai_desktop_lib", Level::Trace));
        assert!(!super::kept("sqlx::query", Level::Debug));
        assert!(!super::kept("reqwest::connect", Level::Debug));
        assert!(super::kept("reqwest::connect", Level::Info));
    }

    #[tokio::test]
    async fn only_lines_of_work_for_an_account_name_it() {
        capture::install();
        super::for_account(41, async {
            log::info!("prefix-check direct");
            tokio::spawn(super::in_same_account(async {
                log::info!("prefix-check spawned");
            }))
            .await
            .unwrap();
        })
        .await;
        super::in_same_account(async { log::info!("prefix-check outside") }).await;

        let target = module_path!();
        assert_eq!(
            capture::lines_with("prefix-check"),
            [
                format!("INFO {target} Account 41: prefix-check direct"),
                format!("INFO {target} Account 41: prefix-check spawned"),
                format!("INFO {target} prefix-check outside"),
            ]
        );
    }

    /// The sign-in steps and an upload through the real HTTP client, as the app runs them. The
    /// upload is sent directly: the queue runner is tested against `FakeInstance` only.
    #[tokio::test]
    async fn a_sign_in_and_an_upload_never_log_a_secret() {
        capture::install();
        // Password step, answered with a two-factor ticket.
        let two_factor = server(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "twoFactor": true, "ticket": TICKET })),
        )
        .await;
        let connection = with_proxy_header(two_factor.uri());
        let client = HttpInstanceClient::new(&connection, None).unwrap();
        let password = Credentials::Password {
            username: "anna",
            password: PASSWORD,
        };
        let outcome = account::sign_in(&client, &connection, "pc", password).await;
        assert!(
            matches!(outcome, Err(SignInOutcome::TwoFactor { .. })),
            "{outcome:?}"
        );

        // Code step, answered with the API Key.
        let instance = server(token()).await;
        let url = instance.uri();
        let connection = with_proxy_header(url.clone());
        let client = HttpInstanceClient::new(&connection, None).unwrap();
        let code = Credentials::Ticket {
            ticket: TICKET,
            code: CODE,
        };
        let outcome = account::sign_in(&client, &connection, "pc", code).await;
        assert!(outcome.is_ok(), "{outcome:?}");
        // As a careless line would log the settings and the Account.
        log::debug!("secret-check {connection:?} {outcome:?}");
        assert_eq!(client.api_key().as_deref(), Some(API_KEY));

        // A pasted API Key the Instance refuses, with a message.
        Mock::given(method("GET"))
            .and(path("/api/documents/ids"))
            .respond_with(
                ResponseTemplate::new(403).set_body_json(json!({ "error": "Account disabled" })),
            )
            .mount(&instance)
            .await;
        let pasted = HttpInstanceClient::new(&connection, Some(API_KEY.to_owned())).unwrap();
        let outcome = account::sign_in_with_api_key(&pasted, &connection, API_KEY).await;
        assert!(
            matches!(outcome, Err(SignInOutcome::Failed { .. })),
            "{outcome:?}"
        );

        // An upload with the issued key.
        Mock::given(method("POST"))
            .and(path("/api/documents/upload"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "results": [{ "filename": "leak.pdf", "status": "stored", "documentId": 77, "documentIds": [77] }]
            })))
            .mount(&instance)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("leak.pdf");
        std::fs::write(&file, b"%PDF leak check").unwrap();
        let uploaded = client
            .upload_document(&file, "leak.pdf", "sha-leak", None)
            .await
            .unwrap();
        assert_eq!(uploaded.status, UploadStatus::Stored);

        // Paperless-ngx: the password alone, then with the code, which answers the API Token.
        let ngx = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/token/"))
            .and(body_partial_json(json!({ "code": CODE })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "token": API_KEY })))
            .mount(&ngx)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/token/"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(json!({ "non_field_errors": ["MFA code is required"] })),
            )
            .mount(&ngx)
            .await;
        let ngx_url = ngx.uri();
        let ngx_connection = with_proxy_header(ngx_url.clone());
        let first = account::fetch_ngx_api_token(&ngx_connection, " anna ", PASSWORD, None).await;
        assert_eq!(first, Err(SignInOutcome::CodeRequired));
        let token =
            account::fetch_ngx_api_token(&ngx_connection, "anna", PASSWORD, Some(CODE)).await;
        assert_eq!(token.as_deref(), Ok(API_KEY));

        // Every step is in the log ...
        let lines = capture::lines();
        for expected in [
            format!("sign-in to {}: two-factor code required", two_factor.uri()),
            format!("signed in to {url} as user 3"),
            format!("sign-in to {url} failed: Forbidden (Account disabled)"),
            "POST /api/documents/upload -> 200".to_owned(),
            format!("sign-in to {ngx_url}: two-factor code required"),
            "POST /api/token/ -> 200".to_owned(),
        ] {
            assert!(
                lines.iter().any(|line| line.contains(&expected)),
                "no line with {expected:?} in {lines:#?}"
            );
        }
        // ... and no secret is.
        for secret in [API_KEY, PASSWORD, TICKET, CODE, PROXY_SECRET] {
            let leaked: Vec<_> = lines.iter().filter(|line| line.contains(secret)).collect();
            assert!(leaked.is_empty(), "{secret} logged: {leaked:#?}");
        }
    }
}
