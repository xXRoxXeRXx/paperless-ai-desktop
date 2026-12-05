---
status: partially superseded by ADR-0004
---

# Duplicate detection, changed Local Files and Companion Mode outcomes

**Built-in Archive.** Before uploading, the client compares the local SHA-256 of each Local File against the `sha256` values of the Documents in the target Library. It loads them once by paging `GET /api/documents` and keeps them current with `modifiedFrom` (from #1047, "Sync clients" in the Paperless-AI API guide). Local Files the Instance already holds are recorded as Duplicates without an upload, as Lymic does with Immich's bulk check. There is no direct lookup endpoint, so the client keeps its own copy of the checksums.

**Companion Mode.** Checksums are `null` there. Every Local File the client has not uploaded itself is uploaded, and the Instance only answers `forwarded` with a Paperless-ngx task id, never whether Paperless-ngx later stored or rejected the file. We treat `forwarded` as synchronized without polling. Since Paperless-ngx 3.0, duplicates are consumed by default and only flagged in its UI. A Local File the archive already holds, for example from an earlier import or before a client reinstall, therefore becomes a second Document. We accept this risk rather than break ADR-0001 by querying Paperless-ngx directly. Adding a Watched Folder in Companion Mode shows a clear warning about it and recommends `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true`, which makes Paperless-ngx reject duplicates again.

**Both modes.** The client prevents its own double uploads with the local SHA-256 per Local File plus an `Idempotency-Key`.

**Changed Local Files.** A Local File that changes after Synchronization is uploaded as a new Document Version of its Linked Document in the Built-in Archive (`POST /api/documents/:id/versions`). In Companion Mode, which has no versions, it becomes a new Document. If the Linked Document was deleted on the Instance, a new Document is created.

## Consequences

Companion Mode gets the same checking before upload and correct outcomes, and loses the warning, once the Instance provides the checksums and reports the outcome of forwarded uploads. This is filed upstream as clusterzx/paperless-ai#1080 (checksums in companion mode) and #1081 (outcome of forwarded uploads). Changed Local Files can become Document Versions in Companion Mode too once #1082 (file versions in companion mode) lands.

**Since ADR-0004** the Built-in Archive and "Both modes" parts still hold. The Companion Mode parts and the Consequences are replaced: upstream merged #1080 as #1086 and declined #1081 and #1082 (clusterzx/paperless-ai#1087), and the client now talks to Paperless-ngx directly.
