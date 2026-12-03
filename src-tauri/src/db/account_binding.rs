//! The single-row `account_binding` table: which Account the local Synchronization state belongs
//! to, so signing in to another Account can be detected.

use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AccountBinding {
    /// The normalised Instance URL.
    pub instance_url: String,
    /// The user on the Instance, as `/api/session` identifies them.
    pub user_id: String,
}

impl AccountBinding {
    /// Whether this binding names the same Account.
    pub fn matches(&self, instance_url: &str, user_id: &str) -> bool {
        self.instance_url == instance_url && self.user_id == user_id
    }
}

/// The bound Account, or `None` before the first sign-in.
pub async fn get(pool: &SqlitePool) -> Result<Option<AccountBinding>, sqlx::Error> {
    sqlx::query_as::<_, AccountBinding>(
        "SELECT instance_url, user_id FROM account_binding WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
}

/// Binds the local state to an Account, replacing any earlier binding.
pub async fn set(pool: &SqlitePool, binding: &AccountBinding) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO account_binding (id, instance_url, user_id) VALUES (1, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET instance_url = excluded.instance_url, user_id = excluded.user_id",
    )
    .bind(&binding.instance_url)
    .bind(&binding.user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn clear(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM account_binding")
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn binding(url: &str, user: &str) -> AccountBinding {
        AccountBinding {
            instance_url: url.into(),
            user_id: user.into(),
        }
    }

    #[tokio::test]
    async fn is_empty_before_the_first_sign_in() {
        let pool = test_pool().await;
        assert_eq!(get(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn set_replaces_and_clear_removes() {
        let pool = test_pool().await;
        set(&pool, &binding("https://a.example", "anna"))
            .await
            .unwrap();
        set(&pool, &binding("https://b.example", "ben"))
            .await
            .unwrap();
        assert_eq!(
            get(&pool).await.unwrap(),
            Some(binding("https://b.example", "ben"))
        );
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM account_binding")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);

        clear(&pool).await.unwrap();
        assert_eq!(get(&pool).await.unwrap(), None);
    }

    #[test]
    fn matches_compares_instance_and_user() {
        let bound = binding("https://a.example", "anna");
        assert!(bound.matches("https://a.example", "anna"));
        assert!(!bound.matches("https://a.example", "ben"));
        assert!(!bound.matches("https://b.example", "anna"));
    }
}
