//! Everything the app needs to reach an Instance, as one value. Every HTTP client for an Instance
//! is built from it, so an option added here reaches the address check, sign-in, Synchronization
//! and the revocation of the API Key alike.

use super::client_certificate::{ClientCertificate, Presented};
use serde::{Deserialize, Serialize};
use std::fmt;

/// How to reach one Instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSettings {
    /// The normalised address ([`super::address::normalise_url`]).
    pub address: String,
    pub secrets: ConnectionSecrets,
}

impl ConnectionSettings {
    /// Settings for an Instance that needs nothing but its address.
    pub fn new(address: impl Into<String>) -> Self {
        ConnectionSettings {
            address: address.into(),
            secrets: ConnectionSecrets::default(),
        }
    }

    pub(super) fn presented(&self) -> Presented {
        Presented::new(self.secrets.client_certificate.as_ref())
    }
}

/// Short for tests. The app names [`ConnectionSettings::new`], so an address without the rest of
/// the settings stays visible in the code.
#[cfg(test)]
impl From<&str> for ConnectionSettings {
    fn from(address: &str) -> Self {
        ConnectionSettings::new(address)
    }
}

/// The secret part of the settings. [`crate::credentials`] encrypts it into a file, because it may
/// be larger than a keyring entry. A field added later needs `#[serde(default)]`, so files written
/// before it stay readable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionSecrets {
    /// Sent with every request to the Instance; checked by [`super::proxy_headers`] when entered.
    #[serde(default)]
    pub proxy_headers: Vec<ProxyHeader>,
    /// Presented in every TLS handshake with the Instance.
    #[serde(default)]
    pub client_certificate: Option<ClientCertificate>,
}

impl ConnectionSecrets {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A header for the reverse proxy in front of the Instance. Its value is a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyHeader {
    pub name: String,
    pub value: String,
}

impl fmt::Debug for ProxyHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyHeader")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .finish()
    }
}
