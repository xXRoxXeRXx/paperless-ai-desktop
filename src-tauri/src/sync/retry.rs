//! What the queue does when a call to the Instance does not get through (FR-26).
//!
//! - Network errors and 5xx: the file stays `pending` and is due again after a back-off of
//!   5 s, 30 s, 2 min, 10 min, then every 30 min; never a Failed Synchronization. The Instance
//!   counts as Offline and the runner waits with the same schedule.
//! - 429: every upload waits the `Retry-After` seconds; the file is not charged an attempt.
//! - `http://` to a host that is outside the user's network now: nothing is sent and no row
//!   changes; the runner looks again every minute.
//! - A proxy in front of the Instance answers instead of it, or the server wants a Client Certificate: no row changes; the runner looks again
//!   every five minutes.
//! - 401: the runner stops until the user signs in again; no row changes.
//! - Signed out while running: the run stops; no row changes.

use crate::instance::{CertificateProblem, InstanceError};
use std::time::Duration;

/// The back-off steps; the last one repeats.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(2 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(30 * 60),
];

/// The wait after a 429 without a `Retry-After` header.
pub const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(60);

/// The wait after a refused `http://` connection. Looking again only resolves the name.
pub const HTTP_REFUSED_DELAY: Duration = Duration::from_secs(60);

/// The wait after a proxy in front of the Instance refused a request, or the server a Client
/// Certificate.
pub const PROXY_REFUSED_DELAY: Duration = Duration::from_secs(5 * 60);

/// The wait before attempt number `failures + 1`, after `failures` failed attempts in a row
/// (counted from 1; 0 is treated as 1).
pub fn backoff(failures: u32) -> Duration {
    let index = usize::try_from(failures.saturating_sub(1)).unwrap_or(usize::MAX);
    BACKOFF[index.min(BACKOFF.len() - 1)]
}

/// How an error that stopped a run is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    /// Network error or 5xx: back off.
    Offline,
    /// 429: wait this long before any further upload.
    RateLimited(Duration),
    /// `http://` to a host outside the user's network: wait until it is local again.
    HttpRefused,
    /// A proxy in front of the Instance answered: look again later. Whether the credentials are
    /// still accepted is not known.
    ProxyRefused,
    /// The server in front of the Instance wants a Client Certificate it accepts: look again later.
    ClientCertificate(CertificateProblem),
    /// 401: wait for the user to sign in again.
    SignInRequired,
    /// The user signed out: the run ends; nothing is sent with the old credentials.
    SignedOut,
}

impl Interruption {
    /// `None` for errors that do not stop the queue (they become Failed Synchronizations).
    pub fn of(error: &InstanceError) -> Option<Self> {
        match error {
            InstanceError::Network(_) | InstanceError::Server { .. } => Some(Self::Offline),
            InstanceError::RateLimited { retry_after_secs } => Some(Self::RateLimited(
                retry_after_secs
                    .map(Duration::from_secs)
                    .unwrap_or(DEFAULT_RETRY_AFTER),
            )),
            InstanceError::HttpRefused { .. } => Some(Self::HttpRefused),
            InstanceError::ProxyRefused { .. } => Some(Self::ProxyRefused),
            InstanceError::ClientCertificate(problem) => Some(Self::ClientCertificate(*problem)),
            InstanceError::Unauthorized { .. } => Some(Self::SignInRequired),
            InstanceError::SignedOut => Some(Self::SignedOut),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_back_off_goes_5s_30s_2min_10min_then_30min() {
        let minutes = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(backoff(0), Duration::from_secs(5));
        assert_eq!(backoff(1), Duration::from_secs(5));
        assert_eq!(backoff(2), Duration::from_secs(30));
        assert_eq!(backoff(3), minutes(2));
        assert_eq!(backoff(4), minutes(10));
        assert_eq!(backoff(5), minutes(30));
        assert_eq!(backoff(6), minutes(30));
        assert_eq!(backoff(u32::MAX), minutes(30));
    }

    #[test]
    fn errors_map_to_interruptions() {
        assert_eq!(
            Interruption::of(&InstanceError::Network("down".into())),
            Some(Interruption::Offline)
        );
        assert_eq!(
            Interruption::of(&InstanceError::Server { status: 503 }),
            Some(Interruption::Offline)
        );
        assert_eq!(
            Interruption::of(&InstanceError::RateLimited {
                retry_after_secs: Some(12)
            }),
            Some(Interruption::RateLimited(Duration::from_secs(12)))
        );
        assert_eq!(
            Interruption::of(&InstanceError::RateLimited {
                retry_after_secs: None
            }),
            Some(Interruption::RateLimited(DEFAULT_RETRY_AFTER))
        );
        assert_eq!(
            Interruption::of(&InstanceError::Unauthorized {
                code: None,
                message: None
            }),
            Some(Interruption::SignInRequired)
        );
        assert_eq!(
            Interruption::of(&InstanceError::HttpRefused { host: "nas".into() }),
            Some(Interruption::HttpRefused)
        );
        assert_eq!(
            Interruption::of(&InstanceError::ProxyRefused { status: 302 }),
            Some(Interruption::ProxyRefused)
        );
        assert_eq!(
            Interruption::of(&InstanceError::SignedOut),
            Some(Interruption::SignedOut)
        );
        for error in [
            InstanceError::NotFound,
            InstanceError::Forbidden {
                code: None,
                message: None,
            },
            InstanceError::UnsupportedFile { reason: "x".into() },
            InstanceError::Other("x".into()),
        ] {
            assert_eq!(Interruption::of(&error), None, "{error:?}");
        }
    }
}
