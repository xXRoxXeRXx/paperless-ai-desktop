//! Which entries of a Watched Folder are Local Files: the one rule the scanner and the watcher
//! both apply.
//!
//! An entry (file or folder) is admitted unless its relative path is excluded (Exclusion Patterns
//! and built-in names, see [`ExclusionMatcher`]) or it carries the hidden attribute (Windows). A
//! folder that is not admitted is not entered, so nothing below it is admitted either. A Local
//! File is an admitted file of a supported type ([`file_types::is_supported`]). Symbolic links and
//! Windows junctions are never followed: what they point to may lie outside the Watched Folder.
//! A Local File may become a link while it waits in Queued Synchronization, so hashing and
//! uploading ask again ([`is_behind_link`]).
//!
//! The scanner walks down from the root and checks each entry on the way ([`Admission::walk_filter`]);
//! the watcher sees single paths and checks the path and every folder above it
//! ([`Admission::is_local_file`]). Both come to the same answer.

use super::exclusions::ExclusionMatcher;
use crate::file_types::{self, FileTypes};
use std::fs::Metadata;
use std::path::Path;

/// The admission rule of one Watched Folder.
pub struct Admission<'a> {
    root: &'a Path,
    matcher: &'a ExclusionMatcher,
    types: FileTypes,
}

impl<'a> Admission<'a> {
    /// The rule for the Watched Folder at `root` with its Exclusion Patterns in `matcher`, for the
    /// file types the Instance takes.
    pub fn new(root: &'a Path, matcher: &'a ExclusionMatcher, types: FileTypes) -> Self {
        Admission {
            root,
            matcher,
            types,
        }
    }

    /// Whether the entry at `relative`, with `metadata` when it could be read, may be yielded or
    /// entered: not excluded and not hidden. Folders above it are not looked at.
    pub fn admits_entry(&self, relative: &str, metadata: Option<&Metadata>) -> bool {
        !self.matcher.is_excluded(relative)
            && !metadata.is_some_and(file_types::has_hidden_attribute)
    }

    /// Whether the entry at `relative` and every folder above it are admitted and none of them is
    /// a link, reading their metadata from disk.
    pub fn admits_path(&self, relative: &str) -> bool {
        if is_behind_link(self.root, relative) {
            return false;
        }
        let mut path = self.root.to_path_buf();
        let mut prefix = String::new();
        relative.split('/').all(|part| {
            path.push(part);
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            self.admits_entry(&prefix, std::fs::symlink_metadata(&path).ok().as_ref())
        })
    }

    /// Whether the file at `relative`, seen on its own (a watcher event), is a Local File.
    pub fn is_local_file(&self, relative: &str) -> bool {
        file_types::is_supported(&self.root.join(relative), self.types)
            && self.admits_path(relative)
    }

    /// The `filter_entry` predicate of a walk that starts at `start`, the folder at
    /// `start_relative` inside the Watched Folder (`""` for the Watched Folder itself). The start
    /// is let through; the caller has admitted it already. Names that are not valid Unicode cannot
    /// be stored and are not admitted.
    pub fn walk_filter<'s>(
        &'s self,
        start: &'s Path,
        start_relative: &'s str,
    ) -> impl FnMut(&walkdir::DirEntry) -> bool + 's {
        move |entry| {
            entry.depth() == 0
                || relative_below(start, start_relative, entry.path()).is_some_and(|relative| {
                    self.admits_entry(&relative, entry.metadata().ok().as_ref())
                })
        }
    }

    /// Whether an entry yielded by a walk filtered with [`Self::walk_filter`] is a Local File: a
    /// file of a supported type (the filter has admitted it and the folders above it).
    pub fn is_walked_local_file(&self, entry: &walkdir::DirEntry) -> bool {
        entry.file_type().is_file() && file_types::is_supported(entry.path(), self.types)
    }
}

/// Whether the entry at `relative` or a folder above it, up to the Watched Folder at `root`, is a
/// symbolic link or a Windows junction. An entry that is not there is no link.
pub fn is_behind_link(root: &Path, relative: &str) -> bool {
    let mut path = root.to_path_buf();
    relative.split('/').any(|part| {
        path.push(part);
        // Not `metadata`, which would describe the target of a link.
        std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink())
    })
}

/// `path` relative to `root`, `/`-separated, as stored in `local_files`. `None` outside `root`
/// or for a name that is not valid Unicode.
pub fn relative_path(root: &Path, path: &Path) -> Option<String> {
    relative_below(root, "", path)
}

/// `path` relative to the Watched Folder, for a `path` inside `start`, the folder at
/// `start_relative`.
fn relative_below(start: &Path, start_relative: &str, path: &Path) -> Option<String> {
    let below = path.strip_prefix(start).ok()?;
    let mut parts: Vec<&str> = Vec::new();
    if !start_relative.is_empty() {
        parts.push(start_relative);
    }
    for component in below.components() {
        parts.push(component.as_os_str().to_str()?);
    }
    Some(parts.join("/"))
}

/// Creates links for tests.
#[cfg(test)]
pub(crate) mod test_links {
    use std::path::Path;

    /// Links the folder `link` to `target`: a junction on Windows (needs no privilege), a symbolic
    /// link elsewhere.
    pub fn link_folder(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// Moves the file or folder at `path` to `outside` and links to it from its old place. Reading
    /// through the link gives the same content, size and mtime. `false` as in [`link_file`].
    pub fn move_behind_link(path: &Path, outside: &Path) -> bool {
        let target = outside.join(path.file_name().unwrap());
        std::fs::rename(path, &target).unwrap();
        if target.is_dir() {
            link_folder(&target, path);
            return true;
        }
        link_file(&target, path)
    }

    /// Links the file `link` to `target`. `false` when Windows does not let this user create
    /// symbolic links (neither elevated nor in Developer Mode).
    pub fn link_file(target: &Path, link: &Path) -> bool {
        #[cfg(windows)]
        {
            const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
            match std::os::windows::fs::symlink_file(target, link) {
                Ok(()) => true,
                Err(error) if error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => false,
                Err(error) => panic!("cannot create a symbolic link: {error}"),
            }
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).unwrap();
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use walkdir::WalkDir;

    const TYPES: FileTypes = FileTypes::PaperlessAi { office: false };

    /// One case of the shared table: the files to write, the ones to hide (Windows), and whether
    /// `file` is a Local File.
    struct Case {
        name: &'static str,
        files: &'static [&'static str],
        hidden: &'static [&'static str],
        file: &'static str,
        admitted: bool,
    }

    fn cases() -> Vec<Case> {
        let mut cases = vec![
            Case {
                name: "supported type",
                files: &["Invoices/scan.pdf"],
                hidden: &[],
                file: "Invoices/scan.pdf",
                admitted: true,
            },
            Case {
                name: "unsupported type",
                files: &["notes.exe"],
                hidden: &[],
                file: "notes.exe",
                admitted: false,
            },
            Case {
                name: "excluded by pattern",
                files: &["scan.draft.pdf"],
                hidden: &[],
                file: "scan.draft.pdf",
                admitted: false,
            },
            Case {
                name: "in an excluded folder",
                files: &["tmp/scan.pdf"],
                hidden: &[],
                file: "tmp/scan.pdf",
                admitted: false,
            },
            Case {
                name: "hidden by a leading dot",
                files: &[".secret.pdf"],
                hidden: &[],
                file: ".secret.pdf",
                admitted: false,
            },
            Case {
                name: "in a folder hidden by a leading dot",
                files: &[".private/scan.pdf"],
                hidden: &[],
                file: ".private/scan.pdf",
                admitted: false,
            },
        ];
        if cfg!(windows) {
            cases.extend([
                Case {
                    name: "file with the hidden attribute",
                    files: &["secret.pdf"],
                    hidden: &["secret.pdf"],
                    file: "secret.pdf",
                    admitted: false,
                },
                Case {
                    name: "file in a folder with the hidden attribute",
                    files: &["Hidden/Deeper/scan.pdf"],
                    hidden: &["Hidden"],
                    file: "Hidden/Deeper/scan.pdf",
                    admitted: false,
                },
            ]);
        }
        cases
    }

    fn hide(path: &Path) {
        let status = std::process::Command::new("attrib")
            .arg("+h")
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// The Local Files a walk from `start` (the folder at `start_relative`) finds.
    fn walk(admission: &Admission<'_>, start: &Path, start_relative: &str) -> Vec<String> {
        let root = admission.root;
        let mut found: Vec<String> = WalkDir::new(start)
            .follow_links(false)
            .into_iter()
            .filter_entry(admission.walk_filter(start, start_relative))
            .flatten()
            .filter(|entry| admission.is_walked_local_file(entry))
            .filter_map(|entry| relative_path(root, entry.path()))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn the_scanner_and_the_watcher_admit_the_same_local_files() {
        let matcher = ExclusionMatcher::new(&["*.draft.pdf".to_owned(), "tmp".to_owned()]);
        for case in cases() {
            let dir = tempfile::tempdir().unwrap();
            for file in case.files {
                let path = dir.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"x").unwrap();
            }
            for hidden in case.hidden {
                hide(&dir.path().join(hidden));
            }
            let admission = Admission::new(dir.path(), &matcher, TYPES);

            // The watcher: the path of an event.
            assert_eq!(
                admission.is_local_file(case.file),
                case.admitted,
                "watcher: {}",
                case.name
            );
            // The scanner: a walk down from the Watched Folder.
            let expected: Vec<String> = if case.admitted {
                vec![case.file.to_owned()]
            } else {
                Vec::new()
            };
            assert_eq!(
                walk(&admission, dir.path(), ""),
                expected,
                "scanner: {}",
                case.name
            );
        }
    }

    #[test]
    fn neither_the_scanner_nor_the_watcher_admits_what_a_link_points_to() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(outside.path().join("Deeper")).unwrap();
        for file in ["secret.pdf", "Deeper/secret.pdf"] {
            std::fs::write(outside.path().join(file), b"x").unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("scan.pdf"), b"x").unwrap();
        test_links::link_folder(outside.path(), &dir.path().join("Linked"));
        test_links::link_file(
            &outside.path().join("secret.pdf"),
            &dir.path().join("linked.pdf"),
        );
        let matcher = ExclusionMatcher::new(&[]);
        let admission = Admission::new(dir.path(), &matcher, TYPES);

        assert!(admission.is_local_file("scan.pdf"));
        assert!(!admission.admits_path("Linked"));
        let mut linked = vec!["Linked/secret.pdf", "Linked/Deeper/secret.pdf"];
        if dir.path().join("linked.pdf").exists() {
            linked.push("linked.pdf");
        }
        for file in linked {
            assert!(dir.path().join(file).is_file(), "{file} is reachable");
            assert!(!admission.is_local_file(file), "watcher: {file}");
        }
        assert_eq!(walk(&admission, dir.path(), ""), vec!["scan.pdf"]);
    }

    #[test]
    fn a_walk_from_a_folder_inside_uses_paths_relative_to_the_watched_folder() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["Inbox/a.pdf", "Inbox/Old/b.pdf", "Inbox/Archive/c.pdf"] {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
        }
        // Matches only with the Watched Folder's relative path, not the walk's own.
        let matcher = ExclusionMatcher::new(&["Inbox/Archive".to_owned()]);
        let admission = Admission::new(dir.path(), &matcher, TYPES);

        assert_eq!(
            walk(&admission, &dir.path().join("Inbox"), "Inbox"),
            vec!["Inbox/Old/b.pdf", "Inbox/a.pdf"]
        );
    }

    #[test]
    fn relative_paths_are_slash_separated() {
        let root = Path::new("base");
        assert_eq!(
            relative_path(root, &root.join("a").join("b.pdf")).as_deref(),
            Some("a/b.pdf")
        );
        assert_eq!(relative_path(root, root).as_deref(), Some(""));
        assert_eq!(relative_path(root, Path::new("elsewhere/b.pdf")), None);
    }
}
