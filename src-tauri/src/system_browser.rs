//! The browser of the system, and this app as the handler of the URL scheme it returns to
//! ([`crate::single_sign_on`]).
//!
//! The installers register [`SCHEME`]: the bundler reads `plugins.deep-link` in `tauri.conf.json`. What
//! is here is for a copy no installer registered, such as an AppImage. `tauri-plugin-deep-link` would do
//! that, too, but it panics at start when an argument is not Unicode (a file sent from the file
//! manager), and starts its tools with the libraries of the AppImage.

use crate::single_sign_on::SystemBrowser;
#[cfg(any(windows, target_os = "linux"))]
use crate::single_sign_on::SCHEME;

pub struct DefaultBrowser(pub tauri::AppHandle);

impl SystemBrowser for DefaultBrowser {
    fn prepare_return(&self) -> Result<(), String> {
        // The manifest of the Store package registers it, and what the app writes to the registry there
        // is not visible to Windows.
        #[cfg(windows)]
        if crate::store_package::is_store_package() {
            return Ok(());
        }
        #[cfg(windows)]
        return windows::register().map_err(|error| error.to_string());
        #[cfg(target_os = "linux")]
        return linux::register(&self.0);
        // macOS knows the scheme from the app bundle.
        #[cfg(not(any(windows, target_os = "linux")))]
        Ok(())
    }

    fn open(&self, url: &str) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let Some(app_dir) = tauri::Manager::env(&self.0).appdir {
            return linux::open_from_app_image(url, &app_dir);
        }
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|error| error.to_string())
    }
}

#[cfg(windows)]
mod windows {
    use super::SCHEME;
    use windows_registry::{CLASSES_ROOT, CURRENT_USER};

    /// The same entries as the installer's. Another copy of the app may have replaced them.
    pub fn register() -> Result<(), Box<dyn std::error::Error>> {
        let exe = std::env::current_exe()?;
        let command = format!("\"{}\" \"%1\"", exe.display());
        let registered = CLASSES_ROOT
            .open(format!("{SCHEME}\\shell\\open\\command"))
            .and_then(|key| key.get_string(""));
        if registered.is_ok_and(|registered| registered == command) {
            return Ok(());
        }
        let base = format!("Software\\Classes\\{SCHEME}");
        let scheme = CURRENT_USER.create(&base)?;
        scheme.set_string("", format!("URL:{}", crate::PRODUCT_NAME))?;
        scheme.set_string("URL Protocol", "")?;
        CURRENT_USER
            .create(format!("{base}\\DefaultIcon"))?
            .set_string("", format!("{},0", exe.display()))?;
        CURRENT_USER
            .create(format!("{base}\\shell\\open\\command"))?
            .set_string("", command)?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{desktop_entry, without_app_dir, SCHEME};
    use std::ffi::OsStr;
    use std::process::Command;
    use tauri::Manager;

    const ENTRY: &str = "paperless-ai-desktop-handler.desktop";

    /// Makes an AppImage the handler. The .deb and .rpm bring their own entry, but one that an
    /// AppImage wrote earlier goes before it and would start that AppImage: it is written again, too.
    pub fn register(app: &tauri::AppHandle) -> Result<(), String> {
        let env = app.env();
        let directory = app
            .path()
            .data_dir()
            .map_err(|error| error.to_string())?
            .join("applications");
        let entry = directory.join(ENTRY);
        let program = match &env.appimage {
            Some(app_image) => app_image.into(),
            None if !entry.exists() => return Ok(()),
            None => std::env::current_exe().map_err(|error| error.to_string())?,
        };
        let program = program.to_str().ok_or("the path is not Unicode")?;
        let content = desktop_entry(program)?;
        std::fs::create_dir_all(&directory)
            .and_then(|()| std::fs::write(&entry, content))
            .map_err(|error| error.to_string())?;

        let app_dir = env.appdir.as_deref();
        // Only a cache, and not installed everywhere.
        let _ = command("update-desktop-database", app_dir)
            .arg(&directory)
            .status();
        let status = command("xdg-mime", app_dir)
            .args(["default", ENTRY, &format!("x-scheme-handler/{SCHEME}")])
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("xdg-mime: {status}"))
        }
    }

    /// As the opener plugin does it, but with the environment of [`command`].
    pub fn open_from_app_image(url: &str, app_dir: &OsStr) -> Result<(), String> {
        let mut child = command("xdg-open", Some(app_dir))
            .arg(url)
            .spawn()
            .map_err(|error| error.to_string())?;
        // It may run as long as the browser does.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// A program of the system. An AppImage points variables such as `LD_LIBRARY_PATH` to the
    /// libraries it brings, with which such a program may not start, so it gets them without those
    /// entries.
    fn command(program: &str, app_dir: Option<&OsStr>) -> Command {
        let mut command = Command::new(program);
        let Some(app_dir) = app_dir.and_then(OsStr::to_str) else {
            return command;
        };
        for (name, value) in std::env::vars_os() {
            match value.to_str().and_then(|v| without_app_dir(v, app_dir)) {
                Some(kept) if kept.is_empty() => command.env_remove(name),
                Some(kept) => command.env(name, kept),
                None => continue,
            };
        }
        command
    }
}

/// The desktop entry that makes `program` the handler of [`SCHEME`] without a place in the menu.
/// Refuses a path with a control character: a line break would end the line and start a key of its own.
#[cfg(any(target_os = "linux", all(test, windows)))]
fn desktop_entry(program: &str) -> Result<String, String> {
    if program.chars().any(char::is_control) {
        return Err("the path has a control character".to_owned());
    }
    let plain = |c: char| c.is_alphanumeric() || "/._-+@:,".contains(c);
    // In quotes only when it has to be: xdg-open without a desktop environment does not know them.
    let program = if program.chars().all(plain) {
        program.to_owned()
    } else {
        let mut quoted = String::new();
        for c in program.chars() {
            match c {
                // Once for the quotes, once for the file.
                '\\' => quoted.push_str("\\\\\\\\"),
                '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        format!("\"{quoted}\"")
    };
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={program} %u\nTerminal=false\n\
         MimeType=x-scheme-handler/{SCHEME};\nNoDisplay=true\n",
        crate::PRODUCT_NAME
    ))
}

/// The entries of `value`, separated by colons, that are not inside `app_dir`; `None` when all stay.
#[cfg(any(target_os = "linux", test))]
fn without_app_dir(value: &str, app_dir: &str) -> Option<String> {
    let inside = |entry: &&str| std::path::Path::new(entry).starts_with(app_dir);
    if app_dir.is_empty() || !value.split(':').any(|entry| inside(&entry)) {
        return None;
    }
    let kept = value.split(':').filter(|entry| !inside(entry));
    // An empty entry of `LD_LIBRARY_PATH` would mean the current directory.
    Some(
        kept.filter(|entry| !entry.is_empty())
            .collect::<Vec<_>>()
            .join(":"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_of_the_system_get_no_libraries_of_the_app_image() {
        let kept = |value| without_app_dir(value, "/tmp/.mount_app");
        assert_eq!(
            kept("/tmp/.mount_app/usr/lib:/tmp/.mount_app/lib:").as_deref(),
            Some("")
        );
        assert_eq!(
            kept("/tmp/.mount_app/usr/share:/usr/share:/var/lib").as_deref(),
            Some("/usr/share:/var/lib")
        );
        assert_eq!(kept("/usr/share::/tmp/.mount_apple"), None);
        assert_eq!(without_app_dir("/usr/lib", ""), None);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn the_desktop_entry_quotes_only_what_needs_it() {
        let exec = |program| {
            let entry = desktop_entry(program).unwrap();
            let line = entry.lines().find_map(|line| line.strip_prefix("Exec="));
            line.unwrap().to_owned()
        };
        assert_eq!(
            exec("/opt/Paperless-AI.Desktop_0.5.0_amd64.AppImage"),
            "/opt/Paperless-AI.Desktop_0.5.0_amd64.AppImage %u"
        );
        assert_eq!(
            exec("/home/ü/My Apps/100%.AppImage"),
            "\"/home/ü/My Apps/100%%.AppImage\" %u"
        );
        assert_eq!(exec("/a $b"), r#""/a \\$b" %u"#);
        assert_eq!(exec(r"/a \b"), r#""/a \\\\b" %u"#);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn a_path_cannot_add_a_line_to_the_desktop_entry() {
        for program in ["/a\nExec=/b", "/a\r/b", "/a\u{1b}/b"] {
            assert!(desktop_entry(program).is_err(), "{program:?}");
        }
    }
}
