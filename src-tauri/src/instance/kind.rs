//! Which kind of Instance an Account belongs to (ADR-0004).

use serde::{Deserialize, Serialize};

/// The kind of Instance: a Paperless-AI Instance (Built-in Archive, `/api/*` with an API Key) or a
/// Paperless-ngx Instance (its REST API with an API Token).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "camelCase")]
#[sqlx(type_name = "TEXT", rename_all = "camelCase")]
pub enum InstanceKind {
    /// Also the kind of every Account stored before the kind existed (v1).
    #[default]
    PaperlessAi,
    PaperlessNgx,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_camel_case() {
        assert_eq!(
            serde_json::to_value(InstanceKind::PaperlessAi).unwrap(),
            serde_json::json!("paperlessAi")
        );
        assert_eq!(
            serde_json::to_value(InstanceKind::PaperlessNgx).unwrap(),
            serde_json::json!("paperlessNgx")
        );
        let read: InstanceKind = serde_json::from_str("\"paperlessNgx\"").unwrap();
        assert_eq!(read, InstanceKind::PaperlessNgx);
    }
}
