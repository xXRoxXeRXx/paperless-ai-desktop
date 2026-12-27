//! Whether this copy of the app comes from the Microsoft Store (ADR-0013). Only the operating system
//! knows: the Store package (MSIX) and the installer contain the same program, and a process of the
//! package has a package identity. A program started by a packaged app can inherit the identity of
//! that app, so the package also has to contain this program.
//!
//! Windows lets a packaged app write to files in `AppData` that exist already, and shares the
//! Credential Manager with it. The Store copy therefore has names of its own for both, so it never
//! touches the Accounts of an app installed next to it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Added to the app identifier in the Store package: the data and log folders and the lock for the
/// one running copy are named after the identifier.
const IDENTIFIER_SUFFIX: &str = ".store";

/// The package family name, or `None` when the app does not run from the Store package.
fn family_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(read_family_name).as_deref()
}

#[cfg(windows)]
fn read_family_name() -> Option<String> {
    // Fails with APPMODEL_ERROR_NO_PACKAGE without a package identity.
    let package = windows::ApplicationModel::Package::Current().ok()?;
    let folder = package.InstalledLocation().and_then(|f| f.Path()).ok()?;
    let program = std::env::current_exe().ok()?;
    if !contains_program(Path::new(&folder.to_os_string()), &program) {
        return None;
    }
    let name = package.Id().and_then(|id| id.FamilyName());
    // Still the Store copy when only the name cannot be read.
    Some(name.map(|name| name.to_string()).unwrap_or_default())
}

#[cfg(not(windows))]
fn read_family_name() -> Option<String> {
    None
}

/// Whether `program` is the file of that name in the package installed in `folder`. Compares the
/// resolved paths: a package on another drive is reached through a link.
#[cfg(any(windows, test))]
fn contains_program(folder: &Path, program: &Path) -> bool {
    let Some(name) = program.file_name() else {
        return false;
    };
    match (folder.join(name).canonicalize(), program.canonicalize()) {
        (Ok(packaged), Ok(running)) => packaged == running,
        _ => false,
    }
}

/// Asks Windows to start the app again, in the tray, when it closes it to update the package. The
/// updater, which restarts the installed app, is off in the Store copy.
pub fn restart_after_update() {
    #[cfg(windows)]
    if is_store_package() {
        use windows::core::HSTRING;
        use windows::Win32::System::Recovery::{
            RegisterApplicationRestart, RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT,
        };
        let arguments = HSTRING::from(crate::autostart::HIDDEN_ARGUMENT);
        // Only for an update: after a reboot the startup task decides.
        let flags = RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT;
        // SAFETY: `arguments` is a null-terminated string that outlives the call.
        if let Err(error) = unsafe { RegisterApplicationRestart(&arguments, flags) } {
            log::warn!("restart after an update from the Store: {error}");
        }
    }
}

/// Whether the app runs from the Store package, which the Store updates.
pub fn is_store_package() -> bool {
    family_name().is_some()
}

/// The identifier this copy uses, from the one in `tauri.conf.json`.
pub fn identifier(configured: &str, store: bool) -> String {
    let suffix = if store { IDENTIFIER_SUFFIX } else { "" };
    format!("{configured}{suffix}")
}

/// Where other programs find `folder`, which is inside `local_app_data`. Windows redirects what a
/// packaged app creates there, and only the app itself sees it in the usual place.
pub fn visible_to_others(folder: PathBuf, local_app_data: &Path) -> PathBuf {
    match family_name() {
        Some(family) => {
            let redirected = redirected(&folder, local_app_data, family);
            redirected.filter(|path| path.is_dir()).unwrap_or(folder)
        }
        None => folder,
    }
}

fn redirected(folder: &Path, local_app_data: &Path, family: &str) -> Option<PathBuf> {
    let inside = folder.strip_prefix(local_app_data).ok()?;
    Some(
        local_app_data
            .join("Packages")
            .join(family)
            .join("LocalCache")
            .join("Local")
            .join(inside),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_does_not_run_from_the_store_package() {
        assert!(!is_store_package());
        let folder = PathBuf::from("/local/app/logs");
        assert_eq!(
            visible_to_others(folder.clone(), Path::new("/local")),
            folder
        );
    }

    #[test]
    fn only_the_program_in_the_package_is_the_store_copy() {
        let root = tempfile::tempdir().unwrap();
        let (package, installed) = (root.path().join("package"), root.path().join("installed"));
        for folder in [&package, &installed] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("app.exe"), "same").unwrap();
        }
        assert!(contains_program(&package, &package.join("app.exe")));
        // Inherited from a package that has a program of the same name, or none.
        assert!(!contains_program(&package, &installed.join("app.exe")));
        std::fs::remove_file(package.join("app.exe")).unwrap();
        assert!(!contains_program(&package, &installed.join("app.exe")));
    }

    #[test]
    fn the_store_copy_has_an_identifier_of_its_own() {
        assert_eq!(identifier("io.example.app", false), "io.example.app");
        assert_eq!(identifier("io.example.app", true), "io.example.app.store");
    }

    #[test]
    fn redirected_folders_are_in_the_folder_of_the_package() {
        let local = Path::new("/local");
        assert_eq!(
            redirected(Path::new("/local/app/logs"), local, "App_123"),
            Some(PathBuf::from(
                "/local/Packages/App_123/LocalCache/Local/app/logs"
            ))
        );
        assert_eq!(redirected(Path::new("/other"), local, "App_123"), None);
    }

    /// The parts of the package's manifest that have to agree with the app.
    #[test]
    fn the_manifest_matches_the_app() {
        let manifest = include_str!("../msix/AppxManifest.template.xml");
        for expected in [
            format!("<DisplayName>{}</DisplayName>", crate::PRODUCT_NAME),
            format!("TaskId=\"{}\"", crate::autostart::STARTUP_TASK_ID),
            format!("Name=\"{}\"", crate::single_sign_on::SCHEME),
        ] {
            assert!(manifest.contains(&expected), "{expected}");
        }
    }
}
