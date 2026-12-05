//! Which Account the local Synchronization state belongs to: signing in to the same Account again
//! keeps the state, signing in to a different one asks first and then resets it.

use crate::account::AccountSummary;
use crate::db::account_binding::{self, AccountBinding};
use serde::Serialize;
use sqlx::SqlitePool;

/// How a signed-in Account relates to the bound one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingCheck {
    /// Nothing was bound yet; the Account is bound now.
    Created,
    /// The same Instance URL, user and kind of Instance: the state is kept.
    Kept,
    /// A different Account: the user decides whether to reset the state.
    Different { previous: AccountBinding },
}

/// The Account as the app starts with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AccountStatus {
    /// No Account in the keyring.
    SignedOut,
    SignedIn {
        account: AccountSummary,
    },
    /// An Account is in the keyring, but the local state belongs to another one: the user has not
    /// decided yet whether to reset it (or the app quit before they did).
    AccountChanged {
        account: AccountSummary,
    },
}

/// Compares `account` with the binding and binds it when nothing was bound yet.
pub async fn check_binding(
    pool: &SqlitePool,
    account: &AccountSummary,
) -> Result<BindingCheck, sqlx::Error> {
    match account_binding::get(pool).await? {
        None => {
            account_binding::set(pool, &binding_for(account)).await?;
            Ok(BindingCheck::Created)
        }
        Some(bound) if bound.matches(&account.instance_url, &account.user_id, account.kind) => {
            Ok(BindingCheck::Kept)
        }
        Some(previous) => Ok(BindingCheck::Different { previous }),
    }
}

/// The status of a signed-in `account`: signed in, or waiting for the reset decision.
pub async fn status_for(
    pool: &SqlitePool,
    account: AccountSummary,
) -> Result<AccountStatus, sqlx::Error> {
    Ok(match check_binding(pool, &account).await? {
        BindingCheck::Created | BindingCheck::Kept => AccountStatus::SignedIn { account },
        BindingCheck::Different { .. } => AccountStatus::AccountChanged { account },
    })
}

/// Forgets the Synchronization history of every Watched Folder and binds the state to `account`:
/// deletes all `local_files`, `remote_checksums` and Activity rows and the index cursor, in one
/// transaction.
/// Watched Folders and settings stay; every Local File is checked again.
pub async fn reset_sync_history(
    pool: &SqlitePool,
    account: &AccountSummary,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM local_files")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM remote_checksums")
        .execute(&mut *tx)
        .await?;
    crate::db::activity::clear(&mut *tx).await?;
    sqlx::query("UPDATE sync_state SET remote_index_synced_at = NULL WHERE id = 1")
        .execute(&mut *tx)
        .await?;
    account_binding::set(&mut *tx, &binding_for(account)).await?;
    tx.commit().await
}

fn binding_for(account: &AccountSummary) -> AccountBinding {
    AccountBinding {
        instance_url: account.instance_url.clone(),
        user_id: account.user_id.clone(),
        kind: account.kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::remote_checksums::{self, RemoteChecksum};
    use crate::db::{folders, local_files, sync_state, test_pool};
    use crate::instance::InstanceKind;
    use serde_json::json;

    fn account(url: &str, user_id: &str) -> AccountSummary {
        AccountSummary {
            kind: InstanceKind::PaperlessAi,
            instance_url: url.into(),
            user_id: user_id.into(),
            display_name: "Anna".into(),
        }
    }

    const URL: &str = "https://paperless.example.com";

    #[tokio::test]
    async fn the_first_sign_in_creates_the_binding() {
        let pool = test_pool().await;
        assert_eq!(
            check_binding(&pool, &account(URL, "1")).await.unwrap(),
            BindingCheck::Created
        );
        assert_eq!(
            account_binding::get(&pool).await.unwrap(),
            Some(AccountBinding {
                instance_url: URL.into(),
                user_id: "1".into(),
                kind: InstanceKind::PaperlessAi,
            })
        );
        assert_eq!(
            check_binding(&pool, &account(URL, "1")).await.unwrap(),
            BindingCheck::Kept
        );
    }

    #[tokio::test]
    async fn another_user_or_instance_is_a_different_account() {
        let pool = test_pool().await;
        check_binding(&pool, &account(URL, "1")).await.unwrap();

        for other in [account(URL, "2"), account("https://other.example", "1")] {
            assert_eq!(
                check_binding(&pool, &other).await.unwrap(),
                BindingCheck::Different {
                    previous: AccountBinding {
                        instance_url: URL.into(),
                        user_id: "1".into(),
                        kind: InstanceKind::PaperlessAi,
                    }
                }
            );
        }
        // Asking does not change the binding.
        assert_eq!(
            account_binding::get(&pool).await.unwrap().unwrap().user_id,
            "1"
        );
        assert_eq!(
            status_for(&pool, account(URL, "2")).await.unwrap(),
            AccountStatus::AccountChanged {
                account: account(URL, "2")
            }
        );
        assert_eq!(
            status_for(&pool, account(URL, "1")).await.unwrap(),
            AccountStatus::SignedIn {
                account: account(URL, "1")
            }
        );
    }

    #[tokio::test]
    async fn the_kind_alone_makes_a_different_account() {
        let pool = test_pool().await;
        check_binding(&pool, &account(URL, "1")).await.unwrap();

        let ngx = AccountSummary {
            kind: InstanceKind::PaperlessNgx,
            ..account(URL, "1")
        };
        assert!(matches!(
            check_binding(&pool, &ngx).await.unwrap(),
            BindingCheck::Different { .. }
        ));
        assert_eq!(
            status_for(&pool, ngx.clone()).await.unwrap(),
            AccountStatus::AccountChanged {
                account: ngx.clone()
            }
        );

        reset_sync_history(&pool, &ngx).await.unwrap();
        assert_eq!(
            account_binding::get(&pool).await.unwrap().unwrap().kind,
            InstanceKind::PaperlessNgx
        );
        assert_eq!(
            check_binding(&pool, &ngx).await.unwrap(),
            BindingCheck::Kept
        );
        assert!(matches!(
            check_binding(&pool, &account(URL, "1")).await.unwrap(),
            BindingCheck::Different { .. }
        ));
    }

    #[tokio::test]
    async fn reset_forgets_the_history_but_keeps_the_folders() {
        let pool = test_pool().await;
        check_binding(&pool, &account(URL, "1")).await.unwrap();
        let folder = folders::add_folder(&pool, "C:/Scans", None).await.unwrap();
        local_files::upsert_discovered(&pool, folder, "a.pdf", 10, 1)
            .await
            .unwrap();
        remote_checksums::upsert_many(
            &pool,
            &[RemoteChecksum {
                document_id: 7,
                sha256: Some("abc".into()),
                original_sha256: None,
                modified: "2026-01-01T00:00:00Z".into(),
            }],
        )
        .await
        .unwrap();
        sync_state::set_remote_index_synced_at(&pool, Some("2026-01-01T00:00:00Z"))
            .await
            .unwrap();

        crate::db::activity::record(
            &pool,
            crate::db::activity::NewActivity {
                kind: crate::db::activity::ActivityKind::Uploaded,
                folder_path: "/scans",
                relative_path: "a.pdf",
                document_id: Some(1),
                duplicate_copy_document_id: None,
                reason: None,
            },
        )
        .await
        .unwrap();

        reset_sync_history(&pool, &account(URL, "2")).await.unwrap();

        assert!(crate::db::activity::list(&pool).await.unwrap().is_empty());

        assert!(local_files::list_for_folder(&pool, folder)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            remote_checksums::find_document_by_sha256(&pool, "abc")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            sync_state::get(&pool).await.unwrap().remote_index_synced_at,
            None
        );
        assert_eq!(folders::get_folders(&pool).await.unwrap().len(), 1);
        assert_eq!(
            check_binding(&pool, &account(URL, "2")).await.unwrap(),
            BindingCheck::Kept
        );
    }

    #[test]
    fn status_serializes_for_the_frontend() {
        assert_eq!(
            serde_json::to_value(AccountStatus::SignedOut).unwrap(),
            json!({ "kind": "signedOut" })
        );
        assert_eq!(
            serde_json::to_value(AccountStatus::AccountChanged {
                account: account(URL, "2")
            })
            .unwrap(),
            json!({ "kind": "accountChanged", "account": { "kind": "paperlessAi", "instanceUrl": URL, "userId": "2", "displayName": "Anna" } })
        );
    }
}
