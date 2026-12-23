//! The `accounts` table of the app database: the Accounts of the client. Everything else about an
//! Account lives in its own database (ADR-0006).

use super::now_ms;
use crate::instance::InstanceKind;
use sqlx::{FromRow, SqliteConnection, SqlitePool};

/// Who an Account is: one user of one Instance. No two Accounts share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity<'a> {
    pub kind: InstanceKind,
    /// The normalised Instance URL.
    pub instance_url: &'a str,
    /// The Instance's user id, as text.
    pub user_id: &'a str,
}

/// One entry of the Account list.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Account {
    /// Never reused; it names the Account's database file.
    pub id: i64,
    pub kind: InstanceKind,
    pub instance_url: String,
    pub user_id: String,
    /// The user's display name on the Instance, or the username when there is none.
    pub display_name: String,
    /// The Account Name; starts as the display name.
    pub name: String,
    /// Unix milliseconds.
    pub added_at: i64,
}

impl Account {
    pub fn identity(&self) -> Identity<'_> {
        Identity {
            kind: self.kind,
            instance_url: &self.instance_url,
            user_id: &self.user_id,
        }
    }
}

const COLUMNS: &str = "id, kind, instance_url, user_id, display_name, name, added_at";

/// Every Account, in the order they were added.
pub async fn list(pool: &SqlitePool) -> Result<Vec<Account>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {COLUMNS} FROM accounts ORDER BY id"))
        .fetch_all(pool)
        .await
}

/// Adds an Account; its Account Name starts as `display_name`. Fails when the identity is taken.
pub async fn insert(
    connection: &mut SqliteConnection,
    identity: Identity<'_>,
    display_name: &str,
) -> Result<Account, sqlx::Error> {
    sqlx::query_as(&format!(
        "INSERT INTO accounts (kind, instance_url, user_id, display_name, name, added_at) \
         VALUES (?1, ?2, ?3, ?4, ?4, ?5) RETURNING {COLUMNS}"
    ))
    .bind(identity.kind)
    .bind(identity.instance_url)
    .bind(identity.user_id)
    .bind(display_name)
    .bind(now_ms())
    .fetch_one(connection)
    .await
}

/// Stores the display name the Instance reports now. The Account Name stays.
pub async fn set_display_name(
    pool: &SqlitePool,
    id: i64,
    display_name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE accounts SET display_name = ? WHERE id = ?")
        .bind(display_name)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Stores the Account Name; an empty one becomes the display name. Answers the name as stored, or
/// `None` when there is no such Account.
pub async fn set_name(
    pool: &SqlitePool,
    id: i64,
    name: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE accounts SET name = CASE ?1 WHEN '' THEN display_name ELSE ?1 END \
         WHERE id = ?2 RETURNING name",
    )
    .bind(name.trim())
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Removes an Account whose sign-in could not be completed from the Account list.
pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM accounts WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_app_pool;

    const URL: &str = "https://paperless.example";

    fn anna() -> Identity<'static> {
        Identity {
            kind: InstanceKind::PaperlessAi,
            instance_url: URL,
            user_id: "1",
        }
    }

    async fn add(pool: &SqlitePool, identity: Identity<'_>) -> Result<Account, sqlx::Error> {
        let mut connection = pool.acquire().await?;
        insert(&mut connection, identity, "Anna").await
    }

    #[tokio::test]
    async fn stores_every_field_and_lists_in_the_order_added() {
        let pool = test_app_pool().await;
        assert!(list(&pool).await.unwrap().is_empty());
        let ngx = Identity {
            kind: InstanceKind::PaperlessNgx,
            ..anna()
        };
        let first = add(&pool, ngx).await.unwrap();
        let second = add(&pool, anna()).await.unwrap();

        assert_eq!(first.identity(), ngx);
        assert_eq!(first.display_name, "Anna");
        assert_eq!(first.name, "Anna");
        assert!(first.added_at > 0);
        assert_eq!(list(&pool).await.unwrap(), [first, second]);
    }

    #[tokio::test]
    async fn kind_url_and_user_are_unique_only_together() {
        let pool = test_app_pool().await;
        add(&pool, anna()).await.unwrap();
        assert!(add(&pool, anna()).await.is_err());
        for other in [
            Identity {
                kind: InstanceKind::PaperlessNgx,
                ..anna()
            },
            Identity {
                instance_url: "https://other.example",
                ..anna()
            },
            Identity {
                user_id: "2",
                ..anna()
            },
        ] {
            add(&pool, other).await.unwrap();
        }
    }

    #[tokio::test]
    async fn an_id_is_never_reused() {
        let pool = test_app_pool().await;
        let first = add(&pool, anna()).await.unwrap();
        sqlx::query("DELETE FROM accounts")
            .execute(&pool)
            .await
            .unwrap();
        let again = add(&pool, anna()).await.unwrap();
        assert!(again.id > first.id);
    }

    #[tokio::test]
    async fn a_new_display_name_keeps_the_account_name() {
        let pool = test_app_pool().await;
        let account = add(&pool, anna()).await.unwrap();
        set_display_name(&pool, account.id, "Anna Muster")
            .await
            .unwrap();
        let stored = list(&pool).await.unwrap().remove(0);
        assert_eq!(stored.display_name, "Anna Muster");
        assert_eq!(stored.name, "Anna");
    }

    #[tokio::test]
    async fn an_empty_account_name_becomes_the_display_name() {
        let pool = test_app_pool().await;
        let id = add(&pool, anna()).await.unwrap().id;
        for (entered, stored) in [("  Private ", "Private"), (" ", "Anna")] {
            let name = set_name(&pool, id, entered).await.unwrap();
            assert_eq!(name.as_deref(), Some(stored));
            assert_eq!(list(&pool).await.unwrap()[0].name, stored);
        }
        assert_eq!(set_name(&pool, id + 1, "Other").await.unwrap(), None);
    }
}
