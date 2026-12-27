//! For tests: a server that requires a Client Certificate, in front of any plain HTTP test server.
//!
//! Every HTTP client built in a test trusts [`authority`] besides the certificates of the system.

use super::client_certificate::ClientCertificate;
use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, SupportedProtocolVersion};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub struct Authority(CertifiedIssuer<'static, KeyPair>);

/// The authority the test servers have their certificate from and accept certificates of.
pub fn authority() -> &'static Authority {
    static AUTHORITY: OnceLock<Authority> = OnceLock::new();
    AUTHORITY.get_or_init(|| Authority::new("Test CA"))
}

impl Authority {
    pub fn new(name: &str) -> Self {
        let key = KeyPair::generate().unwrap();
        Authority(CertifiedIssuer::self_signed(Self::params(name), key).unwrap())
    }

    fn params(name: &str) -> CertificateParams {
        let mut params = named(name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        params
    }

    /// An authority below this one.
    pub fn intermediate(&self, name: &str) -> Self {
        let key = KeyPair::generate().unwrap();
        Authority(CertifiedIssuer::signed_by(Self::params(name), key, &self.0).unwrap())
    }

    pub fn root(&self) -> reqwest::Certificate {
        reqwest::Certificate::from_der(self.der()).unwrap()
    }

    pub fn der(&self) -> &[u8] {
        self.0.der()
    }

    /// A certificate for `name`, valid until `year`: the certificate and its key.
    pub fn issue(&self, name: &str, year: i32) -> (Vec<u8>, KeyPair) {
        let mut params = named(name);
        params.not_before = rcgen::date_time_ymd(2020, 1, 1);
        params.not_after = rcgen::date_time_ymd(year, 1, 1);
        self.sign(params)
    }

    /// A certificate for a server on 127.0.0.1. macOS accepts it only when it is meant for servers and
    /// valid for at most 825 days.
    fn issue_for_server(&self) -> (Vec<u8>, KeyPair) {
        const DAY: Duration = Duration::from_secs(24 * 60 * 60);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let epoch = rcgen::date_time_ymd(1970, 1, 1);
        let mut params = named("server");
        params.not_before = epoch + (now - DAY);
        params.not_after = epoch + (now + 30 * DAY);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.subject_alt_names = vec![rcgen::SanType::IpAddress([127, 0, 0, 1].into())];
        self.sign(params)
    }

    fn sign(&self, params: CertificateParams) -> (Vec<u8>, KeyPair) {
        let key = KeyPair::generate().unwrap();
        let certificate = params.signed_by(&key, &self.0).unwrap();
        (certificate.der().to_vec(), key)
    }
}

impl Authority {
    /// A Client Certificate for `name`, valid until `year`, as read from a PKCS#12 file that also
    /// holds the certificate of this authority.
    pub fn certificate(&self, name: &str, year: i32) -> ClientCertificate {
        let (certificate, key) = self.issue(name, year);
        let chain = [certificate.as_slice(), self.der()]
            .map(|certificate| Certificate::from_der(certificate).unwrap());
        let key = PrivateKey::from_der(&key.serialize_der()).unwrap();
        let mut file = KeyStore::new();
        let entry = PrivateKeyChain::new("1", key, chain);
        file.add_entry(name, KeyStoreEntry::PrivateKeyChain(entry));
        let file = file
            .writer("secret")
            .encryption_iterations(1)
            .mac_iterations(1)
            .write()
            .unwrap();
        ClientCertificate::from_pkcs12(&file, "secret").unwrap()
    }
}

fn named(name: &str) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name.remove(DnType::CommonName);
    params.distinguished_name.push(DnType::CommonName, name);
    params
}

/// Puts a server that requires a certificate of [`authority`] in front of the one at `backend`
/// (`http://…`). Answers its address.
pub async fn require_certificate(
    backend: &str,
    version: &'static SupportedProtocolVersion,
) -> String {
    in_front_of(backend, requiring_a_certificate(version)).await
}

/// Puts a server with TLS in front of the one at `backend` (`http://…`). Answers its address.
pub async fn with_tls(backend: &str) -> String {
    let (certificate, key) = authority().issue_for_server();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.into()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    in_front_of(backend, Arc::new(config)).await
}

async fn in_front_of(backend: &str, config: Arc<ServerConfig>) -> String {
    let backend = backend.trim_start_matches("http://").to_owned();
    let acceptor = tokio_rustls::TlsAcceptor::from(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let (acceptor, backend) = (acceptor.clone(), backend.clone());
            tokio::spawn(async move {
                let Ok(mut client) = acceptor.accept(client).await else {
                    return;
                };
                let mut server = TcpStream::connect(backend).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                let _ = client.shutdown().await;
            });
        }
    });
    format!("https://{address}")
}

fn requiring_a_certificate(version: &'static SupportedProtocolVersion) -> Arc<ServerConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(authority().der().to_vec().into()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone())
        .build()
        .unwrap();
    let (certificate, key) = authority().issue_for_server();
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[version])
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![certificate.into()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    Arc::new(config)
}

/// A TLS 1.3 server that refuses every client without a certificate, as one written in Go (Traefik,
/// Caddy) does: when a request already follows the handshake, closing resets the connection before
/// the client reads the reason. Answers its address.
async fn resets_without_certificate() -> String {
    let config = requiring_a_certificate(&rustls::version::TLS13);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(refuse(client, config.clone()));
        }
    });
    format!("https://{address}")
}

async fn refuse(mut client: TcpStream, config: Arc<ServerConfig>) -> std::io::Result<()> {
    let mut tls = rustls::ServerConnection::new(config).unwrap();
    let mut refused = false;
    while !refused {
        let mut record = vec![0; 5];
        client.read_exact(&mut record).await?;
        let length = u16::from_be_bytes([record[3], record[4]]);
        record.resize(5 + usize::from(length), 0);
        client.read_exact(&mut record[5..]).await?;
        tls.read_tls(&mut record.as_slice())?;
        refused = tls.process_new_packets().is_err();
        if !refused {
            send_tls(&mut tls, &mut client).await?;
        }
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The end of the handshake is shorter than any request.
    let mut rest = [0; 4096];
    if client.try_read(&mut rest).unwrap_or(0) > 100 {
        return client.set_zero_linger();
    }
    send_tls(&mut tls, &mut client).await
}

async fn send_tls(
    tls: &mut rustls::ServerConnection,
    client: &mut TcpStream,
) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    while tls.wants_write() {
        tls.write_tls(&mut bytes)?;
    }
    client.write_all(&bytes).await
}

mod tests {
    use super::*;
    use crate::instance::address::normalise_url;
    use crate::instance::client_certificate::CertificateProblem;
    use crate::instance::connect::{check_instance, InstanceCheck};
    use crate::instance::options::EnteredOptions;
    use crate::instance::SingleSignOnOffer;
    use crate::instance::{
        ConnectionSettings, HttpInstanceClient, InstanceError, InstanceKind, NgxInstanceClient,
        PaperlessAiClient, UploadResult,
    };
    use rustls::version::{TLS12, TLS13};
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn reaching(url: &str, certificate: Option<ClientCertificate>) -> ConnectionSettings {
        let mut connection = ConnectionSettings::new(normalise_url(url));
        connection.secrets.client_certificate = certificate;
        connection
    }

    async fn check(url: &str, certificate: Option<ClientCertificate>) -> InstanceCheck {
        let kind = if certificate.is_some() {
            "checked"
        } else {
            "none"
        };
        let options: EnteredOptions =
            serde_json::from_value(json!({ "clientCertificate": { "kind": kind, "id": 1 } }))
                .unwrap();
        check_instance(url, &options, None, certificate).await
    }

    async fn paperless_ai() -> MockServer {
        let server = MockServer::start().await;
        for (verb, at, answer) in [
            (
                "GET",
                "/api/session",
                json!({ "version": "4.9.3", "archive": { "mode": "builtin", "officeDocuments": true } }),
            ),
            (
                "POST",
                "/api/documents/upload",
                json!({ "results": [{ "status": "stored", "documentId": 5 }] }),
            ),
        ] {
            Mock::given(method(verb))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .mount(&server)
                .await;
        }
        server
    }

    #[tokio::test]
    async fn a_missing_refused_or_expired_certificate_is_named() {
        let backend = paperless_ai().await;
        for version in [&TLS12, &TLS13] {
            let url = require_certificate(&backend.uri(), version).await;
            let stranger = Authority::new("Stranger");
            for (certificate, problem) in [
                (None, CertificateProblem::Missing),
                (
                    Some(stranger.certificate("Laptop", 2099)),
                    CertificateProblem::Refused,
                ),
                (
                    Some(authority().certificate("Laptop", 2021)),
                    CertificateProblem::Expired,
                ),
            ] {
                // In TLS 1.3 the refusal races with the end of the connection.
                for _ in 0..3 {
                    assert_eq!(
                        check(&url, certificate.clone()).await,
                        InstanceCheck::ClientCertificate { problem },
                        "{version:?}"
                    );
                    let client = HttpInstanceClient::new(
                        &reaching(&url, certificate.clone()),
                        Some("pai_key".into()),
                    );
                    assert_eq!(
                        client.unwrap().get_session().await.unwrap_err(),
                        InstanceError::ClientCertificate(problem),
                        "{version:?}"
                    );
                    let client = NgxInstanceClient::new(&reaching(&url, certificate.clone()), "t");
                    assert_eq!(
                        client.unwrap().connect().await.unwrap_err(),
                        InstanceError::ClientCertificate(problem),
                        "{version:?}"
                    );
                }
            }
        }
        assert!(backend.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reason_lost_with_the_connection_is_asked_for_again() {
        let url = resets_without_certificate().await;
        let problem = CertificateProblem::Missing;
        assert_eq!(
            check(&url, None).await,
            InstanceCheck::ClientCertificate { problem }
        );
        let client = NgxInstanceClient::new(&reaching(&url, None), "t").unwrap();
        assert_eq!(
            client.connect().await.unwrap_err(),
            InstanceError::ClientCertificate(problem)
        );
    }

    #[tokio::test]
    async fn an_accepted_certificate_gets_through_with_its_chain() {
        let backend = paperless_ai().await;
        for version in [&TLS12, &TLS13] {
            let url = require_certificate(&backend.uri(), version).await;
            // The server knows only the authority above the one that issued the certificate.
            let office = authority().intermediate("Office");
            for certificate in [
                authority().certificate("Laptop", 2099),
                office.certificate("Laptop", 2099),
            ] {
                assert_eq!(
                    check(&url, Some(certificate.clone())).await,
                    InstanceCheck::Connected {
                        url: url.clone(),
                        instance_kind: InstanceKind::PaperlessAi,
                        encrypted: true,
                        version: Some("4.9.3".into()),
                        password_sign_in: true,
                        single_sign_on: SingleSignOnOffer::NotOffered,
                        providers: Vec::new(),
                    }
                );
            }
        }
    }

    #[tokio::test]
    async fn an_upload_gets_through_or_names_the_missing_certificate() {
        let backend = paperless_ai().await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        std::fs::write(&file, vec![7; 3_000_000]).unwrap();
        for version in [&TLS12, &TLS13] {
            let url = require_certificate(&backend.uri(), version).await;
            for (certificate, gets_through) in [
                (Some(authority().certificate("Laptop", 2099)), true),
                (None, false),
            ] {
                let client =
                    HttpInstanceClient::new(&reaching(&url, certificate), Some("pai_key".into()))
                        .unwrap();
                let result: Result<UploadResult, _> =
                    client.upload_document(&file, "a.pdf", "00", None).await;
                match result {
                    Ok(_) => assert!(gets_through, "{version:?}"),
                    Err(error) => assert_eq!(
                        (error, gets_through),
                        (
                            InstanceError::ClientCertificate(CertificateProblem::Missing),
                            false
                        ),
                        "{version:?}"
                    ),
                }
            }
        }
    }

    /// nginx with `ssl_verify_client on` completes the handshake and answers a page.
    #[tokio::test]
    async fn the_answer_of_nginx_is_recognised() {
        for text in [
            "No required SSL certificate was sent",
            "The SSL certificate error",
        ] {
            let server = MockServer::start().await;
            let page = format!("<html><center><h1>400 Bad Request</h1></center>{text}</html>");
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(400).set_body_string(page))
                .mount(&server)
                .await;
            assert_eq!(
                check(&server.uri(), None).await,
                InstanceCheck::ClientCertificate {
                    problem: CertificateProblem::Missing
                }
            );
        }
    }

    #[tokio::test]
    async fn other_connection_problems_are_no_certificate_problems() {
        // Nothing listens, and something that does not speak TLS.
        let plain = MockServer::start().await;
        for url in [
            "https://127.0.0.1:9".to_owned(),
            plain.uri().replace("http://", "https://"),
        ] {
            let certificate = authority().certificate("Laptop", 2099);
            assert_eq!(
                check(&url, Some(certificate)).await,
                InstanceCheck::Unreachable {
                    local_network_permission: false
                }
            );
        }
    }
}
