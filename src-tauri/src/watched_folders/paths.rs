//! Lexical folder paths for the overlap check between Watched Folders.
//!
//! Ported from Lymic's `media/paths.rs` (`normalize_path_lexical`, `path_is_within_lexical`), but
//! parsed from text instead of `std::path`, so Windows-style and POSIX paths behave the same on
//! every OS (and both are tested everywhere). Windows paths compare without regard to case and
//! accept `\` and `/`; POSIX paths compare exactly.

use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle {
    /// `C:\…`, `\\server\share\…`, also with a `\\?\` prefix.
    Windows,
    /// `/…`
    Posix,
}

/// An absolute folder path with `.` and `..` resolved and no trailing separator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPath {
    style: PathStyle,
    /// `C:` (upper-case letter), `\\server\share` or `/`.
    root: String,
    parts: Vec<String>,
}

/// How a candidate folder relates to an existing Watched Folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlap {
    /// Both name the same folder.
    Same,
    /// The candidate lies inside the existing folder.
    Inside,
    /// The candidate contains the existing folder.
    Contains,
}

impl FolderPath {
    /// Parses an absolute path. Relative paths (and UNC paths without a share) give `None`.
    pub fn parse(path: &str) -> Option<Self> {
        let path = strip_verbatim_prefix(path);
        let path = path.as_ref();
        let bytes = path.as_bytes();

        let (style, root, rest) = if bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || matches!(bytes[2], b'\\' | b'/'))
        {
            let root = format!("{}:", (bytes[0] as char).to_ascii_uppercase());
            (PathStyle::Windows, root, &path[2..])
        } else if let Some(unc) = path.strip_prefix(r"\\") {
            let mut pieces = unc.splitn(3, ['\\', '/']);
            let server = pieces.next().filter(|s| !s.is_empty())?;
            let share = pieces.next().filter(|s| !s.is_empty())?;
            let rest = pieces.next().unwrap_or("");
            (PathStyle::Windows, format!(r"\\{server}\{share}"), rest)
        } else if path.starts_with('/') {
            (PathStyle::Posix, "/".to_owned(), path)
        } else {
            return None;
        };

        let separators: &[char] = match style {
            PathStyle::Windows => &['\\', '/'],
            PathStyle::Posix => &['/'],
        };
        let mut parts: Vec<String> = Vec::new();
        for part in rest.split(separators) {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part.to_owned()),
            }
        }
        Some(FolderPath { style, root, parts })
    }

    pub fn style(&self) -> PathStyle {
        self.style
    }

    /// The path for the file system: its [`Display`](fmt::Display) form, which is also how a
    /// Watched Folder's path is stored.
    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(self.to_string())
    }

    /// How `self` relates to `existing`; `None` when neither contains the other.
    pub fn overlap_with(&self, existing: &FolderPath) -> Option<Overlap> {
        if self.style != existing.style || self.key(&self.root) != self.key(&existing.root) {
            return None;
        }
        let common = self
            .parts
            .iter()
            .zip(&existing.parts)
            .take_while(|(a, b)| self.key(a) == self.key(b))
            .count();
        let candidate_len = self.parts.len();
        let existing_len = existing.parts.len();
        match (common == candidate_len, common == existing_len) {
            (true, true) => Some(Overlap::Same),
            (false, true) => Some(Overlap::Inside),
            (true, false) => Some(Overlap::Contains),
            (false, false) => None,
        }
    }

    /// The path of `self` inside `folder`, `/`-separated with the original spelling (`""` for the
    /// folder itself); `None` when `self` is not inside `folder`.
    pub fn relative_to(&self, folder: &FolderPath) -> Option<String> {
        match self.overlap_with(folder)? {
            Overlap::Same => Some(String::new()),
            Overlap::Inside => Some(self.parts[folder.parts.len()..].join("/")),
            Overlap::Contains => None,
        }
    }

    /// The path of a file split into its directory and its name; `None` for a root.
    pub fn split_last(mut self) -> Option<(FolderPath, String)> {
        let name = self.parts.pop()?;
        Some((self, name))
    }

    fn key(&self, text: &str) -> String {
        match self.style {
            PathStyle::Windows => text.to_lowercase(),
            PathStyle::Posix => text.to_owned(),
        }
    }
}

impl fmt::Display for FolderPath {
    /// Native separators of the path's style: `C:\Scans\2026`, `\\nas\docs\Scans`, `/home/me`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.style {
            PathStyle::Windows => {
                write!(f, "{}", self.root)?;
                if self.parts.is_empty() && !self.root.starts_with(r"\\") {
                    return write!(f, r"\");
                }
                for part in &self.parts {
                    write!(f, r"\{part}")?;
                }
                Ok(())
            }
            PathStyle::Posix => write!(f, "/{}", self.parts.join("/")),
        }
    }
}

/// `\\?\C:\x` -> `C:\x`, `\\?\UNC\server\share` -> `\\server\share` (what `canonicalize` returns
/// on Windows). `\\.\` device paths are treated the same way.
fn strip_verbatim_prefix(path: &str) -> std::borrow::Cow<'_, str> {
    let rest = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\\.\"));
    match rest {
        Some(rest) if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") => {
            format!(r"\\{}", &rest[4..]).into()
        }
        Some(rest) => rest.into(),
        None => path.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(path: &str) -> FolderPath {
        FolderPath::parse(path).unwrap_or_else(|| panic!("{path} parses"))
    }

    fn overlap(candidate: &str, existing: &str) -> Option<Overlap> {
        parse(candidate).overlap_with(&parse(existing))
    }

    #[test]
    fn parses_and_normalises_absolute_paths() {
        let cases = [
            (r"C:\Scans", r"C:\Scans"),
            (r"c:\Scans\", r"C:\Scans"),
            ("C:/Users/me/Documents", r"C:\Users\me\Documents"),
            (r"C:\Users\me/./Scans\..\Docs", r"C:\Users\me\Docs"),
            (r"C:\", r"C:\"),
            ("C:", r"C:\"),
            (r"C:\..\..", r"C:\"),
            (r"\\?\C:\Scans", r"C:\Scans"),
            (r"\\?\UNC\nas\docs\Scans", r"\\nas\docs\Scans"),
            (r"\\nas\docs", r"\\nas\docs"),
            (r"\\nas/docs/Scans/", r"\\nas\docs\Scans"),
            ("/home/me/Scans", "/home/me/Scans"),
            ("/home/me/Scans/", "/home/me/Scans"),
            ("/home//me/./x/../Scans", "/home/me/Scans"),
            ("/", "/"),
            ("/home/me/back\\slash", "/home/me/back\\slash"),
        ];
        for (input, expected) in cases {
            assert_eq!(parse(input).to_string(), expected, "{input}");
        }
    }

    #[test]
    fn a_stored_path_parses_back_to_the_same_text() {
        // Watched Folders are stored in the Display form, so turning a stored path back into a
        // file system path changes nothing.
        for stored in [
            r"C:\Scans\2026",
            r"C:\",
            r"\\nas\docs\Scans",
            "/home/me/Scans",
            "/",
        ] {
            let parsed = parse(stored);
            assert_eq!(parsed.to_string(), stored);
            assert_eq!(parsed.to_path_buf(), std::path::PathBuf::from(stored));
        }
        assert_eq!(parse(r"c:/Scans/").to_string(), r"C:\Scans");
    }

    #[test]
    fn styles() {
        assert_eq!(parse(r"D:\x").style(), PathStyle::Windows);
        assert_eq!(parse(r"\\nas\docs").style(), PathStyle::Windows);
        assert_eq!(parse("/x").style(), PathStyle::Posix);
    }

    #[test]
    fn refuses_relative_and_incomplete_paths() {
        for input in [
            "",
            "Scans",
            "./Scans",
            "..",
            r"Scans\2026",
            "C:Scans",
            r"\\nas",
            r"\\",
        ] {
            assert_eq!(FolderPath::parse(input), None, "{input:?}");
        }
    }

    #[test]
    fn windows_style_overlap() {
        let cases = [
            (r"C:\Scans", r"C:\Scans", Some(Overlap::Same)),
            (r"c:\scans\", r"C:\Scans", Some(Overlap::Same)),
            ("C:/Scans", r"C:\Scans", Some(Overlap::Same)),
            (r"\\?\C:\Scans", r"C:\Scans", Some(Overlap::Same)),
            (r"C:\Scans\2026", r"C:\Scans", Some(Overlap::Inside)),
            (r"C:\SCANS\2026\Jan", r"C:\Scans", Some(Overlap::Inside)),
            (r"C:\", r"C:\Scans", Some(Overlap::Contains)),
            (r"C:\Users", r"C:\Users\me\Scans", Some(Overlap::Contains)),
            (r"C:\Scans-2026", r"C:\Scans", None),
            (r"C:\Scan", r"C:\Scans", None),
            (r"C:\Other", r"C:\Scans", None),
            (r"D:\Scans", r"C:\Scans", None),
            (r"\\nas\docs\Scans", r"\\NAS\Docs", Some(Overlap::Inside)),
            (r"\\nas\docs", r"\\nas\docs\Scans", Some(Overlap::Contains)),
            (r"\\nas\other", r"\\nas\docs", None),
            (r"\\?\UNC\nas\docs", r"\\nas\docs", Some(Overlap::Same)),
        ];
        for (candidate, existing, expected) in cases {
            assert_eq!(
                overlap(candidate, existing),
                expected,
                "{candidate} vs {existing}"
            );
        }
    }

    #[test]
    fn posix_overlap() {
        let cases = [
            ("/home/me/Scans", "/home/me/Scans", Some(Overlap::Same)),
            ("/home/me/Scans/", "/home/me/Scans", Some(Overlap::Same)),
            (
                "/home/me/Scans/2026",
                "/home/me/Scans",
                Some(Overlap::Inside),
            ),
            ("/home/me", "/home/me/Scans", Some(Overlap::Contains)),
            ("/", "/home/me/Scans", Some(Overlap::Contains)),
            ("/home/me/Scans-2026", "/home/me/Scans", None),
            ("/home/me/scans", "/home/me/Scans", None),
            ("/home/me/Scans/../Docs", "/home/me/Scans", None),
            ("/media/usb/Scans", "/home/me/Scans", None),
        ];
        for (candidate, existing, expected) in cases {
            assert_eq!(
                overlap(candidate, existing),
                expected,
                "{candidate} vs {existing}"
            );
        }
    }

    #[test]
    fn relative_paths_inside_a_folder() {
        let cases = [
            (
                r"C:\Scans\2026\Jan\a.pdf",
                r"C:\Scans",
                Some("2026/Jan/a.pdf"),
            ),
            (r"c:\scans\Tmp\b.PDF", r"C:\Scans", Some("Tmp/b.PDF")),
            ("C:/Scans/x.pdf", r"C:\Scans", Some("x.pdf")),
            (r"C:\Scans", r"C:\Scans", Some("")),
            (r"C:\Other\x.pdf", r"C:\Scans", None),
            (r"C:\", r"C:\Scans", None),
            (
                "/home/me/Scans/tmp/a.pdf",
                "/home/me/Scans",
                Some("tmp/a.pdf"),
            ),
            ("/home/me/scans/a.pdf", "/home/me/Scans", None),
        ];
        for (file, folder, expected) in cases {
            assert_eq!(
                parse(file).relative_to(&parse(folder)).as_deref(),
                expected,
                "{file} in {folder}"
            );
        }
    }

    #[test]
    fn different_styles_never_overlap() {
        assert_eq!(overlap("/C/Scans", r"C:\Scans"), None);
        assert_eq!(overlap(r"C:\", "/"), None);
    }
}
