---
status: accepted
---

# `InstanceClient` names no feature of one kind of Instance

`InstanceClient` is the one interface the sync engine uses for both kinds of Instance (ADR-0004), but it was shaped by each of them: `upload` took an `idempotency_key` that the Paperless-ngx client ignored, `upload_outcome` answered `NotSupported` on a Paperless-AI Instance, and `HttpInstanceClient` answered checksum lookups from the local remote checksum index through a `SqlitePool` it might or might not hold (without it, the lookup silently found nothing).

From now on no `InstanceClient` method is implemented as "ignore the argument" or "always `NotSupported`". What one kind of Instance cannot do is expressed in the types:

- **Uploads describe the Local File.** `upload` takes an `UploadFile` (path, filename, and the SHA-256 the sync engine hashed). A client decides what to do with the hash: the Paperless-AI side sends it as `Idempotency-Key`, and the Paperless-ngx client does not use it. Only `PaperlessAiClient::upload_document` names the `Idempotency-Key`.
- **Outcomes that arrive later are a separate trait.** `UploadTasks::upload_outcome` belongs to an Instance that answers uploads with a task. `InstanceClient::upload_tasks()` returns `Some` for Paperless-ngx and `None` (the default) for Paperless-AI, which answers every upload at once. With `None`, the sync engine does not poll for outcomes.
- **The remote checksum index is a decorator, not part of the HTTP client.** `PaperlessAiClient` is the Paperless-AI API alone (session, sign-in, uploads, Document list) and is no longer a sub-trait of `InstanceClient`. `remote_index::PaperlessAiInstance` wraps it with the database: uploads go to the API, and checksum lookups read `remote_checksums`. `HttpInstanceClient` holds no database pool. Since #60, `remote_index::PaperlessNgxInstance` does the same for Paperless-ngx 3.x while many files are looked up; the Document list both indexes read is the trait `DocumentList`.

`upload_version` answering `NotSupported` on Paperless-ngx 2.x stays. It follows `Capabilities::document_versions`, which the sync engine checks first, and is not fixed by the kind of Instance.

## Considered Options

- **A flag in `Capabilities` for "uploads answer a task".** The engine would check the flag, but the method would still exist on every client, and the Paperless-AI client would still have to refuse it. Rejected in favour of the `Option<&dyn UploadTasks>` accessor, which makes the unsupported case impossible to call.
- **Look up checksums in the sync engine.** The engine would need to know which kind of Instance keeps a local index and which answers a request. That breaks the rule that the engine sees only `InstanceClient`. Rejected in favour of the decorator.

## Consequences

- The sync engine is built from `InstanceSession::sync_client`, which wraps a Paperless-AI client in `PaperlessAiInstance` and a Paperless-ngx client in `PaperlessNgxInstance`. Code that only needs the Paperless-AI API (sign-in, settings, refreshing the index) keeps using `PaperlessAiClient`.
- `FakeInstance::builtin()` seen through `InstanceClient` behaves like `PaperlessAiInstance` over a current index (`with_stale_checksum_index` simulates an index that is behind), so sync engine tests stay against the fake for both kinds of Instance.
