//! The Instance address the user types: normalising it, and deciding whether plain `http://` is
//! acceptable for it.
//!
//! Unencrypted HTTP would send the API Key in clear text, so it is accepted only for addresses
//! inside the user's own network or VPN. Host names are resolved, and at least one address they
//! resolve to must be such a local address; the client then connects only to the local ones
//! ([`super::local_only`]). The name rules (`localhost`, single-label names, `*.local`, `*.lan`,
//! `*.home.arpa`) decide only when the name does not resolve.
//!
//! An address in the shared range 100.64.0.0/10 counts only while the system reaches it through a
//! VPN ([`via_vpn`]), because internet providers use that range for their own networks, too.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use url::{Host, Url};

use super::InstanceKind;

/// Whether the client may use an Instance address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlPolicy {
    /// Usable; `encrypted` is false for a local `http://` address (the UI shows "Not encrypted").
    Allowed { encrypted: bool },
    /// `http://` to an address outside the user's network.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a valid Instance address: {0}")]
pub struct InvalidUrl(pub String);

/// Trims the input, adds `https://` when no scheme is given, and removes trailing slashes. The
/// address is part of an Account's identity, so every spelling of it gives the same text: scheme
/// and host in lower case, no default port. Input that is not a web address is left for
/// [`check_url`] to refuse.
pub fn normalise_url(input: &str) -> String {
    let trimmed = input.trim();
    let with_scheme = if has_scheme(trimmed) {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let canonical = match Url::parse(&with_scheme) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => url.into(),
        _ => with_scheme,
    };
    canonical.trim_end_matches('/').to_owned()
}

/// The web UI page of Document `document_id` on the Instance at `instance_url`:
/// `<Instance>/documents/<id>` for a Paperless-AI Instance, `<Instance>/documents/<id>/details`
/// for a Paperless-ngx Instance. `None` unless the address is a valid `http(s)://` URL, so the
/// browser is never handed anything else.
pub fn document_url(instance_url: &str, kind: InstanceKind, document_id: i64) -> Option<String> {
    let url = Url::parse(instance_url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return None;
    }
    let mut base = url;
    base.set_query(None);
    base.set_fragment(None);
    let page = match kind {
        InstanceKind::PaperlessAi => "",
        InstanceKind::PaperlessNgx => "/details",
    };
    Some(format!(
        "{}/documents/{document_id}{page}",
        base.as_str().trim_end_matches('/')
    ))
}

fn has_scheme(input: &str) -> bool {
    match input.split_once("://") {
        Some((scheme, _)) => {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        }
        None => false,
    }
}

/// Whether plain HTTP is acceptable for `host`, given the addresses it resolved to (empty when it
/// did not resolve, or when `host` is an IP address itself).
pub fn http_allowed(host: &str, resolved_ips: &[IpAddr]) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_local_ip(ip);
    }
    if !resolved_ips.is_empty() {
        return resolved_ips.iter().any(|ip| is_local_ip(*ip));
    }
    is_local_name(&host)
}

fn is_local_name(host: &str) -> bool {
    !host.is_empty()
        && (host == "localhost"
            || !host.contains('.')
            || [".localhost", ".local", ".lan", ".home.arpa"]
                .iter()
                .any(|suffix| host.ends_with(suffix)))
}

/// Loopback, private (RFC 1918 / unique local), link-local and shared (RFC 6598) addresses. Before
/// connecting, ask [`is_in_users_network`], which also wants the VPN of a shared one.
fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_local_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local_v4(v4),
            None => is_local_v6(v6),
        },
    }
}

fn is_local_v4(ip: Ipv4Addr) -> bool {
    // is_private: 10/8, 172.16/12, 192.168/16. is_link_local: 169.254/16.
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || is_shared_v4(ip)
}

/// 100.64.0.0/10, the shared range (CGNAT) that Tailscale and other VPNs use.
fn is_shared_v4(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    first == 100 && (second & 0xc0) == 64
}

/// Tells whether the system reaches a shared address through a VPN; [`via_vpn`] outside tests.
pub(super) type ViaVpn = fn(Ipv4Addr) -> bool;

/// Whether the client may connect to `ip` over plain HTTP right now.
pub(super) fn is_in_users_network(ip: IpAddr, via_vpn: ViaVpn) -> bool {
    let v4 = match ip {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped(),
    };
    match v4 {
        Some(v4) if is_shared_v4(v4) => via_vpn(v4),
        _ => is_local_ip(ip),
    }
}

/// Whether the system would reach the shared address `ip` from a shared address of its own, as
/// with Tailscale. With the VPN off, the route leaves from the address of the normal network.
///
/// This cannot tell a VPN from a provider that gives this computer itself a shared address, such
/// as some mobile modems do.
pub(super) fn via_vpn(ip: Ipv4Addr) -> bool {
    matches!(source_address(ip), Ok(IpAddr::V4(source)) if is_shared_v4(source))
}

/// The own address the system would use to reach `ip`. Connecting a UDP socket only looks up the
/// route; nothing is sent.
fn source_address(ip: Ipv4Addr) -> std::io::Result<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((ip, 9))?;
    Ok(socket.local_addr()?.ip())
}

fn is_local_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    ip.is_loopback()
        || (first & 0xfe00) == 0xfc00 // fc00::/7 unique local
        || (first & 0xffc0) == 0xfe80 // fe80::/10 link-local
}

/// Decides the policy for an already normalised `url`, given what its host resolved to.
pub fn decide(url: &str, resolved_ips: &[IpAddr]) -> Result<UrlPolicy, InvalidUrl> {
    let parsed = parse(url)?;
    match parsed.scheme() {
        "https" => Ok(UrlPolicy::Allowed { encrypted: true }),
        _ => {
            let host = parsed.host_str().unwrap_or_default();
            if http_allowed(host, resolved_ips) {
                Ok(UrlPolicy::Allowed { encrypted: false })
            } else {
                Ok(UrlPolicy::Refused)
            }
        }
    }
}

/// Checks a normalised `url`: an `http://` host is resolved first, and at least one address it
/// resolves to must be local (a shared one only through a VPN). A name that does not resolve is
/// judged by its form.
pub async fn check_url(url: &str) -> Result<UrlPolicy, InvalidUrl> {
    check_url_with(url, via_vpn).await
}

async fn check_url_with(url: &str, via_vpn: ViaVpn) -> Result<UrlPolicy, InvalidUrl> {
    let parsed = parse(url)?;
    if parsed.scheme() == "https" {
        return Ok(UrlPolicy::Allowed { encrypted: true });
    }
    let addresses = addresses_of(&parsed).await;
    if !addresses.is_empty() && !addresses.iter().any(|ip| is_in_users_network(*ip, via_vpn)) {
        return Ok(UrlPolicy::Refused);
    }
    decide(url, &addresses)
}

/// The IP addresses of the host of `url`; none when it does not resolve.
async fn addresses_of(url: &Url) -> Vec<IpAddr> {
    match url.host() {
        Some(Host::Domain(domain)) => {
            let port = url.port_or_known_default().unwrap_or(80);
            match tokio::net::lookup_host((domain, port)).await {
                Ok(addresses) => addresses.map(|address| address.ip()).collect(),
                Err(_) => Vec::new(),
            }
        }
        Some(Host::Ipv4(ip)) => vec![ip.into()],
        Some(Host::Ipv6(ip)) => vec![ip.into()],
        None => Vec::new(),
    }
}

/// Whether `url` leads to another device in the local network, for which macOS asks the user to
/// allow the app. This computer itself and a VPN need no permission. A name that does not resolve
/// is judged by its form.
pub(super) async fn is_in_local_network(url: &str) -> bool {
    let Ok(parsed) = parse(url) else {
        return false;
    };
    let addresses = addresses_of(&parsed).await;
    if addresses.is_empty() {
        let host = parsed.host_str().unwrap_or_default();
        return is_local_name(host) && host != "localhost" && !host.ends_with(".localhost");
    }
    addresses.into_iter().any(|ip| {
        let ip = ip.to_canonical();
        let shared = matches!(ip, IpAddr::V4(v4) if is_shared_v4(v4));
        is_local_ip(ip) && !ip.is_loopback() && !shared
    })
}

fn parse(url: &str) -> Result<Url, InvalidUrl> {
    let parsed = Url::parse(url).map_err(|error| InvalidUrl(error.to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(InvalidUrl(format!(
            "the scheme {} is not supported",
            parsed.scheme()
        )));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(InvalidUrl("the address has no host".into()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(InvalidUrl(
            "the address must not contain a user name or password".into(),
        ));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[tokio::test]
    async fn the_local_network_is_other_devices_at_home() {
        for (url, expected) in [
            ("http://10.0.0.3:8005", true),
            ("https://192.168.1.5", true),
            ("http://[fd00::2]", true),
            ("http://[::ffff:192.168.1.5]", true),
            ("http://127.0.0.1:8000", false),
            ("http://localhost:8000", false),
            ("http://100.101.102.103", false),
            ("https://203.0.113.7", false),
            ("https:", false),
        ] {
            assert_eq!(is_in_local_network(url).await, expected, "{url}");
        }
    }

    #[test]
    fn normalises_loosely_typed_addresses() {
        let cases = [
            ("paperless.example.com", "https://paperless.example.com"),
            (
                "  paperless.example.com/  ",
                "https://paperless.example.com",
            ),
            (
                "https://paperless.example.com/",
                "https://paperless.example.com",
            ),
            ("http://nas:8080//", "http://nas:8080"),
            ("HTTP://NAS.local", "http://nas.local"),
            (
                "https://Paperless.Example/Archive/",
                "https://paperless.example/Archive",
            ),
            ("https://host:443", "https://host"),
            ("http://host:80/paperless", "http://host/paperless"),
            ("http://host:443", "http://host:443"),
            ("https://", "https:"),
            ("192.168.1.5:3000", "https://192.168.1.5:3000"),
            ("[fe80::1]:3000/", "https://[fe80::1]:3000"),
            ("https://host/paperless/", "https://host/paperless"),
            ("\thttps://host\n", "https://host"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalise_url(input), expected, "input {input:?}");
        }
    }

    #[test]
    fn http_policy_by_address_class() {
        let cases: &[(&str, bool)] = &[
            // Loopback
            ("127.0.0.1", true),
            ("127.8.9.10", true),
            ("::1", true),
            ("[::1]", true),
            // RFC 1918
            ("10.0.0.1", true),
            ("10.255.255.255", true),
            ("172.16.0.1", true),
            ("172.31.255.254", true),
            ("172.15.255.255", false),
            ("172.32.0.1", false),
            ("192.168.0.10", true),
            ("192.169.0.10", false),
            // Link-local
            ("169.254.1.1", true),
            ("169.253.1.1", false),
            ("fe80::1", true),
            ("febf::1", true),
            ("fec0::1", false),
            // Unique local fc00::/7
            ("fc00::1", true),
            ("fd12:3456::1", true),
            ("fe00::1", false),
            // Shared range 100.64.0.0/10 (Tailscale and other VPNs)
            ("100.63.255.255", false),
            ("100.64.0.0", true),
            ("100.64.0.1", true),
            ("100.127.255.254", true),
            ("100.127.255.255", true),
            ("100.128.0.0", false),
            // IPv4-mapped IPv6
            ("::ffff:100.64.0.1", true),
            ("::ffff:100.128.0.0", false),
            ("::ffff:192.168.1.1", true),
            ("::ffff:8.8.8.8", false),
            // Public and other ranges
            ("8.8.8.8", false),
            ("0.0.0.0", false),
            ("2001:db8::1", false),
        ];
        for (host, expected) in cases {
            assert_eq!(http_allowed(host, &[]), *expected, "host {host}");
        }
    }

    #[test]
    fn http_policy_by_name_when_it_does_not_resolve() {
        let cases: &[(&str, bool)] = &[
            ("localhost", true),
            ("LOCALHOST", true),
            ("app.localhost", true),
            ("nas", true),
            ("nas.", true),
            ("nas.local", true),
            ("paperless.lan", true),
            ("paperless.home.arpa", true),
            ("paperless.example.com", false),
            ("local.example.com", false),
            ("example.lan.com", false),
            ("arpa", true),
            ("", false),
        ];
        for (host, expected) in cases {
            assert_eq!(http_allowed(host, &[]), *expected, "host {host:?}");
        }
    }

    #[test]
    fn resolved_addresses_decide_for_names() {
        let cases: &[(&str, &[&str], bool)] = &[
            // Split-horizon DNS: a public-looking name inside the home network.
            ("paperless.example.com", &["192.168.1.5"], true),
            ("paperless.example.com", &["8.8.8.8"], false),
            // One local address is enough; the client connects only to that one.
            ("paperless.example.com", &["8.8.8.8", "192.168.1.5"], true),
            ("paperless.example.com", &["8.8.8.8", "2001:db8::1"], false),
            // Tailscale MagicDNS.
            ("nas.tail1234.ts.net", &["100.101.102.103"], true),
            ("nas", &["10.0.0.2", "fd00::2"], true),
            // A local-looking name that resolves to a public address is refused.
            ("nas.local", &["203.0.113.7"], false),
            ("localhost", &["127.0.0.1", "::1"], true),
        ];
        for (host, ips, expected) in cases {
            let ips: Vec<IpAddr> = ips.iter().map(|text| ip(text)).collect();
            assert_eq!(
                http_allowed(host, &ips),
                *expected,
                "host {host} -> {ips:?}"
            );
        }
    }

    #[test]
    fn decide_by_url_form() {
        let cases: &[(&str, &[&str], UrlPolicy)] = &[
            (
                "https://paperless.example.com",
                &["8.8.8.8"],
                UrlPolicy::Allowed { encrypted: true },
            ),
            (
                "https://8.8.8.8:3000",
                &[],
                UrlPolicy::Allowed { encrypted: true },
            ),
            (
                "http://192.168.1.5:3000",
                &[],
                UrlPolicy::Allowed { encrypted: false },
            ),
            (
                "http://[fd00::5]:3000/paperless",
                &[],
                UrlPolicy::Allowed { encrypted: false },
            ),
            (
                "http://nas.local:3000",
                &["192.168.1.5"],
                UrlPolicy::Allowed { encrypted: false },
            ),
            ("http://8.8.8.8", &[], UrlPolicy::Refused),
            (
                "http://paperless.example.com",
                &["93.184.216.34"],
                UrlPolicy::Refused,
            ),
            ("http://paperless.example.com", &[], UrlPolicy::Refused),
        ];
        for (url, ips, expected) in cases {
            let ips: Vec<IpAddr> = ips.iter().map(|text| ip(text)).collect();
            assert_eq!(decide(url, &ips), Ok(*expected), "url {url}");
        }
    }

    #[test]
    fn invalid_urls_are_reported() {
        for url in [
            "ftp://nas.local",
            "https://",
            "not a url",
            "https://user:pw@nas.local",
            "file:///etc/passwd",
        ] {
            assert!(decide(url, &[]).is_err(), "url {url}");
        }
    }

    #[test]
    fn normalised_input_can_be_checked() {
        assert_eq!(
            decide(&normalise_url(" nas.local:3000/ "), &[]),
            Ok(UrlPolicy::Allowed { encrypted: true })
        );
        assert_eq!(
            decide(&normalise_url("http://nas.local:3000/"), &[]),
            Ok(UrlPolicy::Allowed { encrypted: false })
        );
    }

    #[tokio::test]
    async fn check_url_resolves_names() {
        assert_eq!(
            check_url("http://localhost:3000").await,
            Ok(UrlPolicy::Allowed { encrypted: false })
        );
        assert_eq!(
            check_url("http://127.0.0.1:3000").await,
            Ok(UrlPolicy::Allowed { encrypted: false })
        );
        assert_eq!(
            check_url("https://paperless.example.com").await,
            Ok(UrlPolicy::Allowed { encrypted: true })
        );
        assert_eq!(check_url("http://8.8.8.8").await, Ok(UrlPolicy::Refused));
        // `.invalid` never resolves (RFC 6761) and is not a local name.
        assert_eq!(
            check_url("http://paperless.invalid").await,
            Ok(UrlPolicy::Refused)
        );
    }

    #[tokio::test]
    async fn a_shared_address_needs_the_vpn() {
        for url in ["http://100.101.102.103:3000", "http://[::ffff:100.64.0.1]"] {
            assert_eq!(
                check_url_with(url, |_| true).await,
                Ok(UrlPolicy::Allowed { encrypted: false }),
                "{url}"
            );
            assert_eq!(
                check_url_with(url, |_| false).await,
                Ok(UrlPolicy::Refused),
                "{url}"
            );
        }
        // Other addresses do not depend on it.
        assert_eq!(
            check_url_with("http://192.168.1.5", |_| false).await,
            Ok(UrlPolicy::Allowed { encrypted: false })
        );
        assert_eq!(
            check_url_with("http://8.8.8.8", |_| true).await,
            Ok(UrlPolicy::Refused)
        );
        assert_eq!(
            check_url_with("https://100.101.102.103", |_| false).await,
            Ok(UrlPolicy::Allowed { encrypted: true })
        );
    }

    #[test]
    fn the_source_address_comes_from_the_route() {
        assert_eq!(
            source_address(Ipv4Addr::LOCALHOST).unwrap(),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        );
        // A route that starts at an address outside the shared range is not a VPN.
        assert!(!via_vpn(Ipv4Addr::LOCALHOST));
    }

    #[test]
    fn document_url_appends_the_document_page() {
        let ai = InstanceKind::PaperlessAi;
        assert_eq!(
            document_url("https://paperless.example.com", ai, 42).as_deref(),
            Some("https://paperless.example.com/documents/42")
        );
        assert_eq!(
            document_url("http://nas.local:3000/", ai, 7).as_deref(),
            Some("http://nas.local:3000/documents/7")
        );
        // Behind a reverse proxy under a sub-path.
        assert_eq!(
            document_url("https://example.com/paperless-ai", ai, 7).as_deref(),
            Some("https://example.com/paperless-ai/documents/7")
        );
        assert_eq!(document_url("file:///etc/passwd", ai, 1), None);
        assert_eq!(document_url("javascript:alert(1)", ai, 1), None);
        assert_eq!(document_url("not a url", ai, 1), None);
    }

    #[test]
    fn document_url_opens_the_details_page_of_paperless_ngx() {
        let ngx = InstanceKind::PaperlessNgx;
        assert_eq!(
            document_url("https://ngx.example.com", ngx, 42).as_deref(),
            Some("https://ngx.example.com/documents/42/details")
        );
        assert_eq!(
            document_url("https://example.com/paperless/?x=1", ngx, 7).as_deref(),
            Some("https://example.com/paperless/documents/7/details")
        );
        assert_eq!(document_url("javascript:alert(1)", ngx, 1), None);
    }
}
