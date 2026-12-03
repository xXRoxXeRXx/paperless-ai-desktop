**Is your feature request related to a problem? Please describe.**

Follow-up to #1047. PR #1052 added `original_sha256` / `archive_sha256` / `sha256` to `GET /api/documents` and `GET /api/documents/:id`, `sha256` per version, and `ETag` on `/file`. This works very well for the built-in archive.

In **companion mode** all three fields are always `null` (4.9.0): `checksumsOf()` in `src/server/routes/documents.ts` only reads them from `LocalBackend`, and `test/integration/documentSync.test.ts` asserts `null` for Paperless-ngx. `GET /api/documents/:id/file` does send a SHA-256 `ETag` in companion mode, but only after downloading the file from Paperless-ngx and hashing it, so a client cannot use it to check a file before uploading it.

Since Paperless-ngx 3.0 this matters for more than bandwidth. Duplicates are **consumed by default** and only flagged in the UI; they are rejected only with `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` (Paperless-ngx `docs/migration-v3.md`). An upload client that cannot check before uploading therefore creates real duplicate documents whenever a file is already in the archive. Two examples: a first sync over a folder that was imported before, or a reinstalled client that has lost its local state.

**Describe the solution you'd like**

Paperless-ngx already has the data, in the same algorithm:

- Since Paperless-ngx 3.0.0, `Document.checksum` and `archive_checksum` are **SHA-256** (64 hex characters; paperless-ngx#12432). Paperless-ngx 2.x used MD5.
- The document list and detail responses of Paperless-ngx 3.x can include `versions: [{ id, added, version_label, checksum, is_root }]`, newest first, including the root document.
- The document filterset supports `checksum` (`checksum__iexact`, …).

Proposal:

1. **Companion mode, Paperless-ngx ≥ 3.0:** add `versions` to `LIST_FIELDS` in `src/server/backend/paperless.ts` and fill `original_sha256` from the `checksum` of the current (newest) version. This needs no extra request per document. Fill `archive_sha256` / `sha256` where they are cheap to get, e.g. on `GET /api/documents/:id` through `/api/documents/:id/metadata/`. Leave the fields `null` for Paperless-ngx 2.x (MD5), or expose that value separately as `original_md5`.
2. **Both modes (nice to have):** a checksum lookup, e.g. `GET /api/documents?sha256=<hex>`. The built-in archive can answer it from the `lib_document_files.blob_sha256` index; companion mode can forward it to Paperless-ngx's `checksum` filter. A batch variant would help first syncs: `POST /api/documents/lookup` with `{ "sha256": [...] }` → `{ "<sha256>": <documentId> | null }`.

With this, a client can check whether a file is already in the archive with one code path and one algorithm in both modes, as Lymic does against Immich's bulk check.

**Describe alternatives you've considered**

- **Calling Paperless-ngx directly from the client:** needs a second URL and token, and breaks the "talk only to the Paperless-AI API" approach of the mobile app and the desktop client.
- **`/ngx/api/documents/:id/metadata/`:** one request per document, and the `/ngx` layer is not part of the native `/api/` contract.
- **Uploading everything and relying on Paperless-ngx:** creates duplicates with the 3.x default.

**Additional context**

Use case: a cross-platform desktop sync client (Windows, macOS, Linux) that uploads watched local folders through `POST /api/documents/upload` with local SHA-256 checks, in both archive modes. Until this exists, the client will warn companion-mode users and recommend `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`.
