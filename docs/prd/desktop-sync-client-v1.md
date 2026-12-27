# PRD: Paperless-AI Desktop — Sync Client v1

> **Done and partly superseded.** All stories shipped (0.2.0). Companion Mode is replaced by direct Paperless-ngx Instances: see [ADR-0004](../adr/0004-paperless-ngx-directly-instead-of-companion-mode.md) and [paperless-ngx-instance.md](paperless-ngx-instance.md). Everything else here still applies.

## 1. Introduction

Paperless-AI Desktop is a cross-platform desktop app (Windows, macOS, Linux) that brings local documents into a user's Paperless-AI archive. The user picks one or more **Watched Folders**. The app finds every supported **Local File** in them, keeps watching for new and changed files, and uploads each one to the **Instance** (the user's Paperless-AI server) as a **Document**. A file the Instance already holds is a **Duplicate** and is not uploaded again.

Synchronization is **one-way** (local → Instance) and **never changes, moves or deletes Local Files**. The app runs in the system tray and starts with the operating system.

The app is modelled on **Lymic** (github.com/xXRoxXeRXx/lymic), the author's Immich desktop client, which solves the same problem for photos. Its sync building blocks are reused, adapted to Paperless-AI.

**Read first:**

- [GLOSSARY.md](../../GLOSSARY.md): every capitalised term in this PRD (Instance, Built-in Archive, Companion Mode, Account, API Key, Document, Library, Local File, Linked Document, Document Version, Duplicate, Watched Folder, Synchronization, Queued Synchronization, Failed Synchronization). Use these words in code, UI copy and commits.
- [ADR-0001](../adr/0001-talk-only-to-paperless-ai-api.md): the app talks **only** to the Paperless-AI API, never to Paperless-ngx.
- [ADR-0002](../adr/0002-tauri-stack-modelled-on-lymic.md): Tauri 2 + Rust + SvelteKit, modelled on Lymic.
- [ADR-0003](../adr/0003-changed-local-files-and-companion-mode-outcomes.md): Duplicate detection, changed files, Companion Mode behaviour.
- Upstream issues this PRD works around: clusterzx/paperless-ai#1080, #1081, #1082.

## 2. Goals

- A user can connect to a Paperless-AI ≥ 4.9.0 Instance (Built-in Archive or Companion Mode) and sign in, including two-factor authentication, in under two minutes.
- Every supported Local File in every Watched Folder ends up as a Document, a Duplicate or a Failed Synchronization with a readable reason. Nothing is silently skipped.
- In the Built-in Archive, a Local File that is already in the archive is never uploaded (checked before upload by SHA-256).
- In both modes, the app never uploads the same Local File content twice by itself, including after crashes, network drops and restarts.
- The app survives a crash or forced shutdown mid-sync without losing or duplicating work.
- Installers for Windows (NSIS), macOS (dmg) and Linux (deb, AppImage) are built by CI, and installed apps update themselves through signed updates.
- The UI looks like the Paperless-AI web UI and is available in German and English.

## 3. Reuse map

| Area | Take from | Notes |
|---|---|---|
| Project layout, Tauri config, CI, packaging | Lymic: `src-tauri/`, `.github/workflows/release.yml`, `tauri.conf.json` | Drop MSIX, Snap, Homebrew, AUR (non-goal). |
| File watcher, debounce, rescan | Lymic: `src-tauri/src/watcher/` | Swap media file filters for document types. |
| Watched Folder registration, overlap checks, Exclusion Patterns, removable drives | Lymic: `src-tauri/src/watched_folders/`, `removable/` | Rename nothing that already matches the glossary. |
| Durable queue, pause/resume, crash recovery, progress | Lymic: `src-tauri/src/sync/` (`queue_runner.rs`, `lifecycle.rs`, `retry.rs`, `progress.rs`, `reporter.rs`), `src-tauri/src/db/` | `sync/processor.rs` imports `ImmichClient` directly. Here it must use the `InstanceClient` trait (FR-30). |
| Keyring, tray, autostart, updater, locale | Lymic: `src-tauri/src/auth.rs`, `app/tray.rs`, `app/autostart.rs`, `app/locale.rs`, `UpdateDialog.svelte` | Different keyring service name. |
| UI controller pattern, desktop adapter | Lymic: `src/lib/controllers/*-controller.svelte.ts`, `src/lib/tauri/desktop-adapter.ts` | Keep controllers testable without Tauri. |
| API contract, login flow, wording | Paperless-AI mobile app (github.com/xXRoxXeRXx/paperless-ai-app): `lib/core/instance/`, `GLOSSARY.md`, ARB files | Contract and words only, no code (ADR-0002). |
| Design tokens, font, accents | Paperless-AI web UI: `src/web/styles.css` (clusterzx/paperless-ai) | Port the CSS variables 1:1. |

## 4. User Stories

Stories are ordered by dependency. Every story also requires: **`svelte-check`, `vitest`, `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` pass.** For stories that change the UI, **run the app (`npm run tauri dev`) and check the screen in light and dark mode, in German and English.**

### Foundation

#### US-001: Project scaffold
**Description:** As a developer, I need a working Tauri 2 + SvelteKit + Tailwind 4 project with Lymic's structure, so all later stories have a place to go.

**Acceptance Criteria:**
- [ ] Tauri 2 app with a Rust backend in `src-tauri/` and a SvelteKit (Svelte 5 runes, adapter-static, TypeScript) frontend in `src/`.
- [ ] Product name "Paperless-AI Desktop", identifier `io.github.xxroxxerxx.paperless-ai-desktop`.
- [ ] Desktop adapter interface (`src/lib/tauri/desktop-adapter.ts`) plus a fake for tests, as in Lymic.
- [ ] CI workflow runs svelte-check, vitest, cargo fmt, clippy `-D warnings` and cargo test on Windows, macOS and Linux for every push and PR.
- [ ] `npm run tauri dev` opens an empty window on Windows.

#### US-002: Design tokens and theme
**Description:** As a user, I want the app to look like the Paperless-AI web UI so it feels like the same product.

**Acceptance Criteria:**
- [ ] All CSS variables from Paperless-AI `src/web/styles.css` are ported: surfaces, text, borders, status colours, shadows, and the accents (iris as default, plus blue, green, orange), each for light and dark.
- [ ] The Geist variable font is bundled (no network font loading).
- [ ] Theme setting: System (default), Light, Dark. Accent setting: the accents above. Both persist across restarts.
- [ ] A small token preview page (dev builds only) shows every surface, text colour and accent.

#### US-003: Internationalisation
**Description:** As a user, I want the UI in German or English.

**Acceptance Criteria:**
- [ ] svelte-i18n with `en.json` (source) and `de.json`. Every visible string comes from these files.
- [ ] Language setting: System (default), Deutsch, English. It persists.
- [ ] Tray menu texts come from the Rust locale module and follow the same setting.
- [ ] A vitest test fails if `de.json` is missing a key that `en.json` has.
- [ ] German UI copy uses the German glossary words consistently (e.g. "Überwachter Ordner", "Duplikat"). Record the chosen German words for each glossary term in `src/lib/i18n/terms.md`.

#### US-004: Local database
**Description:** As a developer, I need durable local state so Synchronization survives restarts and crashes.

**Acceptance Criteria:**
- [ ] SQLite via sqlx with versioned migrations in `src-tauri/migrations/`.
- [ ] Tables (names may differ, contents may not):
  - `app_settings` (key/value)
  - `watched_folders`: id, path, volume id + relative path for removable drives, Exclusion Patterns (JSON), added_at
  - `local_files`: id, watched_folder_id, relative path, size, mtime, sha256, state (`pending` / `synchronized` / `duplicate` / `failed`), linked_document_id (nullable), last_uploaded_sha256, failure_reason, attempts, updated_at
  - `remote_checksums`: document_id, sha256, original_sha256, modified (Built-in Archive only)
  - `sync_state`: running / paused, last remote sync cursor or timestamp
  - `account_binding`: instance URL + user id that the local state belongs to
- [ ] Every DB module has unit tests with an in-memory database.

#### US-005: Instance client
**Description:** As a developer, I need one typed client for the Paperless-AI API behind a trait, so the sync engine can be tested without a server.

**Acceptance Criteria:**
- [ ] Rust trait `InstanceClient` with methods for: get session, sign in, sign out, upload file, upload Document Version, list documents (cursor-paged, with `modifiedFrom`), list document ids.
- [ ] `reqwest` implementation: sends the API Key as `x-api-key`; sets a `User-Agent` of `Paperless-AI-Desktop/<version>`; does not follow redirects; never logs the API Key or file contents.
- [ ] Error type distinguishes: network unreachable, unauthorised (401), forbidden/missing scope (403), not found (404), unsupported file (415), rate limited (429 with `Retry-After`), server error (5xx), and version too old.
- [ ] A `FakeInstance` implementing the trait supports both archive modes and is used by all sync tests.

### Account

#### US-006: Connect to an Instance
**Description:** As a user, I want to enter my Paperless-AI address and immediately learn whether the app can work with it.

**Acceptance Criteria:**
- [ ] The user enters a URL. The app normalises it: trims spaces, adds `https://` when no scheme is given, removes a trailing `/`.
- [ ] `http://` is accepted only for `localhost`, loopback, private, link-local and shared (CGNAT, used by VPNs such as Tailscale) addresses (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `100.64.0.0/10`, `fc00::/7`, `fe80::/10`), single-label host names and `*.local` / `*.lan` / `*.home.arpa`. For these the main window permanently shows a "Not encrypted" note. Any other `http://` address is refused with "Use https:// for addresses outside your home network or VPN". Host names are resolved, and the check uses the resolved addresses: one local address is enough, and the app connects only to the local ones. An address in `100.64.0.0/10` counts only while the system reaches it from an address of its own in that range (VPN connected), checked at each new connection.
- [ ] The app calls `GET /api/session` (public endpoint) and shows one of:
  - "Connected: Built-in Archive" or "Connected: Companion Mode (Paperless-ngx)", from `archive.mode`;
  - "Paperless-AI 4.9.0 or newer is required (found X)" when `version` < 4.9.0;
  - "The archive of this Instance is not set up yet" when `archive` is `null`;
  - "No Paperless-AI found at this address" for any other answer or a network error.
- [ ] The sign-in form is shown only after a successful check.
- [ ] Verify in the running app against a real or fake Instance.

#### US-007: Sign in with password and two-factor authentication
**Description:** As a user, I want to sign in with my Paperless-AI username and password, so the app gets its own API Key and never stores my password.

**Acceptance Criteria:**
- [ ] Form fields: username, password, device name (prefilled with `Paperless-AI Desktop (<host name>)`, max 60 characters; the host name is shortened to fit).
- [ ] The app sends `POST /api/auth/token` with `{ username, password, deviceName, scopes: ["read", "write", "upload"] }`.
- [ ] If the answer is `{ twoFactor: true, ticket }`, the app shows a code field and sends `{ ticket, code }`. On `ticket_expired` it returns to the password step with a message.
- [ ] On `403 password_login_disabled` the app shows the server's message and offers a second sign-in mode: paste an API Key directly. The app then validates the key with an authenticated request before saving it.
- [ ] On success the API Key, Instance URL and user id are stored in the OS keyring (service `paperless-ai-desktop`, entry `account`). The password is never written anywhere.
- [ ] The main window shows the signed-in user's display name (or username) and the Instance URL.
- [ ] Verify in the running app, including the 2FA path.

#### US-008: Sign out and switch Account
**Description:** As a user, I want to sign out, and I want the app to keep my sync history if I sign in to the same Account again.

**Acceptance Criteria:**
- [ ] Sign out calls `DELETE /api/auth/token` (best effort: also works offline) and removes the keyring entry.
- [ ] Synchronization stops; Watched Folders and `local_files` are kept.
- [ ] On the next sign-in, if Instance URL and user id match `account_binding`, Synchronization resumes with the kept state.
- [ ] If they differ, the app asks: "This is a different Account. Reset the sync history of all Watched Folders?" On confirm, all `local_files` and `remote_checksums` rows are deleted and every Local File is checked again. On cancel, sign-in is aborted.
- [ ] When any request answers 401, the app stops Synchronization, keeps all state and shows "Please sign in again".

### Watched Folders

#### US-009: Add and remove Watched Folders
**Description:** As a user, I want to choose several local folders whose documents go into Paperless-AI.

**Acceptance Criteria:**
- [ ] "Add folder" opens the native folder picker. A folder that is inside, or contains, an existing Watched Folder is refused with a message (port Lymic's overlap check).
- [ ] In **Companion Mode**, before the folder is added, a dialog explains: "Files that are already in your archive will be added again; Paperless-ngx marks them as duplicates. To prevent this, set `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` in Paperless-ngx." Buttons: "Add anyway" / "Cancel". The dialog has a "Don't show again" checkbox.
- [ ] The list shows each folder with its path. Progress is in the status panel, Failed Synchronizations are under Problems, and single files are in the Activity, so the list has no counts.
- [ ] "Remove" asks for confirmation, cancels that folder's queued work, deletes its `local_files` rows, and **does not touch any Document or any Local File**.
- [ ] Verify in the running app.

#### US-010: Exclusion Patterns
**Description:** As a user, I want to exclude sub-folders or file patterns (e.g. `**/tmp/**`, `*.draft.pdf`) from a Watched Folder.

**Acceptance Criteria:**
- [ ] Each Watched Folder has an editable list of glob patterns (port Lymic's Exclusion Patterns).
- [ ] Hidden files, temporary files (`~$*`, `*.tmp`, `*.part`, `.DS_Store`, `Thumbs.db`) are always excluded.
- [ ] Changing patterns triggers a rescan of that folder. Files that become excluded stay as they are on the Instance.
- [ ] Unit tests cover matching on Windows and POSIX paths.

#### US-011: Watched Folders on removable drives
**Description:** As a user, I want a folder on a USB drive to keep working when the drive letter or mount point changes.

**Acceptance Criteria:**
- [ ] Port Lymic's Removable Watched Folder logic (volume id + relative path). Detection works on Windows, as in Lymic; on macOS and Linux it works the same as a normal Watched Folder.
- [ ] A Watched Folder that is not available is shown as "Not available" and checked again every 30 seconds. No Failed Synchronizations are created for it.

### Synchronization

#### US-012: Discover Local Files
**Description:** As a user, I want new and changed files to be picked up automatically, without restarting the app.

**Acceptance Criteria:**
- [ ] At start and when a Watched Folder is added, the folder is scanned recursively.
- [ ] A file watcher (`notify`) reacts to create and modify events. Events are batched until 2 seconds pass without new events. Overflowing or ambiguous events trigger a full rescan of that folder. Delete and rename-away events are ignored (FR-12).
- [ ] A file is only processed once its size and mtime have not changed for 2 seconds, so files that are still being written (e.g. by a scanner) are not uploaded half-finished.
- [ ] Only supported types are discovered (FR-10, FR-11). Other files are ignored silently, not shown as failed.

#### US-013: Hash Local Files
**Description:** As a developer, I need the SHA-256 of every Local File to detect Duplicates and changes.

**Acceptance Criteria:**
- [ ] SHA-256 is computed by streaming the file (never loading it fully into memory), with up to 4 files in parallel.
- [ ] A stored hash is reused when size and mtime are unchanged.
- [ ] A test with a 500 MB file keeps memory use below 100 MB.

#### US-014: Remote checksum index (Built-in Archive)
**Description:** As a user with a Built-in Archive, I want files that are already in my archive to be recognised without uploading them.

**Acceptance Criteria:**
- [ ] Only in Built-in Archive mode. In Companion Mode this story does nothing (checksums are `null` there, see #1080).
- [ ] The index covers **all Documents the API Key can read, in every Library**, with no Library filter (FR-20).
- [ ] First run: page through `GET /api/documents?limit=250&cursor=…&count=false` and store `id`, `sha256`, `original_sha256` and `modified` for every Document.
- [ ] Later runs: fetch only `GET /api/documents?modifiedFrom=<last run>`, paged; then call `GET /api/documents/ids` and delete rows for ids that are gone.
- [ ] The index is refreshed before each full scan and at most every 10 minutes while running.
- [ ] Test: 3,000 Documents on the fake Instance are indexed with 12 list requests.

#### US-015: Decide what to do with each Local File
**Description:** As a developer, I need one pure function that decides the action for a Local File, so the rules are in one tested place.

**Acceptance Criteria:**
- [ ] Input: the `local_files` row (or none), the current sha256, the archive mode, and the remote checksum index. Output, one of:
  - `Skip`: the sha256 equals `last_uploaded_sha256`, or the file is already `synchronized` / `duplicate` with the same sha256.
  - `MarkDuplicate(documentId)`: Built-in Archive and the sha256 matches `original_sha256` or `sha256` of an indexed Document.
  - `UploadNew`: no Linked Document.
  - `UploadVersion(documentId)`: a Linked Document exists, the sha256 changed, and the mode is Built-in Archive.
  - `UploadNew` (again): a Linked Document exists, the sha256 changed, and the mode is Companion Mode.
- [ ] Table-driven unit tests cover every row above in both modes.

#### US-016: Upload new Local Files
**Description:** As a user, I want each new Local File to become a Document.

**Acceptance Criteria:**
- [ ] `POST /api/documents/upload` (multipart, field `file`, original file name) with the header `Idempotency-Key: <sha256>`. No other fields except the tag of the Watched Folder ([#58](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues/58)): no title or Library, so the Instance uses the user's default Library and its AI fills in the metadata.
- [ ] Result handling (`results[0].status`):
  - `stored`: state `synchronized`, `linked_document_id = documentId`.
  - `duplicate`: state `duplicate`, `linked_document_id = documentId`.
  - `forwarded` (Companion Mode): state `synchronized`, no Linked Document id. Note: the `taskId` is stored for later use (#1081).
  - `rejected` / `failed`, or HTTP 415: state `failed` with the server's `reason`. Not retried automatically.
  - Barcode split (`documentIds` with several ids): link the first, store all.
- [ ] After success, `last_uploaded_sha256` is set, so the same content is never uploaded again by this client.
- [ ] Network errors, 5xx and 429 are retried (US-018). Other 4xx become `failed`.

#### US-017: Upload changed Local Files
**Description:** As a user, when I overwrite a scanned file, I want the Document to get the new file instead of a second copy (where the Instance allows it).

**Acceptance Criteria:**
- [ ] Built-in Archive: `POST /api/documents/:id/versions` (multipart `file`, `comment` = "Updated by Paperless-AI Desktop"). On success, state `synchronized`.
- [ ] If that answers 404 (Linked Document deleted), the file is uploaded as new (US-016) and linked to the new Document.
- [ ] Companion Mode: uploaded as new (US-016). The old Linked Document stays on the Instance.
- [ ] Test: changing a file in a Built-in Archive creates a Document Version on the fake Instance, not a second Document.

#### US-018: Queue, parallelism, pause and recovery
**Description:** As a user, I want Synchronization to run in the background, to be pausable, and to continue correctly after a crash or reboot.

**Acceptance Criteria:**
- [ ] Port Lymic's Queued Synchronization: durable queue in SQLite, batches of 50, upload parallelism setting (1–8, default 3).
- [ ] Pause / Resume in the main window and the tray. The state persists; a restart keeps a paused sync paused.
- [ ] After a crash, work that was running is put back to pending; with the Idempotency-Key the Built-in Archive does not create a second Document for an upload that had actually arrived.
- [ ] Retries: network errors and 5xx back off exponentially (5 s, 30 s, 2 min, 10 min, then every 30 min) without becoming `failed`. 429 waits for `Retry-After`.
- [ ] While the Instance is unreachable, the app shows "Offline – waiting for <Instance>" and does not create Failed Synchronizations.

#### US-019: Failed Synchronizations
**Description:** As a user, I want to see which files failed and why, and to retry them.

**Acceptance Criteria:**
- [ ] A "Problems" view lists each Failed Synchronization: file name, Watched Folder, reason (from the server or the client), time.
- [ ] "Retry" per file and "Retry all" put them back in the queue.
- [ ] "Open folder" reveals the file in Explorer / Finder / the file manager.
- [ ] Verify in the running app with an unsupported file (e.g. an encrypted Office file).

### User interface

#### US-020: Main window
**Description:** As a user, I want one window that shows whether everything is synchronized.

**Acceptance Criteria:**
- [ ] Header: Account (name, Instance URL), overall state (Synchronized / Synchronizing n of m / Paused / Offline / Sign-in required).
- [ ] While running: current file, transfer rate, remaining count.
- [ ] Sections: Watched Folders (US-009), Problems (US-019), Activity (the last 500 events: uploaded, Duplicate, version uploaded, failed, with time and file name).
- [ ] Each Document in Activity has "Open in Paperless-AI", which opens `<Instance>/documents/<id>` in the browser.
- [ ] Verify in the running app.

#### US-021: Settings
**Description:** As a user, I want to configure the app.

**Acceptance Criteria:**
- [ ] Settings: language, theme, accent, upload parallelism, start with the system (on by default), check for updates automatically (on by default).
- [ ] Account section: shows the Account; "Sign out".
- [ ] About: app version, Instance version, link to the repository, licences.
- [ ] Verify in the running app.

### Desktop integration

#### US-022: Tray
**Description:** As a user, I want the app to run quietly in the tray.

**Acceptance Criteria:**
- [ ] Closing the window hides it to the tray; "Quit" in the tray menu exits.
- [ ] The tray icon shows state: idle / synchronizing / paused / problem (port Lymic's `app/tray.rs`).
- [ ] Tray menu: state line, Open, Pause/Resume, Quit, in the chosen language.

#### US-023: Autostart
**Description:** As a user, I want the app to start hidden with my computer.

**Acceptance Criteria:**
- [ ] `tauri-plugin-autostart` with a `--hidden` flag; the app then starts in the tray without a window.
- [ ] The setting in US-021 turns it on and off on all three systems.

#### US-024: Self-update
**Description:** As a user, I want to receive updates without reinstalling by hand.

**Acceptance Criteria:**
- [ ] `tauri-plugin-updater` with signed update artifacts from GitHub Releases (port Lymic's `UpdateDialog.svelte`).
- [ ] Check at start and every 24 hours when enabled; the dialog shows the version and release notes, with "Install and restart" / "Later".
- [ ] Updating never runs while an upload is in progress; the app pauses Synchronization first and resumes after restart.

#### US-025: Packaging and release
**Description:** As the maintainer, I want CI to build installers for all three systems from a tag.

**Acceptance Criteria:**
- [ ] Pushing a tag `v*` builds, on a 3-OS matrix with tauri-action: NSIS (Windows), dmg (macOS, universal), deb and AppImage (Linux), plus the updater artifacts and `latest.json`, and publishes a draft GitHub Release.
- [ ] The Tauri updater signing key is read from GitHub Actions secrets. Installers are **not** code-signed or notarized (non-goal).
- [ ] README explains installation for each system, including how to get past the Windows SmartScreen warning ("More info" → "Run anyway") and the macOS Gatekeeper warning (right-click → Open, or `xattr -dr com.apple.quarantine`).

## 5. Functional Requirements

**Instance and Account**
- FR-1: The app must talk only to the Instance's `/api/*` endpoints and never to Paperless-ngx (ADR-0001).
- FR-2: The app must refuse Instances older than Paperless-AI 4.9.0.
- FR-3: The app must hold exactly one Account. Its API Key is stored only in the OS keyring; passwords are never stored.
- FR-4: The app must request only the API Key scopes `read`, `write` and `upload`.
- FR-5: The app must use HTTPS, except for local network addresses as defined in US-006, which may use plain HTTP with a visible "Not encrypted" note.

**Watched Folders and Local Files**
- FR-10: Supported types (by extension, case-insensitive): `.pdf`, `.jpg`, `.jpeg`, `.png`, `.tif`, `.tiff`, `.webp`, `.gif`, `.bmp`, `.txt`, `.md`, `.markdown`, `.csv`, `.tsv`, `.html`, `.htm`, `.eml`.
- FR-11: Office types (`.docx`, `.doc`, `.xlsx`, `.xls`, `.pptx`, `.ppt`, `.odt`, `.ods`, `.odp`, `.rtf`) are supported only when `GET /api/session` reports `archive.officeDocuments: true`. The app re-reads this at start and after each sign-in.
- FR-12: Synchronization must never create, change, move, rename or delete a Local File or folder. Deleting a Local File must never change anything on the Instance.
- FR-13: A Local File is processed only after its size and mtime have been stable for 2 seconds.

**Synchronization**
- FR-20: In the Built-in Archive, a Local File whose SHA-256 matches the `original_sha256` or `sha256` of any Document the API Key can read, in any Library, must not be uploaded; it is recorded as a Duplicate. This is stricter than the Instance, which only treats files in the same Library as duplicates: a file that is anywhere in the archive is not uploaded again.
- FR-21: Every upload must carry `Idempotency-Key: <sha256 of the file>`.
- FR-22: The app must never upload a content (SHA-256) for a Local File that it already uploaded for that Local File.
- FR-23: A Local File counts as synchronized when the upload answers `stored`, `duplicate` or `forwarded`. The app does not wait for the Instance's AI processing.
- FR-24: A changed Local File with a Linked Document becomes a Document Version in the Built-in Archive and a new Document in Companion Mode (ADR-0003).
- FR-25: Uploads send no title, correspondent, document type or Library; the Instance's defaults and AI decide. The only metadata is the tag of the Watched Folder, if it has one ([#58](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues/58)).
- FR-26: Network errors, 5xx and 429 must never produce a Failed Synchronization; they are retried with back-off.
- FR-27: Queued Synchronization must survive crashes, restarts and sign-outs to the same Account without uploading anything twice.

**Architecture**
- FR-30: The sync engine must depend only on the `InstanceClient` trait, never on the `reqwest` implementation.
- FR-31: The decision of what to do with a Local File (US-015) must be a pure function with table-driven tests.

## 6. Non-Goals (v1)

- No download, mirroring or two-way sync. Server → local mirroring may come later as separate "Mirror Folders"; two-way sync is undecided.
- No per-folder defaults (tags, correspondent, document type, target Library). Superseded for one tag per Watched Folder by [#58](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues/58).
- No browsing, searching, viewing or editing of Documents in the app; no Archive Chat or Document Chat.
- No display of the AI Processing Status.
- No multiple Accounts or Instances.
- No direct Paperless-ngx support, and no Paperless-AI without an archive configured.
- No Microsoft Store (MSIX), Snap, Homebrew or AUR packages, and no Windows Virtual Library. The Microsoft Store is superseded by [ADR-0013](../adr/0013-microsoft-store-package-beside-the-installer.md).
- No Windows code signing and no macOS notarization. Users see a SmartScreen or Gatekeeper warning on first install.
- No languages other than German and English (the setup allows adding more). Superseded by [#63](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues/63).
- No deletion of Documents, ever.

## 7. Design Considerations

- Visual language: the Paperless-AI web UI (neutral "ink" palette, one accent, Geist). Port tokens from `src/web/styles.css`; do not invent new colours.
- Status colours use the existing `--success`, `--warn`, `--danger` and `--info` tokens. Text keeps ≥ 4.5:1 contrast (the web tokens already guarantee this).
- The app is mostly invisible. The main window is a status page, not a document browser. Aim for: a glance tells "all synchronized" or "something needs you".
- The Companion Mode warning (US-009) must be clear but not alarming, and must name the Paperless-ngx setting exactly.
- Wording: always glossary terms. In the UI, "Document" is what is on the Instance and "file" is what is on disk.

## 8. Technical Considerations

- **Stack:** Tauri 2, Rust (tokio, sqlx/SQLite, reqwest with rustls, notify, keyring, sha2, walkdir), SvelteKit + Svelte 5 + Tailwind 4 + TypeScript, vitest + Testing Library.
- **HTTP:** API Key in `x-api-key`. Keys are rate-limited per minute by the Instance (429 + `Retry-After`).
- **Idempotency only helps in the Built-in Archive.** In Companion Mode the Instance forwards the file to Paperless-ngx and does not use the Idempotency-Key. If a connection drops after Paperless-ngx accepted a file, a retry can create a second Document there. This is an accepted risk in v1, mitigated by the Companion Mode warning (US-009).
- **Companion Mode duplicates:** Paperless-ngx ≥ 3.0 consumes duplicates by default. Until #1080 lands, the app cannot detect them before upload (ADR-0003).
- **Upload size:** stream files from disk in uploads; do not read whole files into memory.
- **Document links:** Built-in Archive: `<Instance>/documents/<id>`. Companion Mode: the `forwarded` answer has no document id, so Activity shows no link for those entries.
- **Upstream follow-ups:** when #1080 lands, extend US-014 to Companion Mode and drop the warning. When #1081 lands, use the stored `taskId` to learn the real outcome. When #1082 lands, enable US-017 version uploads in Companion Mode. Gate each on the Instance version / capabilities reported by `/api/session`.

## 9. Success Metrics

- A first Synchronization of 1,000 PDFs (avg. 1 MB) to a Built-in Archive on a LAN finishes in under 15 minutes with the default parallelism.
- A first Synchronization over a folder whose files are all already in a Built-in Archive uploads **zero** files.
- Killing the app at random points during a 200-file Synchronization and restarting it ends with exactly 200 Documents (Built-in Archive). This is an automated test against the fake Instance.
- Idle CPU use below 1 % and memory below 150 MB with 3 Watched Folders and 10,000 Local Files.
- Zero Local Files changed by the app (checked by comparing hashes before and after in the test suite).

## 10. Open Questions

None. Resolved on 2026-12-03:

- HTTP is allowed only for local network addresses (US-006, FR-5).
- Duplicate detection compares against all readable Documents in every Library (US-014, FR-20).
- No code signing or notarization in v1 (US-025, Non-Goals).
- The default device name is `Paperless-AI Desktop (<host name>)` (US-007).
