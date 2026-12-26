//! The plain-HTTP rule (see [`super::address`]) for every connection, not only at sign-in: a name
//! that was local at home may resolve to a public address in another network, and a credential
//! must not be sent there unencrypted.
//!
//! [`LocalOnlyResolver`] sits in the HTTP client of an `http://` Instance. It passes on only
//! the local addresses, and the client connects to exactly those, so nothing can change in between.
//! An IP address is never resolved; [`VpnOnly`] checks a shared one before each connection.
//!
//! What this cannot see: a private address such as 192.168.1.5 may belong to another device in
//! another network, and the credential would go there unencrypted. That holds for an address typed
//! as such and for a name that resolves to it, also when the name has public addresses, too.
//! Only `https://` protects against it (README, "Requirements").

use super::address::{is_in_users_network, ViaVpn};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use tower::filter::Predicate;
use tower::BoxError;

/// The host of an `http://` address is outside the user's network now; nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{host} is not in the local network")]
pub struct NotLocal {
    pub host: String,
}

/// Resolves a name with the inner resolver and keeps only the local addresses. A name with none is
/// refused with [`NotLocal`]. A name that does not resolve is the inner resolver's error (offline).
pub struct LocalOnlyResolver {
    inner: Arc<dyn Resolve>,
    via_vpn: ViaVpn,
}

impl LocalOnlyResolver {
    pub fn new(inner: Arc<dyn Resolve>, via_vpn: ViaVpn) -> Self {
        LocalOnlyResolver { inner, via_vpn }
    }
}

/// Lets the client connect to the IP address `ip` only while it is in the user's network or VPN,
/// and otherwise refuses with [`NotLocal`].
#[derive(Clone)]
pub struct VpnOnly {
    pub ip: IpAddr,
    pub via_vpn: ViaVpn,
}

impl<Request> Predicate<Request> for VpnOnly {
    type Request = Request;

    fn check(&mut self, request: Request) -> Result<Request, BoxError> {
        if is_in_users_network(self.ip, self.via_vpn) {
            Ok(request)
        } else {
            Err(NotLocal {
                host: self.ip.to_string(),
            }
            .into())
        }
    }
}

impl Resolve for LocalOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let resolving = self.inner.resolve(name);
        let via_vpn = self.via_vpn;
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = resolving.await?.collect();
            let (local, public): (Vec<_>, Vec<_>) = addresses
                .into_iter()
                .partition(|address| is_in_users_network(address.ip(), via_vpn));
            // Without any address there is nothing to connect to, which is not a refusal.
            if local.is_empty() && !public.is_empty() {
                return Err(NotLocal { host }.into());
            }
            Ok(Box::new(local.into_iter()) as Addrs)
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

    async fn resolve(ips: &[&str]) -> Result<Vec<String>, String> {
        resolve_with(ips, |_| true).await
    }

    async fn resolve_with(ips: &[&str], via_vpn: ViaVpn) -> Result<Vec<String>, String> {
        LocalOnlyResolver::new(FixedResolver::new(ips), via_vpn)
            .resolve("nas.example.com".parse().unwrap())
            .await
            .map(|addresses| addresses.map(|a| a.ip().to_string()).collect())
            .map_err(|error| error.to_string())
    }

    #[tokio::test]
    async fn names_resolve_only_to_their_local_addresses() {
        let cases: &[(&[&str], &[&str])] = &[
            (&["192.168.1.5"], &["192.168.1.5"]),
            (&["10.0.0.2", "fd00::2"], &["10.0.0.2", "fd00::2"]),
            (&["100.101.102.103"], &["100.101.102.103"]),
            (&["2001:db8::1", "192.168.1.5"], &["192.168.1.5"]),
            (&["100.64.0.1", "203.0.113.7"], &["100.64.0.1"]),
        ];
        for (ips, expected) in cases {
            let expected = expected.iter().map(|ip| (*ip).to_owned()).collect();
            assert_eq!(resolve(ips).await, Ok(expected), "{ips:?}");
        }
    }

    #[tokio::test]
    async fn names_with_only_public_addresses_are_refused() {
        let refused = Err("nas.example.com is not in the local network".to_owned());
        assert_eq!(resolve(&["203.0.113.7"]).await, refused);
        assert_eq!(resolve(&["203.0.113.7", "2001:db8::1"]).await, refused);
    }

    #[tokio::test]
    async fn shared_addresses_are_kept_only_with_the_vpn() {
        assert_eq!(
            resolve_with(&["100.64.0.1", "192.168.1.5"], |_| false).await,
            Ok(vec!["192.168.1.5".to_owned()])
        );
        assert_eq!(
            resolve_with(&["100.64.0.1"], |_| false).await,
            Err("nas.example.com is not in the local network".to_owned())
        );
    }

    #[tokio::test]
    async fn a_name_that_does_not_resolve_is_not_refused() {
        assert_eq!(resolve(&[]).await, Err("no such host".to_owned()));
    }
}
