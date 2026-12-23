//! The plain-HTTP rule (see [`super::address`]) for every connection, not only at sign-in: a name
//! that was local at home may resolve to a public address in another network, and a credential
//! must not be sent there unencrypted.
//!
//! [`LocalOnlyResolver`] sits in the HTTP client of an `http://` Instance. The addresses it checks
//! are the ones the client connects to, so nothing can change in between.

use super::address::http_allowed;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

/// The host of an `http://` address is outside the user's network now; nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{host} is not in the local network")]
pub struct NotLocal {
    pub host: String,
}

/// Resolves a name with the inner resolver and refuses it with [`NotLocal`] unless every address
/// is local. A name that does not resolve is the inner resolver's error (offline).
pub struct LocalOnlyResolver {
    inner: Arc<dyn Resolve>,
}

impl LocalOnlyResolver {
    pub fn new(inner: Arc<dyn Resolve>) -> Self {
        LocalOnlyResolver { inner }
    }
}

impl Resolve for LocalOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let resolving = self.inner.resolve(name);
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = resolving.await?.collect();
            let ips: Vec<IpAddr> = addresses.iter().map(SocketAddr::ip).collect();
            // Without an address there is nothing to connect to, whatever the name looks like.
            if !ips.is_empty() && !http_allowed(&host, &ips) {
                return Err(NotLocal { host }.into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// The resolver of the operating system.
pub struct SystemResolver;

impl Resolve for SystemResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            // Port 0: reqwest puts in the port of the URL.
            let addresses: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// The [`NotLocal`] refusal behind a failed request, if that is why it failed.
pub fn refusal_in<'e>(error: &'e (dyn std::error::Error + 'static)) -> Option<&'e NotLocal> {
    std::iter::successors(Some(error), |error| error.source())
        .find_map(|error| error.downcast_ref::<NotLocal>())
}

#[cfg(test)]
pub(crate) mod test_resolver {
    use super::*;
    use std::sync::Mutex;

    /// Resolves every name to the addresses set last; none is a name that does not resolve.
    #[derive(Default)]
    pub struct FixedResolver(Mutex<Vec<IpAddr>>);

    impl FixedResolver {
        pub fn new(ips: &[&str]) -> Arc<Self> {
            let resolver = Arc::new(Self::default());
            resolver.set(ips);
            resolver
        }

        pub fn set(&self, ips: &[&str]) {
            *self.0.lock().unwrap() = ips.iter().map(|ip| ip.parse().unwrap()).collect();
        }
    }

    impl Resolve for FixedResolver {
        fn resolve(&self, _name: Name) -> Resolving {
            let ips = self.0.lock().unwrap().clone();
            Box::pin(async move {
                if ips.is_empty() {
                    return Err("no such host".into());
                }
                Ok(Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0))) as Addrs)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_resolver::FixedResolver;
    use super::*;

    async fn resolve(ips: &[&str]) -> Result<usize, String> {
        LocalOnlyResolver::new(FixedResolver::new(ips))
            .resolve("nas.example.com".parse().unwrap())
            .await
            .map(Iterator::count)
            .map_err(|error| error.to_string())
    }

    #[tokio::test]
    async fn only_names_whose_every_address_is_local_resolve() {
        assert_eq!(resolve(&["192.168.1.5"]).await, Ok(1));
        assert_eq!(resolve(&["10.0.0.2", "fd00::2"]).await, Ok(2));
        let refused = Err("nas.example.com is not in the local network".to_owned());
        assert_eq!(resolve(&["203.0.113.7"]).await, refused);
        assert_eq!(resolve(&["192.168.1.5", "2001:db8::1"]).await, refused);
    }

    #[tokio::test]
    async fn a_name_that_does_not_resolve_is_not_refused() {
        assert_eq!(resolve(&[]).await, Err("no such host".to_owned()));
    }
}
