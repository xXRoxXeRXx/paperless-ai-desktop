//! Exclusion Patterns: glob patterns that keep sub-folders or files of a Watched Folder out of
//! Synchronization (ported from Lymic's `media/admission.rs`, matched with `globset`).
//!
//! Patterns are matched against the path relative to the Watched Folder, `/`-separated and
//! without regard to case:
//! - a pattern without `/` matches any file or folder name: `*.draft.pdf`, `tmp`;
//! - a pattern with `/` matches the relative path of a file or of a folder above it:
//!   `**/tmp/**`, `Archive/2020`, `Private/*.pdf`.
//!
//! A path below an excluded folder is excluded too. Built-in names (hidden and temporary files,
//! see [`file_types::is_excluded_name`]) are always excluded.

use crate::file_types;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Serialize;

/// Why Exclusion Patterns could not be set. Serialized as `{kind, pattern?, message?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ExclusionError {
    /// Starts at the file system root or a drive (`/x`, `C:\x`), or climbs up with `..`.
    #[error("exclusion pattern '{pattern}' must be relative to the watched folder")]
    NotRelative { pattern: String },
    /// `!` negation is not supported: a pattern can only exclude.
    #[error("exclusion pattern '{pattern}' cannot start with '!'")]
    Negation { pattern: String },
    #[error("exclusion pattern '{pattern}' is not a valid glob: {message}")]
    InvalidGlob { pattern: String, message: String },
    #[error("the watched folder does not exist")]
    FolderNotFound,
    #[error("database error: {message}")]
    Database { message: String },
}

impl From<sqlx::Error> for ExclusionError {
    fn from(error: sqlx::Error) -> Self {
        ExclusionError::Database {
            message: error.to_string(),
        }
    }
}

/// Cleans a list typed by the user: trims, turns `\` into `/`, drops empty entries, a leading
/// `./` and trailing `/`, and repeated patterns (ignoring case). Refuses what cannot be matched.
pub fn normalize_patterns(patterns: Vec<String>) -> Result<Vec<String>, ExclusionError> {
    let mut normalized: Vec<String> = Vec::new();
    for raw in patterns {
        let mut pattern = raw.trim().replace('\\', "/");
        while let Some(rest) = pattern.strip_prefix("./") {
            pattern = rest.to_owned();
        }
        let pattern = pattern.trim_end_matches('/').to_owned();
        if pattern.is_empty() {
            continue;
        }
        let bytes = pattern.as_bytes();
        let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if pattern.starts_with('/') || has_drive || pattern.split('/').any(|part| part == "..") {
            return Err(ExclusionError::NotRelative { pattern });
        }
        if pattern.starts_with('!') {
            return Err(ExclusionError::Negation { pattern });
        }
        compile(&pattern)?;
        if !normalized
            .iter()
            .any(|existing| existing.to_lowercase() == pattern.to_lowercase())
        {
            normalized.push(pattern);
        }
    }
    Ok(normalized)
}

fn compile(pattern: &str) -> Result<globset::Glob, ExclusionError> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .case_insensitive(true)
        .backslash_escape(false)
        .build()
        .map_err(|error| ExclusionError::InvalidGlob {
            pattern: pattern.to_owned(),
            message: error.kind().to_string(),
        })
}

/// The compiled Exclusion Patterns of one Watched Folder.
#[derive(Debug, Clone)]
pub struct ExclusionMatcher {
    /// Patterns without `/`, matched against each name in the path.
    names: GlobSet,
    /// Patterns with `/`, matched against the path and each folder above it.
    paths: GlobSet,
}

impl ExclusionMatcher {
    /// Compiles patterns as [`normalize_patterns`] returns them; stored patterns that no longer
    /// compile are skipped, so a bad row never stops Synchronization.
    pub fn new(patterns: &[String]) -> Self {
        let mut names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        for pattern in patterns {
            let Ok(glob) = compile(pattern) else {
                continue;
            };
            if pattern.contains('/') {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }
        ExclusionMatcher {
            names: names.build().unwrap_or_else(|_| GlobSet::empty()),
            paths: paths.build().unwrap_or_else(|_| GlobSet::empty()),
        }
    }

    /// Whether a Local File (or folder) at `relative_path` inside the Watched Folder is excluded.
    /// `relative_path` uses `/` as separator, as stored in `local_files`.
    pub fn is_excluded(&self, relative_path: &str) -> bool {
        let parts: Vec<&str> = relative_path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        (0..parts.len()).any(|index| {
            let name = parts[index];
            file_types::is_excluded_name(name)
                || self.names.is_match(name)
                || self.paths.is_match(parts[..=index].join("/"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watched_folders::paths::FolderPath;

    fn matcher(patterns: &[&str]) -> ExclusionMatcher {
        let patterns = normalize_patterns(patterns.iter().map(|p| p.to_string()).collect())
            .expect("valid patterns");
        ExclusionMatcher::new(&patterns)
    }

    #[test]
    fn matches_relative_paths() {
        let m = matcher(&["**/tmp/**", "*.draft.pdf", "Archive/2020", "Private/*.pdf"]);
        let cases = [
            ("tmp/a.pdf", true),
            ("2026/tmp/a.pdf", true),
            ("2026/TMP/deep/a.pdf", true),
            ("2026/tmpfiles/a.pdf", false),
            ("letter.draft.pdf", true),
            ("2026/Jan/Letter.DRAFT.PDF", true),
            ("letter.pdf", false),
            ("draft.pdf", false),
            ("Archive/2020/x.pdf", true),
            ("archive/2020/sub/x.pdf", true),
            ("Archive/2021/x.pdf", false),
            ("Old/Archive/2020/x.pdf", false),
            ("Private/a.pdf", true),
            ("Private/sub/a.pdf", false),
            ("Private/a.png", false),
        ];
        for (path, expected) in cases {
            assert_eq!(m.is_excluded(path), expected, "{path}");
        }
    }

    #[test]
    fn a_name_pattern_excludes_folders_of_that_name_anywhere() {
        let m = matcher(&["tmp", "Scan ?.pdf"]);
        assert!(m.is_excluded("tmp/a.pdf"));
        assert!(m.is_excluded("2026/tmp/a.pdf"));
        assert!(!m.is_excluded("2026/tmp2/a.pdf"));
        assert!(m.is_excluded("Scan 1.pdf"));
        assert!(!m.is_excluded("Scan 10.pdf"));
    }

    #[test]
    fn built_in_names_are_always_excluded() {
        let m = ExclusionMatcher::new(&[]);
        assert!(m.is_excluded(".hidden/a.pdf"));
        assert!(m.is_excluded("2026/~$letter.docx"));
        assert!(m.is_excluded("download.pdf.part"));
        assert!(m.is_excluded("Thumbs.db"));
        assert!(!m.is_excluded("2026/letter.pdf"));
    }

    #[test]
    fn matches_files_from_windows_style_and_posix_folders() {
        let m = matcher(&["**/tmp/**", "*.draft.pdf"]);
        let cases = [
            (
                r"C:\Users\me\Scans",
                r"C:\Users\me\Scans\2026\Tmp\a.pdf",
                true,
            ),
            (
                r"C:\Users\me\Scans",
                r"c:\users\me\scans\Brief.Draft.pdf",
                true,
            ),
            (r"C:\Users\me\Scans", "C:/Users/me/Scans/2026/a.pdf", false),
            (r"\\nas\docs", r"\\nas\docs\tmp\x.pdf", true),
            ("/home/me/Scans", "/home/me/Scans/2026/tmp/a.pdf", true),
            ("/home/me/Scans", "/home/me/Scans/a.draft.pdf", true),
            ("/home/me/Scans", "/home/me/Scans/2026/a.pdf", false),
        ];
        for (folder, file, expected) in cases {
            let relative = FolderPath::parse(file)
                .unwrap()
                .relative_to(&FolderPath::parse(folder).unwrap())
                .unwrap();
            assert_eq!(m.is_excluded(&relative), expected, "{file}");
        }
    }

    #[test]
    fn normalizes_patterns() {
        let normalized = normalize_patterns(vec![
            "  **/tmp/** ".into(),
            "".into(),
            "   ".into(),
            "./Archive\\2020\\".into(),
            "*.DRAFT.pdf".into(),
            "*.draft.PDF".into(),
            "{a,b}.pdf".into(),
            "[0-9]*.pdf".into(),
        ])
        .unwrap();
        assert_eq!(
            normalized,
            vec![
                "**/tmp/**",
                "Archive/2020",
                "*.DRAFT.pdf",
                "{a,b}.pdf",
                "[0-9]*.pdf"
            ]
        );
    }

    #[test]
    fn refuses_patterns_that_cannot_match_inside_the_folder() {
        let refused = [
            ("/etc/*", "notRelative"),
            (r"C:\Scans\*", "notRelative"),
            ("../other/*", "notRelative"),
            ("a/../b", "notRelative"),
            ("!keep.pdf", "negation"),
            ("[unclosed", "invalidGlob"),
            ("{a,b", "invalidGlob"),
        ];
        for (pattern, kind) in refused {
            let error = normalize_patterns(vec![pattern.into()]).unwrap_err();
            assert_eq!(
                serde_json::to_value(&error).unwrap()["kind"],
                kind,
                "{pattern}"
            );
        }
    }

    #[test]
    fn a_stored_pattern_that_no_longer_compiles_is_skipped() {
        let m = ExclusionMatcher::new(&["[broken".to_owned(), "*.tmp.pdf".to_owned()]);
        assert!(m.is_excluded("a.tmp.pdf"));
        assert!(!m.is_excluded("a.pdf"));
    }
}
