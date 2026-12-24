---
status: accepted
---

# Talk to Paperless-ngx directly instead of through Companion Mode

The client supports two kinds of Instance: a Paperless-AI Instance in the Built-in Archive, reached through its `/api/*` as before, and a Paperless-ngx Instance, reached directly through Paperless-ngx's own REST API with an API Token. Companion Mode is dropped: when `GET /api/session` reports `archive.mode = paperless`, the client asks the user to connect to the Paperless-ngx server behind it instead. This narrows ADR-0001 to the Built-in Archive and replaces the Companion Mode parts of ADR-0003.

The client only uploads, and in Companion Mode the Instance adds nothing to an upload: it forwards the file to `post_document/` and answers `forwarded` with no outcome. Paperless-AI then picks up the new Document through its webhook or scan, whoever uploaded it. Upstream declined to pass task outcomes (#1081) and document versions (#1082) through, because in Companion Mode Paperless-ngx's own API is the place for them (see the reasoning in clusterzx/paperless-ai#1087). Talking to Paperless-ngx directly gives the client what Companion Mode could not:

- **Outcome of every upload.** `GET /api/tasks/?task_id=` reports the Document id, a failure with its reason, or a Duplicate.
- **Duplicates recognised before upload, on 2.x as well.** On Paperless-ngx 3.x (API 10) the checksum is SHA-256. On 2.x it is MD5, which the client computes locally as well. Either is matched through the `checksum` filter or the `versions[].checksum` of the document list.
- **Document Versions.** On Paperless-ngx ≥ 3.0, a changed Local File becomes a new version of its Linked Document through `POST /api/documents/{id}/update_version/`.
- **No dependence on Paperless-AI.** Users of plain Paperless-ngx without Paperless-AI can use the client too.

## Considered Options

- **Keep Companion Mode, with the checksums from #1086.** This gives a Duplicate check before upload on ngx ≥ 3.0 only. Outcomes stay unknown, changed files keep becoming new Documents, and every further gap needs an upstream change that the maintainer has said he won't take.
- **Support both Companion Mode and direct Paperless-ngx.** That makes three code paths for two archives, and the Companion one is the weakest of them. Rejected.

## Consequences

- **A second `InstanceClient` implementation** against Paperless-ngx, with its own fake. The trait must treat "the outcome arrives later" (polling a task) as a normal result, not as the Companion Mode exception it is today.
- **We follow Paperless-ngx API changes ourselves.** We request an explicit API version in the `Accept` header (`version=9` for 2.x, `10` for 3.x) and test both. API 10 changes the task format: statuses are lowercase and the outcome moves to `result_data`. This is exactly what broke #1087.
- **Minimum Paperless-ngx version:** 2.16 (API 9) for upload, outcomes and the Duplicate check; 3.0 (API 10) for Document Versions.
- **Duplicates on Paperless-ngx 3.x** are consumed by default and flagged in `duplicate_documents`. The client records the Local File as a Duplicate whose Linked Document is the existing Document, as in the Built-in Archive, so a later change becomes a Document Version of that Document. The Document Paperless-ngx created is kept as a Duplicate Copy: the client points it out and never deletes it. With `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` the task fails as a Duplicate instead, and there is no Duplicate Copy.
- **A Document Version that is a Duplicate** (#28). Paperless-ngx runs its duplicate check for `update_version/` too. By default it keeps the version anyway. With `PAPERLESS_CONSUMER_DELETE_DUPLICATES=true` the task fails with `duplicate_of`: the newest row with that content, which can be the Linked Document itself or one of its versions (a file changed back), another Document, a version row of another Document, or a trashed one. The Local File keeps its Linked Document and is recorded as a Duplicate, so its content is not sent again and later changes stay versions of the same Document. Re-linking to the Document Paperless-ngx names was rejected: it would move the file's history to an unrelated Document, and a version row would first have to be resolved to its Document. The Built-in Archive never answers a version upload as a Duplicate.
- **Password sign-in only fetches the API Token.** The user can paste the token or sign in with username and password (`POST /api/token/`). Either way the client keeps and uses only the API Token; the password is never stored. Paperless-ngx has one token per user, so it is shared with the user's other apps.
- **Vocabulary** (GLOSSARY.md): "Instance" now covers a Paperless-AI Instance and a Paperless-ngx Instance. The credential is an API Key (Paperless-AI) or an API Token (Paperless-ngx). Companion Mode stays in the glossary only as the mode the client refuses. Libraries and Processing Status exist only on a Paperless-AI Instance.
- **The Companion Mode warning, `forwarded` handling and the Companion branches** in the sync engine and UI are removed. Existing Accounts on a Companion Mode Instance are moved to the new connect flow on the next start.
