---
status: accepted
---

# One database file per Account

The client holds several Accounts that synchronize at the same time ([PRD](../prd/multiple-accounts.md)). Each Account gets its own SQLite file with its Watched Folders, Local Files, Activity, remote checksum index and pause state. A separate app database holds only the list of Accounts and the settings of the app itself. We chose this because the worst failure of this feature is a Local File reaching the wrong Instance, such as a private scan in the company archive: code that works for one Account holds only that Account's database, so a forgotten filter cannot mix two Accounts.

## Considered Options

- **One database with an `account_id` column.** Queries across Accounts are simple and there is one schema to migrate. But every query on Watched Folders, Local Files, checksums and Activity needs the right filter, and one that lacks it can upload to the wrong Instance without any error. Rejected.

## Consequences

- The per-Account tables and most of their queries stay as they were for a single Account, including the single-row `sync_state`.
- Row ids are unique only within one Account. Anything that leaves the backend (commands, events) names the Account as well.
- Schema migrations run once per Account file. An Account whose file cannot be opened must not keep the others from starting.
- Values across Accounts, such as the state in the tray, are combined in memory, not in SQL.
- Account Removal deletes a file instead of rows in many tables.
