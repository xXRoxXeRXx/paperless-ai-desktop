use super::client_certificate::CertificateProblem;

/// Why a call to the Instance failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstanceError {
    /// The Instance could not be reached (DNS, connection, TLS, timeout).
    #[error("the Instance cannot be reached: {0}")]
    Network(String),
    /// 401: wrong credentials, an expired two-factor ticket, or a revoked API Key. `code` is the
    /// Instance's error code, e.g. `ticket_expired` or `second_factor`.
    #[error("not authorised{}", detail(.code, .message))]
    Unauthorized {
        code: Option<String>,
        message: Option<String>,
    },
    /// 403: missing scope, disabled Account, or `password_login_disabled`.
    #[error("forbidden{}", detail(.code, .message))]
    Forbidden {
        code: Option<String>,
        message: Option<String>,
    },
    /// 404, e.g. the Linked Document was deleted.
    #[error("not found")]
    NotFound,
    /// 409 `not_supported_by_backend` (Paperless-AI) or a Paperless-ngx below 3.0: the Instance does
    /// not offer this, e.g. Document Versions.
    #[error("not supported by this archive: {0}")]
    NotSupported(String),
    /// 415: the Instance does not accept this kind of file.
    #[error("unsupported file: {reason}")]
    UnsupportedFile { reason: String },
    /// 429, with the `Retry-After` header when the Instance sent one.
    #[error("rate limited")]
    RateLimited { retry_after_secs: Option<u64> },
    /// 5xx.
    #[error("server error {status}")]
    Server { status: u16 },
    /// The Instance runs a Paperless-AI version older than the minimum.
    #[error("Paperless-AI {found} is too old")]
    VersionTooOld { found: String },
    /// The Paperless-ngx server speaks an API older than 9 (Paperless-ngx 2.16).
    #[error("Paperless-ngx {} (API {api_version}) is too old: 2.16 or newer is required", .version.as_deref().unwrap_or("?"))]
    NgxVersionTooOld {
        api_version: u32,
        version: Option<String>,
    },
    /// Paperless-ngx refused the host name of the address (HTTP 400, Django's host check): it is
    /// missing from `PAPERLESS_ALLOWED_HOSTS` (enforced since Paperless-ngx 3.5).
    #[error(
        "Paperless-ngx does not accept the host name {host}: add it to PAPERLESS_ALLOWED_HOSTS"
    )]
    HostNotAllowed { host: String },
    /// Plain `http://`, and `host` is outside the user's network now: the call was not sent.
    #[error("not sent: {host} is outside the local network and the address is not encrypted")]
    HttpRefused { host: String },
    /// A redirect, or a 401 or 403 that does not come from the Instance: a reverse proxy or its
    /// sign-in page answered. It says nothing about the API Key or API Token.
    #[error("a proxy in front of the Instance did not let the request through (status {status})")]
    ProxyRefused { status: u16 },
    /// The server in front of the Instance lets in only clients with a Client Certificate it accepts. It
    /// says nothing about the API Key or API Token.
    #[error("the server wants a Client Certificate it accepts (here: {0:?})")]
    ClientCertificate(CertificateProblem),
    /// Paperless-ngx has no tag with the id an upload named (HTTP 400): it was deleted since it was
    /// looked up. Nothing was stored.
    #[error("the tag does not exist")]
    UnknownTag,
    /// An upload failed before the file was sent, so the Instance cannot hold it because of this
    /// call.
    #[error("{0}")]
    NotSent(Box<InstanceError>),
    /// The Account was signed out while Synchronization ran: the call was not sent.
    #[error("signed out: the call was not sent")]
    SignedOut,
    /// Any other answer the client cannot use.
    #[error("{0}")]
    Other(String),
}

impl InstanceError {
    /// Whether trying the same call again later can succeed without the user doing anything.
    pub fn is_transient(&self) -> bool {
        if let InstanceError::NotSent(error) = self {
            return error.is_transient();
        }
        matches!(
            self,
            InstanceError::Network(_)
                | InstanceError::HttpRefused { .. }
                | InstanceError::ProxyRefused { .. }
                | InstanceError::ClientCertificate(_)
                | InstanceError::RateLimited { .. }
                | InstanceError::Server { .. }
        )
    }

    /// Whether an upload that ended like this cannot have reached the Instance: it was not sent, or
    /// something in front of the Instance refused it.
    pub fn never_arrived(&self) -> bool {
        matches!(
            self,
            InstanceError::NotSent(_)
                | InstanceError::HttpRefused { .. }
                | InstanceError::ProxyRefused { .. }
                | InstanceError::ClientCertificate(_)
        )
    }

    /// The Instance's error code, for 401 and 403.
    pub fn code(&self) -> Option<&str> {
        match self {
            InstanceError::Unauthorized { code, .. } | InstanceError::Forbidden { code, .. } => {
                code.as_deref()
            }
            _ => None,
        }
    }
}

fn detail(code: &Option<String>, message: &Option<String>) -> String {
    match (code, message) {
        (_, Some(message)) => format!(": {message}"),
        (Some(code), None) => format!(" ({code})"),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_network_rate_limit_and_server_errors_are_transient() {
        assert!(InstanceError::Network("down".into()).is_transient());
        assert!(InstanceError::HttpRefused { host: "nas".into() }.is_transient());
        assert!(InstanceError::ProxyRefused { status: 302 }.is_transient());
        assert!(InstanceError::ClientCertificate(CertificateProblem::Missing).is_transient());
        assert!(InstanceError::RateLimited {
            retry_after_secs: Some(5)
        }
        .is_transient());
        assert!(InstanceError::Server { status: 503 }.is_transient());
        assert!(!InstanceError::NotFound.is_transient());
        assert!(!InstanceError::UnsupportedFile { reason: "x".into() }.is_transient());
        assert!(!InstanceError::Unauthorized {
            code: None,
            message: None
        }
        .is_transient());
    }

    #[test]
    fn messages_show_the_server_message_or_code() {
        let forbidden = InstanceError::Forbidden {
            code: Some("password_login_disabled".into()),
            message: Some("Signing in with a password is switched off".into()),
        };
        assert_eq!(
            forbidden.to_string(),
            "forbidden: Signing in with a password is switched off"
        );
        assert_eq!(forbidden.code(), Some("password_login_disabled"));

        let expired = InstanceError::Unauthorized {
            code: Some("ticket_expired".into()),
            message: None,
        };
        assert_eq!(expired.to_string(), "not authorised (ticket_expired)");
        assert_eq!(InstanceError::NotFound.code(), None);
    }
}
