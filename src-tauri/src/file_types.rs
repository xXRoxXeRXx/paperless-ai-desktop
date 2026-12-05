//! Which files are Local Files: the one place that decides it (FR-10, FR-11).
//!
//! A file is a Local File when its extension is supported by the kind of Instance (see
//! [`FileTypes`]) and its name is not excluded. Other files are ignored silently; they never become
//! Failed Synchronizations.

use crate::db::settings;
use crate::instance::{InstanceKind, PaperlessAiClient, SessionInfo};
use crate::instance_settings;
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

/// Extensions every Paperless-ngx Instance (2.16 and 3.x) consumes, lower case without the dot.
///
/// Source: <https://docs.paperless-ngx.com/faq/#what-file-types-does-paperless-ngx-support>
/// ("PDF documents, PNG images, JPEG images, TIFF images, GIF images and WebP images", "Plain text
/// documents"), checked against the parsers' MIME types in 2.16.3 (`src/paperless_tesseract`,
/// `src/paperless_text`) and 3.5.1 (`src/paperless/parsers/tesseract.py`, `text.py`): they also
/// take BMP, HEIC and CSV. Paperless-ngx detects the type from the content, so Markdown is taken
/// as plain text.
pub const NGX_ALWAYS_SUPPORTED: &[&str] = &[
    "pdf", "jpg", "jpeg", "png", "tif", "tiff", "gif", "webp", "bmp", "heic", "txt", "md",
    "markdown", "csv",
];

/// Extensions Paperless-ngx consumes only with Tika (`PAPERLESS_TIKA_ENABLED`): Office documents
/// and e-mails.
///
/// Source: <https://docs.paperless-ngx.com/faq/#what-file-types-does-paperless-ngx-support>
/// (".docx, .doc, odt, .ppt, .pptx, .odp, .xls, .xlsx, .ods" with the Tika integration), plus the
/// Tika parser's other types (`.ppsx`, `.odg`, `.rtf`) and the mail parser (`.eml`, registered only
/// with Tika in 2.16.3, converted through Tika in 3.x). Paperless-ngx has no parser for HTML files,
/// so `.html` is not offered at all.
pub const NGX_WITH_TIKA: &[&str] = &[
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "ppsx", "odt", "ods", "odp", "odg", "rtf", "eml",
];

/// Which file types the signed-in Instance takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTypes {
    /// [`ALWAYS_SUPPORTED`], plus [`OFFICE`] when the Instance reports `archive.officeDocuments`.
    PaperlessAi { office: bool },
    /// [`NGX_ALWAYS_SUPPORTED`], plus [`NGX_WITH_TIKA`] when the user says Tika is enabled.
    PaperlessNgx { tika: bool },
}

impl FileTypes {
    /// Whether a file with this extension (lower case, without the dot) is taken.
    pub fn accepts(self, extension: &str) -> bool {
        match self {
            FileTypes::PaperlessAi { office } => {
                ALWAYS_SUPPORTED.contains(&extension) || (office && OFFICE.contains(&extension))
            }
            FileTypes::PaperlessNgx { tika } => {
                NGX_ALWAYS_SUPPORTED.contains(&extension)
                    || (tika && NGX_WITH_TIKA.contains(&extension))
            }
        }
    }
}

/// The file types of the signed-in Instance, as last stored: a Paperless-ngx Instance with the
/// Account's Tika setting, otherwise Paperless-AI with its Office setting.
pub async fn current(pool: &SqlitePool) -> FileTypes {
    match instance_settings::kind(pool).await {
        Some(InstanceKind::PaperlessNgx) => FileTypes::PaperlessNgx {
            tika: tika_enabled(pool).await,
        },
        _ => FileTypes::PaperlessAi {
            office: office_enabled(pool).await,
        },
    }
}

/// The `app_settings` key of the Account setting "Tika is enabled in Paperless-ngx".
pub const TIKA_SETTING: &str = "instance.ngx_tika_enabled";

/// Whether the user said Tika is enabled in their Paperless-ngx. Off until set.
pub async fn tika_enabled(pool: &SqlitePool) -> bool {
    settings::get::<bool>(pool, TIKA_SETTING)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// Stores the Account setting "Tika is enabled in Paperless-ngx". The caller rescans every
/// Watched Folder afterwards, so the Local Files follow the new list.
pub async fn set_tika_enabled(
    pool: &SqlitePool,
    enabled: bool,
) -> Result<(), settings::SettingsError> {
    settings::set(pool, TIKA_SETTING, &enabled).await
}

/// Whether the file at `path` is a Local File: an extension `types` accepts (case-insensitive)
/// and a name that is not excluded. Only the file name is looked at; the scanner skips excluded
/// folders with [`is_excluded_name`] itself.
pub fn is_supported(path: &Path, types: FileTypes) -> bool {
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
    types.accepts(&extension)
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
                is_supported(Path::new(path), AI_OFF),
                off,
                "{path} office off"
            );
            assert_eq!(is_supported(Path::new(path), AI_ON), on, "{path} office on");
        }
    }

    const AI_OFF: FileTypes = FileTypes::PaperlessAi { office: false };
    const AI_ON: FileTypes = FileTypes::PaperlessAi { office: true };
    const NGX_OFF: FileTypes = FileTypes::PaperlessNgx { tika: false };
    const NGX_ON: FileTypes = FileTypes::PaperlessNgx { tika: true };

    #[test]
    fn paperless_ngx_types() {
        // (path, Tika off, Tika on)
        let cases: &[(&str, bool, bool)] = &[
            ("scan.pdf", true, true),
            ("SCAN.PDF", true, true),
            ("photo.jpg", true, true),
            ("photo.JPEG", true, true),
            ("a.png", true, true),
            ("a.tif", true, true),
            ("a.TIFF", true, true),
            ("a.gif", true, true),
            ("a.webp", true, true),
            ("a.bmp", true, true),
            ("iphone.HEIC", true, true),
            ("notes.txt", true, true),
            ("readme.md", true, true),
            ("readme.markdown", true, true),
            ("table.csv", true, true),
            ("letter.docx", false, true),
            ("letter.DOC", false, true),
            ("sheet.xlsx", false, true),
            ("sheet.xls", false, true),
            ("deck.pptx", false, true),
            ("deck.ppt", false, true),
            ("show.ppsx", false, true),
            ("text.odt", false, true),
            ("calc.ods", false, true),
            ("show.odp", false, true),
            ("drawing.odg", false, true),
            ("old.rtf", false, true),
            ("mail.eml", false, true),
            ("MAIL.EML", false, true),
            // Paperless-ngx has no parser for these.
            ("page.html", false, false),
            ("page.htm", false, false),
            ("table.tsv", false, false),
            ("archive.zip", false, false),
            ("movie.mp4", false, false),
            ("noextension", false, false),
            ("folder/sub/scan.pdf", true, true),
            ("C:\\Scans\\2026\\letter.docx", false, true),
        ];
        for &(path, off, on) in cases {
            assert_eq!(
                is_supported(Path::new(path), NGX_OFF),
                off,
                "{path} Tika off"
            );
            assert_eq!(is_supported(Path::new(path), NGX_ON), on, "{path} Tika on");
        }
        // Excluded names stay excluded.
        assert!(!is_supported(Path::new("~$letter.docx"), NGX_ON));
        assert!(!is_supported(Path::new(".scan.pdf"), NGX_ON));
    }

    #[test]
    fn the_lists_have_no_duplicates_and_are_lower_case() {
        for list in [
            ALWAYS_SUPPORTED,
            OFFICE,
            NGX_ALWAYS_SUPPORTED,
            NGX_WITH_TIKA,
        ] {
            let mut sorted: Vec<_> = list.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), list.len());
            assert!(list
                .iter()
                .all(|extension| *extension == extension.to_ascii_lowercase()));
        }
        assert!(NGX_ALWAYS_SUPPORTED
            .iter()
            .all(|extension| !NGX_WITH_TIKA.contains(extension)));
    }

    #[tokio::test]
    async fn the_current_types_follow_the_kind_and_its_setting() {
        let pool = test_pool().await;
        assert_eq!(current(&pool).await, AI_OFF);
        settings::set(&pool, OFFICE_SETTING, &true).await.unwrap();
        assert_eq!(current(&pool).await, AI_ON);

        instance_settings::store_kind(&pool, InstanceKind::PaperlessNgx, Some(10)).await;
        assert_eq!(
            current(&pool).await,
            NGX_OFF,
            "the Paperless-AI setting does not apply"
        );
        assert!(!tika_enabled(&pool).await);
        set_tika_enabled(&pool, true).await.unwrap();
        assert_eq!(current(&pool).await, NGX_ON);
        set_tika_enabled(&pool, false).await.unwrap();
        assert_eq!(current(&pool).await, NGX_OFF);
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
            assert!(!is_supported(Path::new(path), AI_ON), "{path}");
        }
        // Only the name counts: a dot elsewhere in the path does not exclude the file.
        assert!(is_supported(
            Path::new("/home/anna/.local/scan.pdf"),
            AI_OFF
        ));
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

        let without = FakeInstance::builtin().with_office_documents(false);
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
