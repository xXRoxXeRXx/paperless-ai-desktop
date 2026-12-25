//! Checking the Proxy Headers the user enters (ADR-0009): only what passes here is stored and sent.

use super::connection::{ConnectionSettings, ProxyHeader};
use serde::{Deserialize, Serialize};

/// Names the app or HTTP itself sets, in lower case. Names that start with one of
/// [`RESERVED_PREFIXES`] are reserved, too.
const RESERVED_NAMES: [&str; 18] = [
    "accept",
    "authorization",
    "connection",
    "cookie",
    "expect",
    "host",
    "http2-settings",
    "idempotency-key",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
    "range",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
    "x-api-key",
];

const RESERVED_PREFIXES: [&str; 2] = ["accept-", "content-"];

/// One row the user entered. No `Debug`: the value is a secret.
#[derive(Clone, Deserialize)]
pub struct EnteredHeader {
    pub name: String,
    /// `None` keeps the value stored for the Account: the window knows only its name.
    pub value: Option<String>,
}

/// What is wrong with a row, one per message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HeaderProblem {
    /// The name or the value is missing.
    Incomplete,
    /// Not a header name HTTP allows.
    InvalidName,
    /// The app or HTTP sets this header.
    ReservedName,
    /// An earlier row has the same name.
    DuplicateName,
    /// Not one line of visible ASCII.
    InvalidValue,
}

/// The first row that cannot be used, counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidProxyHeader {
    pub index: usize,
    pub problem: HeaderProblem,
}

/// The Proxy Headers for `address` from the rows the user entered; a row left empty is skipped.
///
/// A row without a value takes it from `stored`, but only for the address it was stored for: a
/// value never goes to another server.
pub fn resolve(
    entered: &[EnteredHeader],
    address: &str,
    stored: Option<&ConnectionSettings>,
) -> Result<Vec<ProxyHeader>, InvalidProxyHeader> {
    let stored = stored
        .filter(|stored| stored.address == address)
        .map(|stored| stored.secrets.proxy_headers.as_slice())
        .unwrap_or_default();
    let mut headers: Vec<ProxyHeader> = Vec::new();
    for (index, row) in entered.iter().enumerate() {
        let name = row.name.trim();
        let value = match &row.value {
            Some(value) => value.trim(),
            None => stored
                .iter()
                .find(|header| header.name.eq_ignore_ascii_case(name))
                .map_or("", |header| header.value.as_str()),
        };
        if name.is_empty() && value.is_empty() {
            continue;
        }
        let taken = |header: &ProxyHeader| header.name.eq_ignore_ascii_case(name);
        let problem = if name.is_empty() {
            Some(HeaderProblem::Incomplete)
        } else if !is_header_name(name) {
            Some(HeaderProblem::InvalidName)
        } else if is_reserved(name) {
            Some(HeaderProblem::ReservedName)
        } else if headers.iter().any(taken) {
            Some(HeaderProblem::DuplicateName)
        } else if value.is_empty() {
            Some(HeaderProblem::Incomplete)
        } else if !value.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
            Some(HeaderProblem::InvalidValue)
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(InvalidProxyHeader { index, problem });
        }
        headers.push(ProxyHeader {
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }
    Ok(headers)
}

/// A `token` of RFC 9110.
fn is_header_name(name: &str) -> bool {
    name.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

fn is_reserved(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    RESERVED_NAMES.contains(&name.as_str())
        || RESERVED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://paperless.example";

    fn row(name: &str, value: Option<&str>) -> EnteredHeader {
        EnteredHeader {
            name: name.into(),
            value: value.map(str::to_owned),
        }
    }

    fn header(name: &str, value: &str) -> ProxyHeader {
        ProxyHeader {
            name: name.into(),
            value: value.into(),
        }
    }

    fn problem_of(name: &str, value: &str) -> Option<HeaderProblem> {
        resolve(&[row(name, Some(value))], URL, None)
            .err()
            .map(|invalid| invalid.problem)
    }

    #[test]
    fn valid_rows_are_trimmed_and_empty_ones_skipped() {
        let headers = resolve(
            &[
                row(" X-Proxy-Auth ", Some(" Basic YTpi ")),
                row("", Some("  ")),
                row("CF-Access-Client-Id", Some("a b~!")),
            ],
            URL,
            None,
        );
        assert_eq!(
            headers,
            Ok(vec![
                header("X-Proxy-Auth", "Basic YTpi"),
                header("CF-Access-Client-Id", "a b~!"),
            ])
        );
    }

    #[test]
    fn names_the_app_or_http_sets_are_reserved() {
        for name in [
            "Authorization",
            "X-API-Key",
            "Accept",
            "Accept-Encoding",
            "Content-Type",
            "content-length",
            "Host",
            "Idempotency-Key",
            "User-Agent",
            "Cookie",
            "Proxy-Authorization",
            "TE",
            "Transfer-Encoding",
        ] {
            assert_eq!(
                problem_of(name, "x"),
                Some(HeaderProblem::ReservedName),
                "{name}"
            );
        }
        assert_eq!(problem_of("X-Authorization", "x"), None);
    }

    #[test]
    fn unusable_names_and_values_are_refused() {
        for name in ["X Proxy", "X-Proxy:", "X-Prüfung", "X\r\nHost"] {
            assert_eq!(
                problem_of(name, "x"),
                Some(HeaderProblem::InvalidName),
                "{name}"
            );
        }
        for value in ["a\nb", "a\r\nX-Other: b", "a\tb", "ü", "\u{7f}"] {
            assert_eq!(
                problem_of("X-Proxy", value),
                Some(HeaderProblem::InvalidValue),
                "{value:?}"
            );
        }
        assert_eq!(problem_of("X-Proxy", " "), Some(HeaderProblem::Incomplete));
        assert_eq!(problem_of("", "x"), Some(HeaderProblem::Incomplete));
    }

    #[test]
    fn the_problem_names_its_row() {
        let rows = [
            row("X-Proxy", Some("a")),
            row("", Some("")),
            row("x-proxy", Some("b")),
        ];
        assert_eq!(
            resolve(&rows, URL, None),
            Err(InvalidProxyHeader {
                index: 2,
                problem: HeaderProblem::DuplicateName
            })
        );
    }

    #[test]
    fn a_stored_value_is_kept_only_for_its_own_address() {
        let mut stored = ConnectionSettings::new(URL);
        stored.secrets.proxy_headers = vec![header("X-Proxy", "secret"), header("X-Old", "old")];
        let rows = [row("x-proxy", None), row("X-New", Some("new"))];
        assert_eq!(
            resolve(&rows, URL, Some(&stored)),
            Ok(vec![header("x-proxy", "secret"), header("X-New", "new")])
        );

        let missing = Err(InvalidProxyHeader {
            index: 0,
            problem: HeaderProblem::Incomplete,
        });
        assert_eq!(
            resolve(&rows, "https://elsewhere.example", Some(&stored)),
            missing
        );
        assert_eq!(resolve(&rows, URL, None), missing);
    }
}
