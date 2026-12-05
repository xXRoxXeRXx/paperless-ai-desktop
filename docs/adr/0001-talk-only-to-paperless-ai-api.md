---
status: partially superseded by ADR-0004
---

# Talk only to the Paperless-AI API, never to Paperless-ngx

The client talks exclusively to the Instance's own `/api/*` (authenticated with an API Key), in both the Built-in Archive and Companion Mode, exactly like the Paperless-AI mobile app (its ADR-0001). In Companion Mode the Instance forwards uploads to Paperless-ngx, so one client covers both modes, and we get Instance-only features a direct Paperless-ngx client would lose: idempotent uploads, intake/Processing Status polling, and the sync-client endpoints. The price is a minimum Instance version and no support for plain Paperless-ngx without Paperless-AI.

**Since ADR-0004** this holds for a Paperless-AI Instance (Built-in Archive) only. A Paperless-ngx server is reached directly as a Paperless-ngx Instance, and Paperless-AI in Companion Mode is not supported.
