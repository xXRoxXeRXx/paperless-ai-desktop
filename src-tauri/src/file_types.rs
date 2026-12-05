//! Which files are Local Files: the one place that decides it (FR-10, FR-11).
//!
//! A file is a Local File when its extension is supported and its name is not excluded. Other
//! files are ignored silently; they never become Failed Synchronizations.

use crate::db::settings;
use crate::instance::{PaperlessAiClient, SessionInfo};
use sqlx::SqlitePool;
use std::fs::Metadata;
use std::path::Path;

/// Extensions every Instance accepts (FR-10), lower case without the dot.
pub const ALWAYS_SUPPORTED: &[&str] = &[
    "pdf", "jpg", "jpeg", "png", "tif", "tiff", "webp", "gif", "bmp", "txt", "md", "markdown",
    "csv", "tsv", "html", "htm", "eml",
];

/// Office extensions, supported only when the Instance reports `archive.officeDocuments` (FR-11).
pub const OFFICE: &[&str] = &[
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp", "rtf",
];

/// Whether the file at `path` is a Local File: a supported extension (case-insensitive) and a
/// name that is not excluded. Only the file name is looked at; the scanner skips excluded
/// folders with [`is_excluded_name`] itself.
pub fn is_supported(path: &Path, office_enabled: bool) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if is_excluded_name(name) {
        return false;
    }
    let Some(extension) = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
    else {
        return false;
    };
    ALWAYS_SUPPORTED.contains(&extension.as_str())
        || (office_enabled && OFFICE.contains(&extension.as_str()))
}

/// Names that are never synchronized, for files and folders: hidden names (a leading dot, which
/// covers `.DS_Store`), Office lock files (`~$*`), temporary and partial downloads (`*.tmp`,
/// `*.part`) and `Thumbs.db`. Case-insensitive.
pub fn is_excluded_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    name.starts_with('.')
        || name.starts_with("~$")
        || lower.ends_with(".tmp")
        || lower.ends_with(".part")
        || lower == "thumbs.db"
}

/// Whether the file system marks the entry hidden beyond its name: the Windows "hidden"
/// attribute. Elsewhere hidden means a leading dot, which [`is_excluded_name`] covers.
pub fn has_hidden_attribute(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

/// The `app_settings` key holding the Instance's last known `archive.officeDocuments`.
pub const OFFICE_SETTING: &str = "instance.office_documents";

/// Whether Office files are Local Files, as last read from the Instance. False until known.
pub async fn office_enabled(pool: &SqlitePool) -> bool {
    settings::get::<bool>(pool, OFFICE_SETTING)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// Reads `archive.officeDocuments` from the Instance and stores it (at start and after each
/// sign-in). When the Instance cannot be asked, the stored value stays and is returned.
pub async fn refresh_office_enabled(pool: &SqlitePool, client: &dyn PaperlessAiClient) -> bool {
    let Ok(session) = client.get_session().await else {
        return office_enabled(pool).await;
    };
    store_office_enabled(pool, &session).await
}

/// Stores `archive.officeDocuments` from a session answer and returns it.
pub async fn store_office_enabled(pool: &SqlitePool, session: &SessionInfo) -> bool {
    let enabled = session
        .archive
        .as_ref()
        .map(|archive| archive.office_documents)
        .unwrap_or(false);
    // A failed write only means the value is read again next time.
    let _ = settings::set(pool, OFFICE_SETTING, &enabled).await;
    enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;
    use crate::instance::fake::CallKind;
    use crate::instance::{FakeInstance, InstanceError};

    #[test]
    fn supported_types() {
        // (path, office off, office on)
        let cases: &[(&str, bool, bool)] = &[
            ("scan.pdf", true, true),
            ("SCAN.PDF", true, true),
            ("Rechnung März.Pdf", true, true),
            ("photo.jpg", true, true),
            ("photo.JPEG", true, true),
            ("a.png", true, true),
            ("a.tif", true, true),
            ("a.TIFF", true, true),
            ("a.webp", true, true),
            ("a.gif", true, true),
            ("a.bmp", true, true),
            ("notes.txt", true, true),
            ("readme.md", true, true),
            ("readme.markdown", true, true),
            ("table.csv", true, true),
            ("table.tsv", true, true),
            ("page.html", true, true),
            ("page.HTM", true, true),
            ("mail.eml", true, true),
            ("letter.docx", false, true),
            ("letter.DOC", false, true),
            ("sheet.xlsx", false, true),
            ("sheet.xls", false, true),
            ("deck.pptx", false, true),
            ("deck.ppt", false, true),
            ("text.odt", false, true),
            ("calc.ods", false, true),
            ("show.odp", false, true),
            ("old.rtf", false, true),
            ("archive.zip", false, false),
            ("movie.mp4", false, false),
            ("program.exe", false, false),
            ("noextension", false, false),
            ("pdf", false, false),
            ("scan.pdf.zip", false, false),
            ("archive.tar.gz", false, false),
            ("folder/sub/scan.pdf", true, true),
            ("C:\\Scans\\2026\\scan.pdf", true, true),
        ];
        for &(path, off, on) in cases {
            assert_eq!(
                is_supported(Path::new(path), false),
                off,
                "{path} office off"
            );
            assert_eq!(is_supported(Path::new(path), true), on, "{path} office on");
        }
    }

    #[test]
    fn excluded_names() {
        let cases: &[(&str, bool)] = &[
            (".hidden.pdf", true),
            (".DS_Store", true),
            (".git", true),
            ("~$letter.docx", true),
            ("~$", true),
            ("download.tmp", true),
            ("download.TMP", true),
            ("scan.pdf.tmp", true),
            ("video.part", true),
            ("scan.pdf.PART", true),
            ("Thumbs.db", true),
            ("thumbs.DB", true),
            ("scan.pdf", false),
            ("~letter.docx", false),
            ("a.temp", false),
            ("partial.pdf", false),
            ("my.thumbs.db", false),
            ("Scans", false),
        ];
        for &(name, excluded) in cases {
            assert_eq!(is_excluded_name(name), excluded, "{name}");
        }
    }

    #[test]
    fn excluded_files_are_never_supported() {
        for path in [
            ".hidden.pdf",
            "folder/.scan.pdf",
            "~$letter.docx",
            "scan.pdf.tmp",
            "scan.pdf.part",
        ] {
            assert!(!is_supported(Path::new(path), true), "{path}");
        }
        // Only the name counts: a dot elsewhere in the path does not exclude the file.
        assert!(is_supported(Path::new("/home/anna/.local/scan.pdf"), false));
    }

    #[test]
    fn hidden_attribute_of_a_normal_file_is_off() {
        let file = std::env::temp_dir().join(format!("pad-visible-{}.pdf", std::process::id()));
        std::fs::write(&file, b"%PDF").unwrap();
        assert!(!has_hidden_attribute(&std::fs::metadata(&file).unwrap()));
        std::fs::remove_file(&file).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn hidden_attribute_on_windows() {
        let file = std::env::temp_dir().join(format!("pad-hidden-{}.pdf", std::process::id()));
        std::fs::write(&file, b"%PDF").unwrap();
        let status = std::process::Command::new("attrib")
            .arg("+h")
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let hidden = has_hidden_attribute(&std::fs::metadata(&file).unwrap());
        std::process::Command::new("attrib")
            .arg("-h")
            .arg(&file)
            .status()
            .unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(hidden);
    }

    #[tokio::test]
    async fn office_setting_follows_the_instance() {
        let pool = test_pool().await;
        assert!(!office_enabled(&pool).await);

        let with_office = FakeInstance::builtin().with_office_documents(true);
        assert!(refresh_office_enabled(&pool, &with_office).await);
        assert!(office_enabled(&pool).await);

        let without = FakeInstance::companion();
        assert!(!refresh_office_enabled(&pool, &without).await);
        assert!(!office_enabled(&pool).await);
    }

    #[tokio::test]
    async fn office_setting_stays_when_the_instance_is_unreachable() {
        let pool = test_pool().await;
        let fake = FakeInstance::builtin().with_office_documents(true);
        refresh_office_enabled(&pool, &fake).await;

        fake.fail_next(CallKind::GetSession, InstanceError::Network("down".into()));
        assert!(refresh_office_enabled(&pool, &fake).await);
        assert!(office_enabled(&pool).await);
    }
}
