**Is your feature request related to a problem? Please describe.**

In companion mode, `POST /api/documents/upload` forwards the file to Paperless-ngx's `post_document/` and answers `{ status: 'forwarded', taskId }` (`src/server/backend/paperless.ts`). After that, a client has no Paperless-AI endpoint for learning what happened. `GET /api/intake` (`local('The inbox')`) and `/ngx/api/tasks/` both refuse in companion mode, because they read only the built-in archive's `lib_intake`. The client therefore does not know:

- whether Paperless-ngx consumed the file, and the id of the resulting document;
- whether consumption failed;
- whether the file was a duplicate. Since **Paperless-ngx 3.0, duplicates are consumed by default** and only flagged in the UI (`duplicate_documents` on the document). Only with `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` does the task fail with "Not consuming …: It is a duplicate of … (#id)".

In the built-in archive the same information is available immediately (`stored` / `duplicate` with `documentId`) or through `/api/intake`. Clients written against the Paperless-AI API therefore can't treat the two modes the same.

**Describe the solution you'd like**

Track forwarded uploads as intake records, and allow `/api/intake?ids=` and the intake events on `/api/events` in companion mode. To fill them, follow the Paperless-ngx task with `GET /api/tasks/?task_id=…`:

- API v10: `status` plus `related_document_ids`;
- API v9: `status`, `result` and `related_document`.

Map the outcome to the existing intake statuses:

- `stored` with `documentId`;
- `duplicate` with the id of the existing document: either the task failed as a duplicate (`CONSUMER_DELETE_DUPLICATES` on), or the new document's `duplicate_documents` is non-empty (the 3.x default), in which case the new document's id should be reported as well;
- `failed` with the reason.

**Describe alternatives you've considered**

- **Clients poll Paperless-ngx's `/api/tasks/` themselves:** needs a second URL and token, and breaks the "talk only to the Paperless-AI API" approach of the mobile app and the desktop client.
- **Treating `forwarded` as success:** this is what the desktop client does for now, but it can show neither failures nor duplicates.

**Additional context**

Related: #1080 (checksums and checksum lookup in companion mode). With #1080 a client can avoid most duplicates *before* uploading. This issue covers what happens *after* an upload. Use case: a cross-platform desktop sync client that uploads watched local folders through `POST /api/documents/upload`.
