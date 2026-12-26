//! The folders with the app's own data and log are for its user only. The databases and the log name
//! the Instance, the user and their files, and by default Linux lets every user of the computer read
//! new files.
//!
//! Closing the folder covers everything in it, also what SQLite and the log create later and what an
//! earlier version left there. On Windows the user's profile already keeps others out.

use std::path::Path;

/// Creates `folder` if it is missing and closes it to other users. When that fails (some network file
/// systems know no permissions), the app still works, so it is only logged.
pub fn prepare(folder: &Path) {
    if let Err(error) = std::fs::create_dir_all(folder).and_then(|()| close(folder)) {
        log::warn!("cannot close {} to other users: {error}", folder.display());
    }
}

#[cfg(unix)]
fn close(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn close(_folder: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data/app");
        prepare(&folder);
        assert!(folder.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn new_and_existing_folders_are_closed_to_other_users() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (new, existing) = (dir.path().join("new"), dir.path().join("existing"));
        std::fs::create_dir(&existing).unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(existing.join("app.db"), "data").unwrap();
        for folder in [new, existing.clone()] {
            prepare(&folder);
            let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", folder.display());
        }
        assert_eq!(std::fs::read(existing.join("app.db")).unwrap(), b"data");
    }
}
