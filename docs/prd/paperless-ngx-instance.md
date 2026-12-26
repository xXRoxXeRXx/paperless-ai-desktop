# PRD: Paperless-ngx Instances

## 1. Introduction

Paperless-AI Desktop v1 talks only to Paperless-AI. In Companion Mode, where the Documents live in Paperless-ngx, the Instance only forwards uploads: the app learns nothing about the outcome, cannot recognise Duplicates before uploading, and turns every changed Local File into a new Document. Upstream declined to close these gaps (clusterzx/paperless-ai#1081, #1082, reasoning in #1087).

This PRD replaces Companion Mode with a **Paperless-ngx Instance**: the app talks directly to Paperless-ngx's REST API with an **API Token**. A **Paperless-AI Instance** (Built-in Archive) keeps working exactly as in v1. Paperless-AI still processes Documents uploaded to Paperless-ngx this way, because it picks them up through its webhook or scan, whoever uploaded them.

**Read first:**

- [GLOSSARY.md](../../GLOSSARY.md): Instance, Paperless-AI Instance, Paperless-ngx Instance, Built-in Archive, Companion Mode, Account, API Key, API Token, Linked Document, Document Version, Duplicate, Duplicate Copy.
- [ADR-0004](../adr/0004-paperless-ngx-directly-instead-of-companion-mode.md): the decision, the minimum versions and how Duplicates are handled.
- [ADR-0001](../adr/0001-talk-only-to-paperless-ai-api.md) and [ADR-0003](../adr/0003-changed-local-files-and-companion-mode-outcomes.md): still valid for the Paperless-AI Instance; their Companion Mode parts are replaced by ADR-0004.
- [desktop-sync-client-v1.md](desktop-sync-client-v1.md): everything not mentioned here stays as specified there.

## 2. Goals

- A user can connect to a Paperless-ngx ≥ 2.16 server with an API Token in under two minutes.
- Every Local File synchronized to a Paperless-ngx Instance ends as a Document, a Duplicate or a Failed Synchronization with Paperless-ngx's reason. Nothing counts as synchronized before Paperless-ngx has reported the outcome.
- A Local File whose content the Paperless-ngx Instance already holds is not uploaded (checked before upload: SHA-256 on 3.x, MD5 on 2.x).
- On Paperless-ngx ≥ 3.0, a changed Local File becomes a Document Version of its Linked Document.
- Companion Mode is gone from the app: no warning, no `forwarded` handling, no Companion branches.

## 3. Paperless-ngx facts

Verified against the Paperless-ngx client in Paperless-AI (`src/server/paperless/client.ts`, `src/server/backend/paperless.ts`). Items marked **verify** must be confirmed against a real server and recorded as test fixtures before they are relied on.

| Topic | Paperless-ngx 2.16 – 2.x (API 9) | Paperless-ngx ≥ 3.0 (API 10) |
|---|---|---|
| Auth | `Authorization: Token <token>` | same |
| API version | Request it with `Accept: application/json; version=<n>`. The server's highest version and its own version are in the `X-Api-Version` / `X-Version` response headers. | same |
| Upload | `POST /api/documents/post_document/`, multipart `document`. Answers the task id. | same |
| Outcome | `GET /api/tasks/?task_id=`: `status` `PENDING`/`STARTED`/`SUCCESS`/`FAILURE`, `result`, `related_document` | lowercase `status`, outcome in `result_data`, `related_document_ids` (**verify** exact shape) |
| Duplicate on upload | The task fails: "Not consuming …: It is a duplicate of … (#id)" | Consumed by default and flagged in the new Document's `duplicate_documents` (**verify**). With `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`, it fails as on 2.x. |
| Checksum | MD5 of the original | SHA-256 of the original |
| Lookup by checksum | `GET /api/documents/?checksum__iexact=<hash>&fields=id&ordering=id&page_size=1`, one request per checksum. Matches the first upload of a Document, not a newer version. | same. `GET /api/documents/?fields=id,modified,versions` also lists the checksums of all Documents (see §8). |
| Document Versions | none | `POST /api/documents/{id}/update_version/` (multipart `document`, optional `version_label`), answers a task id. The document's `versions` list: newest first, including the first upload (`is_root`), each with its SHA-256. |
| Host name check | – | Since 3.5, a host name outside `PAPERLESS_ALLOWED_HOSTS` answers HTTP 400. |
| Document link | `<url>/documents/<id>/details` | same |
| Sign-in for apps | none | `/api/auth/headless/` (django-allauth, checked against 3.5.1), when an OpenID Connect provider is set up. Answers are `{status, data, meta}`. `app/v1/config` lists the providers; `app/v1/auth/provider/token` trades an `id_token` for the API Token in `meta.access_token`; 401 with a pending `mfa_authenticate` asks for the code, with a pending `provider_signup` the user is unknown; 400 `invalid_token`. `app/v1/auth/2fa/authenticate` takes the code with `X-Session-Token`: 400 is a wrong code, 401, 409 and 410 an expired sign-in. |
| Revoking a token | No API. Regenerating it (`POST /api/profile/generate_auth_token/`) would break the user's other uses. | same |

## 4. User Stories

Every story also requires: **`npm run check`, `npm test`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.** For stories that change the UI, **check the screen in the browser (`npm run dev`, fake adapter) in light and dark mode, in German and English.**

### Model and clients

#### US-001: Instance kind in the model
**Description:** As a developer, I need to know which kind of Instance an Account belongs to, so every later story can branch on it.

**Acceptance Criteria:**
- [ ] Rust enum `InstanceKind { PaperlessAi, PaperlessNgx }`, serialised as `paperlessAi` / `paperlessNgx`.
- [ ] `StoredAccount` holds the kind, plus the API Key or the API Token. An entry written by v1 (no kind) reads as `PaperlessAi`.
- [ ] `account_binding` stores the kind (new migration, next free number). Instance URL, user id **and** kind decide whether a sign-in is the same Account.
- [ ] `instance_settings` stores the kind and, for a Paperless-ngx Instance, the negotiated API version.
- [ ] Unit tests cover reading a v1 keyring entry and a binding change caused by the kind alone.

#### US-002: `InstanceClient` for both kinds
**Description:** As a developer, I need one trait the sync engine uses for both kinds, where "the outcome arrives later" and "look up a checksum" are normal calls.

**Acceptance Criteria:**
- [ ] `UploadStatus` gains `Pending { task_id }`, and the trait gains `upload_outcome(task_id) -> UploadResult` (still `Pending` while Paperless-ngx is working).
- [ ] The trait gains `find_document_by_checksum(hash) -> Option<i64>` and `capabilities() -> { document_versions, checksum: Sha256 | Md5 | None, libraries }`.
- [ ] Sign-in, sign-out and session calls that only Paperless-AI has move to a separate trait (or are clearly marked as Paperless-AI only); the sync engine uses only the shared part (FR-30).
- [ ] The Paperless-AI implementation answers like v1: `find_document_by_checksum` reads the local remote checksum index, `upload_outcome` is never needed in the Built-in Archive.
- [ ] `FakeInstance::ngx(api_version)` fakes a Paperless-ngx Instance: tasks that stay pending for a configurable number of polls, task failure, Duplicate on 2.x (task fails) and on 3.x (`duplicate_documents`), checksum lookup, `update_version` only on API 10.
- [ ] Existing sync tests still pass against `FakeInstance::builtin()`.

#### US-003: Paperless-ngx HTTP client: connection and errors
**Description:** As a developer, I need a typed client for Paperless-ngx's API.

**Acceptance Criteria:**
- [ ] `NgxInstanceClient::new(base_url, api_token)` with the same reqwest setup as the Paperless-AI client (rustls, no redirects, `User-Agent: Paperless-AI-Desktop/<version>`). It never logs the API Token or file contents.
- [ ] The first request reads `X-Api-Version` / `X-Version`. The client then sends `Accept: application/json; version=<min(server max, 10)>` on every request. A server below API 9 gives the error "version too old" (Paperless-ngx 2.16 or newer is required).
- [ ] Error mapping like the Paperless-AI client: 401 → unauthorised, 403 → forbidden, 404, 5xx, network. A 400 whose body names the host gives its own error with the hint about `PAPERLESS_ALLOWED_HOSTS`.
- [ ] `GET /api/profile/` (or the equivalent for the signed-in user) gives the user id and display name.
- [ ] wiremock tests for API 9 and API 10 servers.

#### US-004: Paperless-ngx HTTP client: upload and outcome
**Description:** As a developer, I need to upload a Local File to Paperless-ngx and learn what happened to it.

**Acceptance Criteria:**
- [ ] First, record real responses of `post_document` and `GET /api/tasks/?task_id=` from a Paperless-ngx 2.16+ and a 3.x server (stored, failed, Duplicate with and without `PAPERLESS_CONSUMER_DELETE_DUPLICATES`) as JSON fixtures under `src-tauri/tests/fixtures/ngx/`. Record the server versions in each file.
- [ ] `upload` streams the file as multipart `document` with the original file name and answers `Pending { task_id }`. No title, correspondent, document type or owner are sent, only the tag of the Watched Folder (FR-25 of v1). Paperless-ngx takes tag ids, so the client looks the name up and creates a missing tag; a user without that permission uploads without it.
- [ ] `upload_outcome` maps the task, for API 9 and API 10:
  - success → `Stored { document_id }`;
  - failure as a Duplicate → `Duplicate { document_id: <existing> }`;
  - success on 3.x, but the new Document's `duplicate_documents` is non-empty → `Duplicate { document_id: <lowest existing id>, duplicate_copy: <new id> }`;
  - any other failure → `Failed { reason }` with Paperless-ngx's message;
  - pending / started → `Pending`.
- [ ] Tests run the mapping over every recorded fixture.

#### US-005: Paperless-ngx HTTP client: checksum lookup and versions
**Description:** As a developer, I need to look up Documents by checksum and upload Document Versions.

**Acceptance Criteria:**
- [ ] `find_document_by_checksum` uses `checksum__iexact` as in §3 and answers the lowest id or `None`.
- [ ] `capabilities()`: API 10 → versions and SHA-256; API 9 → no versions and MD5. No Libraries in either case.
- [ ] `upload_version(document_id, …)` sends `update_version/` with `version_label` = "Updated by Paperless-AI Desktop" and answers `Pending { task_id }`. A 404 maps to not found (Linked Document deleted).
- [ ] wiremock tests for both API versions.

#### US-006: MD5 for Paperless-ngx 2.x
**Description:** As a user of Paperless-ngx 2.x, I want files already in my archive to be recognised, although 2.x stores MD5 checksums.

**Acceptance Criteria:**
- [ ] `local_files` gains an `md5` column (new migration). The streaming hasher computes SHA-256 and MD5 in the same pass when the Account's Instance reports `checksum: Md5`, and only SHA-256 otherwise.
- [ ] The stored MD5 is reused under the same size + mtime rule as the SHA-256 (US-013 of v1).
- [ ] SHA-256 stays the identity used for `last_uploaded_sha256`, Skip decisions and the Idempotency-Key. MD5 is used only for the lookup.
- [ ] A test checks both hashes of a known file, and that no MD5 is computed for a SHA-256 Instance.

### Account

#### US-007: Connect to a Paperless-ngx Instance
**Description:** As a user, I want to enter the address of my Paperless-ngx or Paperless-AI server, and the app should find out which one it is.

**Acceptance Criteria:**
- [ ] URL normalisation and the HTTP policy are unchanged (US-006 of v1).
- [ ] The app first calls Paperless-AI's `GET /api/session`. When that does not answer like Paperless-AI, it checks for Paperless-ngx (`GET /api/` answering with Paperless-ngx's headers or its 401 body). New outcomes on the connect screen:
  - Paperless-ngx found. The sign-in step names it and asks for username and password, or an API Token;
  - Paperless-AI in Companion Mode: "This Paperless-AI uses Paperless-ngx as its archive. Connect to your Paperless-ngx address instead." No sign-in is offered.
- [ ] The version check for Paperless-ngx happens after the token is entered (US-008), because the version headers need an authenticated request.
- [ ] The fake adapter has demo addresses for Paperless-ngx 2.x, 3.x and too old, and for Companion Mode. They are listed in `docs/development.md`.
- [ ] Verify in the browser.

#### US-008: Sign in with an API Token
**Description:** As a Paperless-ngx user, I want to paste my API Token, so the app can upload for me.

**Acceptance Criteria:**
- [ ] One field "API Token", with the hint: "In Paperless-ngx, open My Profile and copy or generate the API Auth Token."
- [ ] The form opens with username and password (added after v1 of this PRD); "More options" leads to the API Token field, and a link leads back. `POST /api/token/` trades them for the user's API Token, and the app goes on as with a pasted one. The hint says: "Your password is not saved. The app uses it to get your API token from Paperless-ngx." There is no device name: Paperless-ngx keeps one token per user.
- [ ] Two-factor: Paperless-ngx answers 400 "MFA code is required". The app shows the code field and sends username, password and `code` again, because there is no ticket. The form keeps the password in memory until the sign-in succeeds or the user leaves it. The password is never stored or logged.
- [ ] Refusals (all 400, told apart by `non_field_errors`): "Invalid MFA code" shows "wrong code"; any other text shows "wrong username or password" with a hint for single sign-on users and a button to the API Token field. An unexpected answer offers the button too. 429 (5 attempts a minute by default since 3.0) shows "too many attempts".
- [ ] Still open: verify the password and two-factor sign-in against a real 2.x and 3.x server. The texts come from the Paperless-ngx source (2.16.0, 3.0.0, dev).
- [ ] The app validates the token with an authenticated request (US-003). It shows: invalid token (401), version too old (below 2.16), host name not allowed (3.5+), or not reachable.
- [ ] On success it stores the Account (kind `paperlessNgx`, URL, user id, display name, token) in the OS keyring and runs the binding check of v1 US-008.
- [ ] The main window shows the user, the Instance URL and "Paperless-ngx <version>".
- [ ] Verify in the browser.

#### US-009: Sign out of a Paperless-ngx Instance
**Description:** As a user, I want to sign out, and I want to know that my token is still valid in Paperless-ngx.

**Acceptance Criteria:**
- [ ] Sign out removes the keyring entry and stops Synchronization, keeping Watched Folders and `local_files` (v1 US-008). It makes no request to Paperless-ngx.
- [ ] The confirmation says: "The API Token stays valid in Paperless-ngx. To revoke it, generate a new one in My Profile. This also signs out other apps that use the old token."
- [ ] A 401 during Synchronization shows "Please sign in again", as in v1.
- [ ] Verify in the browser.

### Synchronization

#### US-010: Decide with the checksum lookup
**Description:** As a user, I want files that are already in my Paperless-ngx archive not to be uploaded again.

**Acceptance Criteria:**
- [ ] `decide()` takes the capabilities instead of the archive mode. Its lookup answers by SHA-256 (Built-in Archive index, Paperless-ngx 3.x) or MD5 (Paperless-ngx 2.x).
- [ ] For a Paperless-ngx Instance the lookup is a request (`find_document_by_checksum`), made only for a Local File that would otherwise be uploaded. A lookup that fails with a transient error postpones the file (retry rules of v1 US-018), so the app never uploads a file because a lookup failed.
- [ ] A hit gives `MarkDuplicate(document_id)`, as in the Built-in Archive.
- [ ] Table-driven tests cover every row for Built-in Archive, Paperless-ngx 2.x and Paperless-ngx 3.x.

#### US-011: Wait for the outcome of an upload
**Description:** As a user, I want a file to count as synchronized only once Paperless-ngx has stored it.

**Acceptance Criteria:**
- [ ] After `Pending { task_id }`, the Local File stays in Queued Synchronization with its `task_id` and the uploaded SHA-256 stored. It is not uploaded again.
- [ ] A poller asks `upload_outcome` for every pending task: every 5 s for the first minute, then every 30 s. After 24 hours without an outcome the file becomes a Failed Synchronization ("Paperless-ngx did not report an outcome").
- [ ] Outcomes: `Stored` → `synchronized` with Linked Document; `Duplicate` → `duplicate` with the existing Document as Linked Document; `Failed` → `failed` with the reason.
- [ ] A Duplicate Copy id is stored on the Local File (new column `duplicate_copy_document_id`, new migration) and in the Activity entry.
- [ ] Pause stops the poller. A restart resumes polling for every stored `task_id`.
- [ ] Tests against `FakeInstance::ngx(9)` and `::ngx(10)` for every outcome.

#### US-012: Changed Local Files on Paperless-ngx
**Description:** As a user of Paperless-ngx 3.x, I want an overwritten scan to become a new version of its Document.

**Acceptance Criteria:**
- [ ] With `document_versions` (3.x): `upload_version` to the Linked Document, then the outcome as in US-011. A 404 uploads the file as new (as in v1 US-017).
- [ ] Without (2.x): uploaded as a new Document. The old Linked Document stays.
- [ ] Tests on both fakes.

#### US-013: Crash safety without Idempotency-Key
**Description:** As a user, I want no second Document when the app crashes or the network drops in the middle of an upload to Paperless-ngx, which has no Idempotency-Key.

**Acceptance Criteria:**
- [ ] Before an upload starts, the Local File is marked as "upload started" with its SHA-256 (persisted).
- [ ] When the app finds a file in that state without a `task_id` (crash, or the connection dropped before the answer), it first asks `find_document_by_checksum`. A hit → `duplicate` with that Document. No hit → upload again.
- [ ] Known gap, written in a code comment and in the README: a file Paperless-ngx is still consuming is not found yet, so in that window a second Document can still appear.
- [ ] Test: a fake that accepts the upload but drops the answer ends with one Document after the restart.

#### US-014: Supported file types for Paperless-ngx
**Description:** As a user, I want only files that Paperless-ngx can take to be picked up.

**Acceptance Criteria:**
- [ ] The list of types for a Paperless-ngx Instance comes from Paperless-ngx's documentation for 2.16 and 3.x. Its source link sits next to the list in the code.
- [ ] Office documents, `.eml` and `.html` need Tika in Paperless-ngx. They are discovered only when the Account's setting "Tika is enabled in Paperless-ngx" is on (default off, in Settings → Account, only for Paperless-ngx).
- [ ] Changing the setting rescans every Watched Folder.
- [ ] Unit tests for both lists.
- [ ] Verify the setting in the browser.

### User interface and clean-up

#### US-015: Main window for a Paperless-ngx Instance
**Description:** As a user, I want the main window to name my archive correctly.

**Acceptance Criteria:**
- [ ] The Account details show "Paperless-ngx <version>" instead of the archive mode.
- [ ] Activity links open `<url>/documents/<id>/details`, labelled "Open in Paperless-ngx". For a Paperless-AI Instance they stay as in v1.
- [ ] A Duplicate with a Duplicate Copy shows: "Paperless-ngx kept a copy (#<id>). Set `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` to stop this." with a link to the copy.
- [ ] Verify in the browser.

#### US-016: Remove Companion Mode
**Description:** As a developer, I want the Companion Mode code gone, so only the two supported kinds remain.

**Acceptance Criteria:**
- [ ] Removed: the Companion Mode warning (dialog, commands, `ui.companion_warning_dismissed`, i18n keys), handling of `forwarded`, `ArchiveMode::Paperless` branches in the sync engine, `FakeInstance::companion()` and the `companion` demo address of the fake adapter.
- [ ] At start, when the stored Account belongs to a Paperless-AI Instance whose session now reports Companion Mode, Synchronization stops. The app shows: "This Paperless-AI now uses Paperless-ngx as its archive. Sign in to your Paperless-ngx instead." with a button to the connect screen.
- [ ] Signing in to the Paperless-ngx Instance then asks the reset question of v1 US-008, because the Account is different. After the reset, the checksum lookup recognises files uploaded earlier as Duplicates instead of uploading them again.
- [ ] `grep -ri companion src src-tauri/src` finds only the detection in US-007 and this story's start check.

#### US-017: Documentation
**Description:** As a user, I want the README to explain both kinds of Instance.

**Acceptance Criteria:**
- [ ] README: supported servers (Paperless-AI ≥ 4.9.0 with Built-in Archive, Paperless-ngx ≥ 2.16; Document Versions from 3.0), how to get an API Token, the recommendation `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`, the crash gap of US-013, and that a Paperless-AI in Companion Mode is used through its Paperless-ngx.
- [ ] `src/lib/i18n/terms.md` lists the German words for Paperless-ngx Instance, API Token and Duplicate Copy.

## 5. Functional Requirements

- FR-1: The app talks to a Paperless-AI Instance only through its `/api/*` (ADR-0001), and to a Paperless-ngx Instance only through Paperless-ngx's `/api/*` (ADR-0004). It never talks to both for one Account.
- FR-2: The app refuses Paperless-AI below 4.9.0, Paperless-AI in Companion Mode, and Paperless-ngx below 2.16 (API 9).
- FR-3: The API Token is stored only in the OS keyring and never logged.
- FR-4: A Local File synchronized to a Paperless-ngx Instance counts as synchronized or Duplicate only after Paperless-ngx has reported the outcome.
- FR-5: Before uploading to a Paperless-ngx Instance, the app looks up the file's checksum (SHA-256 on 3.x, MD5 on 2.x). A hit is a Duplicate and is not uploaded.
- FR-6: The app never deletes a Document, including a Duplicate Copy.
- FR-7: The sync engine depends only on the shared part of `InstanceClient` and is tested against `FakeInstance` for both kinds (v1 FR-30).

## 6. Non-Goals

- ~~No single sign-on in the app~~: added later for 3.0 and newer (#79, ADR-0012).
- No two-factor recovery codes for a sign-in with username and password (`/api/token/` accepts only codes from an authenticator app). These users paste their API Token.
- No support for Paperless-ngx below 2.16, and no Document Versions below 3.0.
- No Libraries, owners or permissions for Paperless-ngx uploads: Paperless-ngx's defaults apply.
- No Processing Status for a Paperless-ngx Instance.
- ~~No checksum index for Paperless-ngx~~: added later for 3.x (#60, see §8).
- No deleting or merging of Duplicate Copies.
- Still one Account at a time.

## 7. Design Considerations

- The connect screen has two steps: the address, then the sign-in (changed after v1 of this PRD). "Continue" checks the address and opens the sign-in; a refused address stays in the first step. The sign-in names the Instance, with "Change" back to the address, and keeps rarely needed fields under "More options". "Sign in again" starts at the sign-in, because the address of an Account is fixed. The sign-in form fits the kind: password and two-factor or API Key for Paperless-AI, password and two-factor or API Token for Paperless-ngx.
- The Companion Mode message (US-007, US-016) explains the way forward ("connect to your Paperless-ngx"); it is not an error.
- Wording: "Paperless-ngx" is a product name and stays as it is in both languages. Glossary terms as in GLOSSARY.md.

## 8. Technical Considerations

- **API version drift:** the task format changed between API 9 and 10, and that change broke #1087. The fixtures of US-004 are the single source of truth. Every Paperless-ngx response type is tested against a fixture from a real server, not only hand-written mocks.
- **Lookup cost:** one request per Local File that would be uploaded. A first Synchronization of 10,000 files means 10,000 small requests, run with the upload parallelism. On 2.x this stays.
- **Remote checksum index on 3.x** (#60). After 25 lookups the app reads the Document list once and answers further hits locally. Checked against 3.5.1 (fixture `ngx-3.5.1-api10-list.json`):
  - A page of 1,000 Documents with `fields=id,modified,versions` is about 230 KB and takes the server about 0.4 s. A list of the ids alone takes as long, so the index is refreshed (at most every 10 minutes) only while files are looked up, never while the app is idle.
  - Refreshes ask for `modified__gte`; uploading or deleting a version changes `modified`. Deleted Documents and those in the trash are missing from the list of ids.
  - A hit on the first upload or on the newest version counts as a Duplicate, as in the Built-in Archive. Versions in between do not.
  - A miss is still asked for before the upload. The index can be behind, and a wrong upload would leave a Duplicate Copy the app never deletes. The extra request is small next to the upload.
  - A Document deleted less than 10 minutes ago can still be found, as in the Built-in Archive.
  - If the list cannot be read, the app asks for each checksum and tries the list again after 10 minutes.
- **Paperless-ngx accepts uploads asynchronously.** `post_document` answers before consumption. The poller of US-011 is the only place that learns the outcome.
- **Throttling:** Paperless-ngx may run behind a reverse proxy that rate-limits. 429 with `Retry-After` is handled as in v1.

## 9. Success Metrics

- A first Synchronization over a folder whose files are all in a Paperless-ngx 3.x archive uploads **zero** files. The same holds on 2.x.
- Killing the app at random points during a 200-file Synchronization to a Paperless-ngx fake and restarting it ends with exactly 200 Documents.
- Every outcome shape in the fixtures (2.x and 3.x) maps to the right Local File state in tests.

## 10. Open Questions

- Should Office documents, `.eml` and `.html` be offered for Paperless-ngx with a manual "Tika is enabled" setting (US-014, proposed), or not at all in this PRD?
- Is the exact task format of API 10 (`result_data`, `related_document_ids`) and the order of `versions` as described? Answered by the fixtures of US-004 and #60.
