# Paperless-AI Desktop

Desktop sync client (Windows, macOS, Linux) that uploads Local Files from Watched Folders one-way into an Instance: a Paperless-AI Instance (Built-in Archive) or a Paperless-ngx Instance. Tauri 2 + Rust backend (`src-tauri/`), SvelteKit + Svelte 5 + Tailwind 4 frontend (`src/`).

## Read before changing behaviour

- **Vocabulary**: [GLOSSARY.md](GLOSSARY.md). Name code, UI copy and commits with its terms (Instance, Watched Folder, Local File, Duplicate, Linked Document, Document Version, …).
- **Decisions**: [docs/adr/](docs/adr/). Read them before touching the Instance client, the stack, the local databases, or Duplicate and version handling.
- **Scope and acceptance criteria**: [docs/prd/multiple-accounts.md](docs/prd/multiple-accounts.md) (several Accounts side by side). [docs/prd/paperless-ngx-instance.md](docs/prd/paperless-ngx-instance.md) and [docs/prd/desktop-sync-client-v1.md](docs/prd/desktop-sync-client-v1.md) (both shipped) still apply where a newer PRD does not change them. Open work is in the GitHub issues.
- **Pitfalls, demo addresses, release**: [docs/development.md](docs/development.md).

## Invariants

- For one Account the app talks to exactly one API: a Paperless-AI Instance's `/api/*` (ADR-0001) or a Paperless-ngx Instance's `/api/*` with an API Token (ADR-0004). The only exception is ADR-0012 (identity provider, see below). Paperless-AI in Companion Mode is not supported; its users connect to the Paperless-ngx behind it.
- The app never deletes a Document, including a Duplicate Copy.
- Synchronization is read-only on disk: Local Files and folders stay byte-for-byte untouched, and a local deletion changes nothing on the Instance.
- The sync engine depends on the `InstanceClient` trait and is tested against `FakeInstance` for both kinds of Instance, never against HTTP.
- The frontend reaches the backend only through the desktop adapter (`src/lib/tauri/desktop-adapter.ts`). The fake adapter makes every screen runnable in a plain browser via `npm run dev`.
- Every visible string lives in `src/lib/i18n/`, one file per language with `en.json` as the source; the tray texts are in `src-tauri/src/tray.rs`, the title of the file manager entry in `src-tauri/macos/` and `src-tauri/linux/`. A new or changed string goes into all ten languages, with the words from `terms.md` ([how](docs/development.md#languages)).
- Installer and Microsoft Store package contain the same program; `store_package.rs` tells them apart at run time. The Store copy never updates itself and shares no folder or keyring entry with an installed app (ADR-0013).
- Colours come from the tokens ported from the Paperless-AI web UI (`src/app.css`).

## Instance facts that are easy to get wrong

**Both kinds**
- A redirect, or a 401 or 403 without the Instance's own JSON error body, comes from a reverse proxy (`InstanceError::ProxyRefused`, ADR-0009). It says nothing about the API Key or API Token.
- A server that asks for a Client Certificate or refuses one says so by a TLS alert or, as nginx, by a 400 page (`InstanceError::ClientCertificate`, ADR-0010). With TLS 1.3 the alert comes after the handshake and can be lost with the connection, so the client asks once more.

**Paperless-AI Instance**
- Minimum version: 4.9.0. `GET /api/session` → `archive.mode` is `builtin` (Built-in Archive, supported) or `paperless` (Companion Mode, refused).
- `Idempotency-Key` protects uploads to the Built-in Archive.
- Single sign-on for apps (from 4.10, `login.appSso`) returns to `io.github.xxroxxerxx.paperlessai:/oauth/callback`. Administrators enter this address, so it must never change (ADR-0011).

**Paperless-ngx Instance** (details and what still needs verifying against a real server: §3 of the Paperless-ngx PRD)
- Minimum version: 2.16 (API 9). Document Versions (`update_version/`) only from 3.0 (API 10). Request the API version in the `Accept` header (`version=9` or `10`); `X-Api-Version` / `X-Version` name the server's.
- Uploads (`post_document/`) answer only a task id; the outcome comes from `GET /api/tasks/?task_id=`. The task format differs between API 9 (`SUCCESS`, `related_document`) and API 10 (lowercase, `result_data`). This difference broke upstream PR #1087. Test against recorded fixtures.
- Checksums are MD5 on 2.x and SHA-256 on 3.x. The `checksum__iexact` filter matches only a Document's first upload.
- Paperless-ngx ≥ 3.0 keeps duplicates by default (a Duplicate Copy, flagged in `duplicate_documents`) unless `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`.
- Single sign-on for apps (from 3.0, `/api/auth/headless/`) runs at the identity provider the Instance names. That is the only other server the client talks to, only during sign-in, always over `https://`, and without Proxy Headers or Client Certificate (ADR-0012). Paperless-ngx takes only an `id_token` for its own client there.
- `POST /api/token/` trades username and password for the user's one API Token. Every refusal is a 400 told apart by its text (`MFA code is required`, `Invalid MFA code`); there is no ticket, so the code goes with the password again.
- There is no `Idempotency-Key` and no API to revoke a token. Since 3.5, a host outside `PAPERLESS_ALLOWED_HOSTS` answers 400.

Companion Mode is only detected: the connect check refuses it, and the start check (`SyncStatus::CompanionMode`) stops Synchronization for a stored Paperless-AI Account whose session now reports it.

## Reference code

Lymic (https://github.com/xXRoxXeRXx/lymic) is the blueprint for the watcher, queue, Watched Folders, tray, autostart, updater and CI. Before porting from it, clone it with `--depth 1` into a scratch directory outside this repo and read the original. The PRD's reuse map names the files.

## Done means

`npm run check`, `npm test`, `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` pass. For UI changes, the screen has also been checked in the browser, in light and dark mode, in English, German and one of the longer languages (French or Polish).
