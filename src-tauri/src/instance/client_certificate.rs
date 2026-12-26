//! The Client Certificate of an Account (ADR-0010): reading the PKCS#12 file the user chooses, and
//! what a server says about the certificate the client presents, or does not.
//!
//! Nothing here sends anything. The window gets only the [`CertificateInfo`]; the certificate and its
//! key stay in the backend.

use base64::prelude::{Engine, BASE64_STANDARD};
use p12_keystore::{error::Error as Pkcs12Error, Certificate, Pkcs12Archive};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::{CertifiedKey, SigningKey};
use rustls::AlertDescription;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// The largest file the client reads. One with a chain and its key is a few KiB.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

/// A certificate with its chain and private key, checked to belong together.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCertificate {
    /// The certificate, the rest of its chain, and the private key.
    pem: String,
    info: CertificateInfo,
}

/// What the user may see of a [`ClientCertificate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    /// Whom it names, e.g. `CN=Laptop, O=Example`.
    pub subject: String,
    /// When it stops being valid, in milliseconds since 1970.
    pub expires_at: i64,
}

impl fmt::Debug for ClientCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientCertificate")
            .field("pem", &"<redacted>")
            .field("info", &self.info)
            .finish()
    }
}

/// Why a file cannot be used, one per message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CertificateFileProblem {
    /// Over [`MAX_FILE_BYTES`].
    TooLarge,
    /// It cannot be opened, is no PKCS#12 file, or holds no certificate for its key.
    Unreadable,
    /// A PKCS#12 file with an encryption or a kind of key the client does not know.
    Unsupported,
    WrongPassword,
    /// It holds a certificate, but no private key.
    NoPrivateKey,
}

impl ClientCertificate {
    /// Reads and checks the PKCS#12 file at `path`. Blocks: the file may ask for a slow key
    /// derivation.
    pub fn read(path: &Path, password: &str) -> Result<Self, CertificateFileProblem> {
        let mut content = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut content))
            .map_err(|_| CertificateFileProblem::Unreadable)?;
        if content.len() as u64 > MAX_FILE_BYTES {
            return Err(CertificateFileProblem::TooLarge);
        }
        Self::from_pkcs12(&content, password)
    }

    pub(super) fn from_pkcs12(
        content: &[u8],
        password: &str,
    ) -> Result<Self, CertificateFileProblem> {
        let archive = Pkcs12Archive::from_pkcs12(content, password).map_err(problem_of)?;
        let certificates: Vec<Certificate> =
            archive.certs.into_iter().map(|bag| bag.cert).collect();
        if certificates.is_empty() {
            return Err(CertificateFileProblem::Unreadable);
        }
        if archive.keys.is_empty() {
            return Err(CertificateFileProblem::NoPrivateKey);
        }
        let mut problem = CertificateFileProblem::Unsupported;
        for bag in &archive.keys {
            let Some(key) = signing_key(bag.key.as_der()) else {
                continue;
            };
            match certificates.iter().find(|found| belongs(found, &key)) {
                Some(leaf) => {
                    return Self::new(&chain_of(leaf, &certificates), bag.key.as_der());
                }
                None => problem = CertificateFileProblem::Unreadable,
            }
        }
        Err(problem)
    }

    fn new(chain: &[&Certificate], key: &[u8]) -> Result<Self, CertificateFileProblem> {
        let leaf = chain[0];
        let (_, parsed) = x509_parser::parse_x509_certificate(leaf.as_der())
            .map_err(|_| CertificateFileProblem::Unreadable)?;
        let mut pem = String::new();
        for certificate in chain {
            push_pem(&mut pem, "CERTIFICATE", certificate.as_der());
        }
        push_pem(&mut pem, "PRIVATE KEY", key);
        Ok(ClientCertificate {
            pem,
            info: CertificateInfo {
                subject: leaf.subject().to_owned(),
                expires_at: parsed.validity().not_after.timestamp().saturating_mul(1000),
            },
        })
    }

    pub fn info(&self) -> &CertificateInfo {
        &self.info
    }

    /// For the TLS handshake with the Instance.
    pub(super) fn identity(&self) -> reqwest::Result<reqwest::Identity> {
        reqwest::Identity::from_pem(self.pem.as_bytes())
    }
}

fn problem_of(error: Pkcs12Error) -> CertificateFileProblem {
    match error {
        // Without a checksum in the file, a wrong password shows only when decrypting fails.
        Pkcs12Error::MacError(_) | Pkcs12Error::UnpadError | Pkcs12Error::Pkcs5Error(_) => {
            CertificateFileProblem::WrongPassword
        }
        Pkcs12Error::UnsupportedEncryptionScheme
        | Pkcs12Error::UnsupportedMacAlgorithm
        | Pkcs12Error::UnsupportedContentType
        | Pkcs12Error::UnsupportedCertificateType
        | Pkcs12Error::InvalidParameters => CertificateFileProblem::Unsupported,
        _ => CertificateFileProblem::Unreadable,
    }
}

/// The key as the TLS library uses it; `None` for a kind of key it does not know.
fn signing_key(pkcs8: &[u8]) -> Option<Arc<dyn SigningKey>> {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8.to_vec()));
    rustls::crypto::aws_lc_rs::sign::any_supported_type(&key).ok()
}

fn belongs(certificate: &Certificate, key: &Arc<dyn SigningKey>) -> bool {
    let certificate = CertificateDer::from(certificate.as_der().to_vec());
    CertifiedKey::new(vec![certificate], key.clone())
        .keys_match()
        .is_ok()
}

/// `leaf` and then each issuer that is in the file, as a server wants them.
fn chain_of<'a>(leaf: &'a Certificate, certificates: &'a [Certificate]) -> Vec<&'a Certificate> {
    let mut chain = vec![leaf];
    loop {
        let issuer = chain[chain.len() - 1].issuer();
        match certificates
            .iter()
            .find(|found| found.subject() == issuer && !chain.contains(found))
        {
            Some(found) => chain.push(found),
            None => return chain,
        }
    }
}

fn push_pem(pem: &mut String, label: &str, der: &[u8]) {
    let text = BASE64_STANDARD.encode(der);
    pem.push_str(&format!("-----BEGIN {label}-----\n"));
    for start in (0..text.len()).step_by(64) {
        pem.push_str(&text[start..text.len().min(start + 64)]);
        pem.push('\n');
    }
    pem.push_str(&format!("-----END {label}-----\n"));
}

/// The certificates read on the connect screen, until the user signs in or leaves it. The window
/// names them by their ids, so certificate, key and password never go back to it.
///
/// It keeps the newest one and the one the window has in use: the user may drop a file while it is
/// being read, and then the one in use still counts.
#[derive(Default)]
pub struct CheckedCertificates(Mutex<Checked>);

#[derive(Default)]
struct Checked {
    kept: Vec<(u64, ClientCertificate)>,
    last_id: u64,
    /// Reads up to this id began before [`CheckedCertificates::forget`].
    forgotten: u64,
}

impl CheckedCertificates {
    fn lock(&self) -> MutexGuard<'_, Checked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The id for a file that is read now. Later reads have higher ids.
    pub fn begin(&self) -> u64 {
        let mut checked = self.lock();
        checked.last_id += 1;
        checked.last_id
    }

    /// Keeps the `certificate` read as `id` besides the one `in_use`, unless it was forgotten
    /// meanwhile.
    pub fn keep(&self, id: u64, certificate: ClientCertificate, in_use: Option<u64>) {
        let mut checked = self.lock();
        if id <= checked.forgotten {
            return;
        }
        checked
            .kept
            .retain(|(kept, _)| *kept > id || Some(*kept) == in_use);
        checked.kept.push((id, certificate));
    }

    pub fn get(&self, id: u64) -> Option<ClientCertificate> {
        let checked = self.lock();
        let found = checked.kept.iter().find(|(kept, _)| *kept == id);
        found.map(|(_, certificate)| certificate.clone())
    }

    /// Forgets every certificate, also those still being read.
    pub fn forget(&self) {
        let mut checked = self.lock();
        checked.kept.clear();
        checked.forgotten = checked.last_id;
    }
}

/// Why a server that wants a Client Certificate did not let the client through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CertificateProblem {
    /// The Account has none.
    Missing,
    /// The server does not accept the one it got.
    Refused,
    /// The one it got has expired.
    Expired,
}

/// Which certificate a client presents, to name the problem when a server refuses it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Presented {
    expires_at: Option<i64>,
}

impl Presented {
    pub fn new(certificate: Option<&ClientCertificate>) -> Self {
        Presented {
            expires_at: certificate.map(|certificate| certificate.info.expires_at),
        }
    }

    pub fn problem(self) -> CertificateProblem {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.as_millis() as i64);
        match self.expires_at {
            None => CertificateProblem::Missing,
            Some(expires_at) if expires_at <= now => CertificateProblem::Expired,
            Some(_) => CertificateProblem::Refused,
        }
    }
}

/// Whether `error` is a TLS alert by which the server asks for a Client Certificate or refuses one.
/// In TLS 1.2 a server has only `handshake_failure` for a missing one; it may also mean that both
/// sides have no encryption in common, which is rare.
pub(super) fn is_refusal(error: &(dyn std::error::Error + 'static)) -> bool {
    let alert = std::iter::successors(Some(error), |error| inner(*error)).find_map(|error| {
        match error.downcast_ref::<rustls::Error>() {
            Some(rustls::Error::AlertReceived(alert)) => Some(*alert),
            _ => None,
        }
    });
    matches!(
        alert,
        Some(
            AlertDescription::CertificateRequired
                | AlertDescription::HandshakeFailure
                | AlertDescription::NoCertificate
                | AlertDescription::BadCertificate
                | AlertDescription::UnsupportedCertificate
                | AlertDescription::CertificateRevoked
                | AlertDescription::CertificateExpired
                | AlertDescription::CertificateUnknown
                | AlertDescription::UnknownCA
                | AlertDescription::AccessDenied
        )
    )
}

/// The error inside `error`. An `io::Error` skips it when asked for its source.
fn inner<'e>(
    error: &'e (dyn std::error::Error + 'static),
) -> Option<&'e (dyn std::error::Error + 'static)> {
    match error.downcast_ref::<std::io::Error>() {
        Some(error) => error.get_ref().map(|inside| inside as _),
        None => error.source(),
    }
}

/// Whether an answer is nginx refusing the request: with `ssl_verify_client on` it completes the
/// handshake and then answers 400.
pub(super) fn is_refusing_answer(status: u16, body: &str) -> bool {
    status == 400
        && (body.contains("No required SSL certificate was sent")
            || body.contains("The SSL certificate error"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A certificate `CN=Laptop` of a `CN=Test CA`, both in one file, exported by several tools.
    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!("fixtures/client_certificate/", $name)).as_slice()
        };
    }

    fn problem(content: &[u8], password: &str) -> CertificateFileProblem {
        ClientCertificate::from_pkcs12(content, password).unwrap_err()
    }

    #[test]
    fn files_of_current_and_older_tools_are_read_with_their_chain() {
        for (name, content, chain) in [
            ("OpenSSL 3 (AES)", fixture!("openssl3.p12"), 2),
            ("OpenSSL 1 (RC2, 3DES)", fixture!("openssl1.p12"), 2),
            ("without a checksum", fixture!("without-mac.p12"), 2),
            ("Windows", fixture!("windows.pfx"), 1),
        ] {
            let certificate = ClientCertificate::from_pkcs12(content, "secret").expect(name);
            let info = certificate.info();
            assert!(info.subject.contains("CN=Laptop"), "{name}: {info:?}");
            assert!(info.expires_at > 4_000_000_000_000, "{name}: {info:?}");
            let certificates = certificate.pem.matches("BEGIN CERTIFICATE").count();
            assert_eq!(certificates, chain, "{name}");
            assert!(certificate.identity().is_ok(), "{name}");
        }
    }

    #[test]
    fn every_problem_with_a_file_is_told_apart() {
        for content in [
            fixture!("openssl3.p12"),
            fixture!("openssl1.p12"),
            fixture!("without-mac.p12"),
            fixture!("windows.pfx"),
        ] {
            for password in ["Secret", ""] {
                assert_eq!(
                    problem(content, password),
                    CertificateFileProblem::WrongPassword
                );
            }
        }
        for (name, content, expected) in [
            (
                "without a key",
                fixture!("without-key.p12"),
                CertificateFileProblem::NoPrivateKey,
            ),
            (
                "MD5 and DES",
                fixture!("md5-des.p12"),
                CertificateFileProblem::Unsupported,
            ),
            (
                "PEM",
                b"-----BEGIN CERTIFICATE-----",
                CertificateFileProblem::Unreadable,
            ),
            (
                "cut off",
                &fixture!("openssl3.p12")[..900],
                CertificateFileProblem::Unreadable,
            ),
            ("empty", b"", CertificateFileProblem::Unreadable),
        ] {
            assert_eq!(problem(content, "secret"), expected, "{name}");
        }
    }

    #[test]
    fn a_missing_file_a_folder_and_a_large_file_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let read = |path: &Path| ClientCertificate::read(path, "secret").unwrap_err();
        assert_eq!(
            read(&dir.path().join("none.p12")),
            CertificateFileProblem::Unreadable
        );
        assert_eq!(read(dir.path()), CertificateFileProblem::Unreadable);
        let large = dir.path().join("large.p12");
        for (length, expected) in [
            (MAX_FILE_BYTES + 1, CertificateFileProblem::TooLarge),
            (MAX_FILE_BYTES, CertificateFileProblem::Unreadable),
        ] {
            std::fs::write(&large, vec![0; length as usize]).unwrap();
            assert_eq!(read(&large), expected);
        }
    }

    #[test]
    fn the_certificate_and_its_key_are_not_in_debug_output() {
        let certificate =
            ClientCertificate::from_pkcs12(fixture!("openssl3.p12"), "secret").unwrap();
        let line = certificate.pem.lines().nth(1).unwrap().to_owned();
        let connection = crate::instance::ConnectionSettings {
            address: "https://paperless.example".into(),
            secrets: crate::instance::ConnectionSecrets {
                client_certificate: Some(certificate),
                ..Default::default()
            },
        };
        let debug = format!("{connection:?}");
        assert!(debug.contains("CN=Laptop"), "{debug}");
        assert!(!debug.contains(&line) && !debug.contains("PRIVATE KEY"));
    }

    #[test]
    fn the_newest_certificate_and_the_one_in_use_are_kept_until_forgotten() {
        let certificate =
            ClientCertificate::from_pkcs12(fixture!("windows.pfx"), "secret").unwrap();
        let checked = CheckedCertificates::default();
        let read = |id, in_use| checked.keep(id, certificate.clone(), in_use);
        let kept = |id| checked.get(id).is_some();

        let first = checked.begin();
        read(first, None);
        // The user drops the second file; the first certificate stays in use.
        let second = checked.begin();
        read(second, Some(first));
        assert!(kept(first) && kept(second));
        // Read in the wrong order: the older one does not displace the newer one.
        let (third, fourth) = (checked.begin(), checked.begin());
        read(fourth, Some(first));
        read(third, Some(first));
        assert!(kept(first) && !kept(second) && kept(fourth));
        let fifth = checked.begin();
        read(fifth, Some(fourth));
        assert!(!kept(first) && !kept(third) && kept(fourth) && kept(fifth));

        let late = checked.begin();
        checked.forget();
        read(late, None);
        assert!(!kept(fourth) && !kept(fifth) && !kept(late));
        let next = checked.begin();
        read(next, None);
        assert!(kept(next));
    }
}
