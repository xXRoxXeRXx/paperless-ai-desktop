//! The "Advanced sign-in options" as the window sends them: what an Instance needs besides its
//! address. Values the window does not know are filled in here.

use super::client_certificate::ClientCertificate;
use super::connection::ConnectionSettings;
use super::proxy_headers::{self, EnteredHeader, InvalidProxyHeader};
use serde::Deserialize;

/// No `Debug`: the header values are secrets.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnteredOptions {
    pub proxy_headers: Vec<EnteredHeader>,
    pub client_certificate: EnteredCertificate,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnteredCertificate {
    #[default]
    None,
    /// Keeps the one stored for the Account.
    Stored,
    /// One read on the connect screen ([`super::client_certificate::CheckedCertificates`]).
    Checked { id: u64 },
}

/// Why the options cannot be used; nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidOptions {
    ProxyHeader(InvalidProxyHeader),
    /// The app does not have the certificate the window names (any more).
    CertificateGone,
}

impl EnteredOptions {
    /// Whether [`Self::resolve`] needs the stored settings of the Account.
    pub fn need_stored(&self) -> bool {
        self.client_certificate == EnteredCertificate::Stored
            || self.proxy_headers.iter().any(|row| row.value.is_none())
    }

    /// The settings for `address`. `stored` are those of the Account the user signs in to again and
    /// count only for the address they were stored for: no secret goes to another server. `checked` is
    /// the certificate named by its id.
    pub fn resolve(
        &self,
        address: &str,
        stored: Option<&ConnectionSettings>,
        checked: Option<ClientCertificate>,
    ) -> Result<ConnectionSettings, InvalidOptions> {
        let mut connection = ConnectionSettings::new(address);
        connection.secrets.proxy_headers =
            proxy_headers::resolve(&self.proxy_headers, address, stored)
                .map_err(InvalidOptions::ProxyHeader)?;
        connection.secrets.client_certificate = match self.client_certificate {
            EnteredCertificate::None => None,
            EnteredCertificate::Stored => Some(
                stored
                    .filter(|stored| stored.address == address)
                    .and_then(|stored| stored.secrets.client_certificate.clone())
                    .ok_or(InvalidOptions::CertificateGone)?,
            ),
            EnteredCertificate::Checked { .. } => {
                Some(checked.ok_or(InvalidOptions::CertificateGone)?)
            }
        };
        Ok(connection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::mutual_tls::authority;
    use serde_json::json;

    const URL: &str = "https://paperless.example";

    fn options(certificate: serde_json::Value) -> EnteredOptions {
        serde_json::from_value(json!({ "clientCertificate": certificate })).unwrap()
    }

    #[test]
    fn a_stored_certificate_counts_only_for_its_address() {
        let certificate = authority().certificate("Laptop", 2099);
        let mut stored = ConnectionSettings::new(URL);
        stored.secrets.client_certificate = Some(certificate.clone());
        let keep = options(json!({ "kind": "stored" }));
        assert!(keep.need_stored());

        let resolved = keep.resolve(URL, Some(&stored), None).unwrap();
        assert_eq!(resolved, stored);
        for (address, stored) in [("https://other.example", Some(&stored)), (URL, None)] {
            assert_eq!(
                keep.resolve(address, stored, None).err(),
                Some(InvalidOptions::CertificateGone)
            );
        }

        let none = options(json!({ "kind": "none" }));
        assert!(!none.need_stored());
        let resolved = none.resolve(URL, Some(&stored), None).unwrap();
        assert_eq!(resolved, ConnectionSettings::new(URL), "removed");

        let new = options(json!({ "kind": "checked", "id": 7 }));
        assert_eq!(
            new.client_certificate,
            EnteredCertificate::Checked { id: 7 }
        );
        let resolved = new.resolve(URL, None, Some(certificate)).unwrap();
        assert_eq!(resolved, stored);
        assert_eq!(
            new.resolve(URL, Some(&stored), None).err(),
            Some(InvalidOptions::CertificateGone)
        );
    }
}
