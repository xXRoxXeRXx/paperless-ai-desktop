**Is your feature request related to a problem? Please describe.**

File versions (`GET/POST /api/documents/:id/versions`, `…/versions/:version/activate`, `DELETE …/versions/:version`) work only in the built-in archive. In companion mode the routes in `src/server/routes/archive.ts` refuse with `local('File versions')`, and the Paperless-ngx backend reports `fileVersions: false`.

Paperless-ngx 3.0 and later has document versions too:

- `POST /api/documents/{id}/update_version/` takes a multipart `document` and an optional `version_label`, and returns a consumption task id.
- `versions: [{ id, added, version_label, checksum, is_root }]` is on the document.
- `DELETE /api/documents/{id}/versions/{version_id}/` removes a version.

Paperless-AI already uses this internally: `PaperlessClient.uploadVersion()` / `deleteVersion()` in `src/server/paperless/client.ts`, for the searchable OCR PDF.

A client that wants to replace a document's file therefore has to create a new document in companion mode. Example: a desktop sync client sees that a scanned file in a watched folder changed. In the built-in archive it uploads a new version; in companion mode it can only create a new document, with its own metadata.

**Describe the solution you'd like**

For Paperless-ngx ≥ 3.0 in companion mode:

- `POST /api/documents/:id/versions` forwards to `update_version/` and answers like a forwarded upload (`forwarded` with `taskId`; with the companion upload outcome request, eventually `stored` / `failed`).
- `GET /api/documents/:id/versions` maps the Paperless-ngx `versions` array to `DocumentVersionInfo`, including `sha256` from `checksum` (see #1080).
- `fileVersions` is reported as `true` for Paperless-ngx versions that have document versions, so clients can detect support through `/api/session` capabilities.

Activating a version may not map to Paperless-ngx; it would be fine to leave that out in companion mode.

**Describe alternatives you've considered**

- **Creating a new document for every changed file in companion mode:** this is what the desktop client does for now. The archive fills up with near-identical documents, and AI metadata and notes are spread across them.
- **Calling Paperless-ngx directly:** breaks the "talk only to the Paperless-AI API" approach of the mobile app and the desktop client.

**Additional context**

Related: #1080 (checksums in companion mode) and #1081 (outcome of forwarded uploads).
