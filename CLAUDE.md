# Paperless-AI Desktop

Desktop sync client (Windows, macOS, Linux) that uploads Local Files from Watched Folders one-way into a Paperless-AI Instance. Tauri 2 + Rust backend (`src-tauri/`), SvelteKit + Svelte 5 + Tailwind 4 frontend (`src/`).

## Read before changing behaviour

- **Vocabulary**: [GLOSSARY.md](GLOSSARY.md). Name code, UI copy and commits with its terms (Instance, Watched Folder, Local File, Duplicate, Linked Document, Document Version, …).
- **Decisions**: [docs/adr/](docs/adr/). Read them before touching the Instance client, the stack, or Duplicate and version handling.
- **Scope and acceptance criteria**: [tasks/prd-desktop-sync-client-v1.md](tasks/prd-desktop-sync-client-v1.md). The same work split into stories is in [prd.json](prd.json). Notes from earlier stories are in [progress.txt](progress.txt).

## Invariants

- The app talks only to the Paperless-AI `/api/*`. Paperless-ngx is reached only through the Instance (ADR-0001).
- Synchronization is read-only on disk: Local Files and folders stay byte-for-byte untouched, and a local deletion changes nothing on the Instance.
- The sync engine depends on the `InstanceClient` trait and is tested against `FakeInstance`, never against HTTP.
- The frontend reaches the backend only through the desktop adapter (`src/lib/tauri/desktop-adapter.ts`). The fake adapter makes every screen runnable in a plain browser via `npm run dev`.
- Every visible string lives in `src/lib/i18n/en.json` and `de.json`.
- Colours come from the tokens ported from the Paperless-AI web UI (`src/app.css`).

## Instance facts that are easy to get wrong

- Minimum Paperless-AI version: 4.9.0. There are two archive modes, from `GET /api/session` → `archive.mode`: `builtin` (Built-in Archive) and `paperless` (Companion Mode).
- The checksum fields `sha256` / `original_sha256` are `null` in Companion Mode (clusterzx/paperless-ai#1080).
- An upload in Companion Mode answers `forwarded` with no document id. `/api/intake` refuses in that mode (#1081).
- Document Versions exist only in the Built-in Archive (#1082).
- `Idempotency-Key` protects only the Built-in Archive.
- Paperless-ngx ≥ 3.0 keeps duplicates by default unless `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`.

## Reference code

Lymic (https://github.com/xXRoxXeRXx/lymic) is the blueprint for the watcher, queue, Watched Folders, tray, autostart, updater and CI. Before porting from it, clone it with `--depth 1` into a scratch directory outside this repo and read the original. The PRD's reuse map names the files.

## Done means

`npm run check`, `npm test`, `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` pass. For UI changes, the screen has also been checked in the browser, in light and dark mode, German and English.
