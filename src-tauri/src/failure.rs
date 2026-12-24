//! Why a Local File failed, or waits for a retry, as it is stored and shown.
//!
//! The app never stores a sentence of its own: it stores a [`FailureCode`], which the frontend
//! translates (`failure_<code>` in `en.json` / `de.json`). A message the Instance sent is kept as
//! it is, without a code. A technical detail (an OS error, the host name) may go with a code; it is
//! shown untranslated below the translated text.

use crate::instance::InstanceError;
use serde::{Deserialize, Serialize};

/// A reason the app gives itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "camelCase")]
#[sqlx(type_name = "TEXT", rename_all = "camelCase")]
pub enum FailureCode {
    /// The Instance refused the file and said nothing more.
    Rejected,
    /// The Instance could not store the file and said nothing more.
    StoreFailed,
    /// Paperless-ngx reported no outcome within a day.
    NoOutcome,
    /// Paperless-ngx cancelled the task.
    TaskRevoked,
    /// Paperless-ngx could not consume the file and said nothing more.
    ConsumeFailed,
    /// The Local File could not be read (detail: the OS error).
    Unreadable,
    /// A Sent File is no longer where it was sent from.
    Missing,
    /// The Instance could not be asked whether it holds the file (detail: the error).
    LookupFailed,
    /// The Instance could not be reached (detail: the error).
    Offline,
    /// The Instance refused access (detail: its message, if any).
    Forbidden,
    /// The Instance does not offer what the upload needs (detail: its message).
    NotSupported,
    /// Paperless-ngx refuses the host name of the address (detail: the host name).
    HostNotAllowed,
    /// The Instance is older than the app supports (detail: its version).
    VersionTooOld,
    /// Any other error (detail: the error).
    Unexpected,
}

/// Why a Local File failed: the Instance's own message, or a [`FailureCode`] with an optional
/// technical detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureReason {
    /// `None` when `detail` is the Instance's message (or the text an earlier version stored).
    pub code: Option<FailureCode>,
    pub detail: Option<String>,
}

impl FailureReason {
    /// A reason the app gives, without detail.
    pub fn code(code: FailureCode) -> Self {
        Self {
            code: Some(code),
            detail: None,
        }
    }

    /// A reason the app gives, with a technical detail shown as it is.
    pub fn with_detail(code: FailureCode, detail: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            detail: Some(detail.into()).filter(|detail: &String| !detail.trim().is_empty()),
        }
    }

    /// The Instance's own message, shown as it is.
    pub fn instance(message: impl Into<String>) -> Self {
        Self {
            code: None,
            detail: Some(message.into()),
        }
    }

    /// As stored in a `*_code` and a text column; `None` when neither is set.
    pub fn from_columns(code: Option<FailureCode>, detail: Option<String>) -> Option<Self> {
        (code.is_some() || detail.is_some()).then_some(Self { code, detail })
    }

    /// Why an upload failed with `error` (not a transient one; those are retried).
    pub fn of_error(error: &InstanceError) -> Self {
        match error {
            InstanceError::UnsupportedFile { reason } => Self::instance(reason.clone()),
            InstanceError::Forbidden { message, code } => Self {
                code: Some(FailureCode::Forbidden),
                detail: message.clone().or_else(|| code.clone()),
            },
            InstanceError::NotSupported(message) => {
                Self::with_detail(FailureCode::NotSupported, message.clone())
            }
            InstanceError::HostNotAllowed { host } => {
                Self::with_detail(FailureCode::HostNotAllowed, host.clone())
            }
            InstanceError::VersionTooOld { found } => {
                Self::with_detail(FailureCode::VersionTooOld, found.clone())
            }
            InstanceError::NgxVersionTooOld {
                version,
                api_version,
            } => Self::with_detail(
                FailureCode::VersionTooOld,
                version
                    .clone()
                    .unwrap_or_else(|| format!("API {api_version}")),
            ),
            InstanceError::Network(_) | InstanceError::Server { .. } => {
                Self::with_detail(FailureCode::Offline, error.to_string())
            }
            other => Self::with_detail(FailureCode::Unexpected, other.to_string()),
        }
    }
}

impl std::fmt::Display for FailureReason {
    /// For the log: the code and the detail.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.code, &self.detail) {
            (Some(code), Some(detail)) => write!(f, "{code:?}: {detail}"),
            (Some(code), None) => write!(f, "{code:?}"),
            (None, Some(detail)) => f.write_str(detail),
            (None, None) => f.write_str("no reason given"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_instance_message_is_kept_and_the_app_gives_codes() {
        assert_eq!(
            FailureReason::of_error(&InstanceError::UnsupportedFile {
                reason: "Dateityp nicht unterstützt".into()
            }),
            FailureReason::instance("Dateityp nicht unterstützt")
        );
        assert_eq!(
            FailureReason::of_error(&InstanceError::HostNotAllowed {
                host: "nas.example".into()
            }),
            FailureReason::with_detail(FailureCode::HostNotAllowed, "nas.example")
        );
        assert_eq!(
            FailureReason::of_error(&InstanceError::Forbidden {
                code: None,
                message: None
            }),
            FailureReason::code(FailureCode::Forbidden)
        );
        assert_eq!(
            FailureReason::with_detail(FailureCode::Unreadable, "  "),
            FailureReason::code(FailureCode::Unreadable),
            "an empty detail is none"
        );
        assert_eq!(FailureReason::from_columns(None, None), None);
    }

    #[test]
    fn codes_are_camel_case_for_the_frontend() {
        assert_eq!(
            serde_json::to_value(FailureReason::with_detail(FailureCode::NoOutcome, "x")).unwrap(),
            serde_json::json!({"code": "noOutcome", "detail": "x"})
        );
    }
}
