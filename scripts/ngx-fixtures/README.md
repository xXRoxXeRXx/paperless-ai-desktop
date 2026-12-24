# Paperless-ngx fixtures

Records real answers of Paperless-ngx into `src-tauri/tests/fixtures/ngx/` (US-004 of the
Paperless-ngx PRD). The servers are throwaway: SQLite inside the container, a fixed admin password,
bound to 127.0.0.1 only.

```sh
cd scripts/ngx-fixtures
docker compose up -d          # 2.16.3 on :18216, 3.5.1 on :18351, 3.5.1 with
                              # PAPERLESS_CONSUMER_DELETE_DUPLICATES on :18352
# wait until http://127.0.0.1:<port>/api/ answers (migrations take about a minute)
python record.py http://127.0.0.1:18216 9  ngx-2.16.3-api9  ../../src-tauri/tests/fixtures/ngx stored duplicate failed unsupported
python record.py http://127.0.0.1:18351 10 ngx-3.5.1-api10  ../../src-tauri/tests/fixtures/ngx list stored duplicate failed unsupported version
python record.py http://127.0.0.1:18352 10 ngx-3.5.1-api10-delete-duplicates ../../src-tauri/tests/fixtures/ngx duplicate
docker compose down -v
```

Each fixture names the server version (`paperless_ngx_version`, `x_api_version`) and holds the
exchanges in order: the `post_document/` answer, a pending poll when one was seen, the final task,
and for Duplicates the Document detail. No token or password is recorded. Document ids depend on
what the server held before: after re-recording, update the expected ids in
`src-tauri/src/instance/ngx/tasks.rs` (`fixtures()`) and, for the version fixture,
`src-tauri/src/instance/ngx/documents.rs` (`recorded_document_version_replays`); `every_fixture_file_is_covered` fails for a
fixture without an expectation. `list` needs a server without Documents, so record it first; its
expectations are in `recorded_document_list_replays`.

The same servers run the end-to-end check of the client:

```sh
TOKEN=$(curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"fixture-only-password"}' http://127.0.0.1:18351/api/token/ | jq -r .token)
cd src-tauri && PAD_NGX_URL=http://127.0.0.1:18351 PAD_NGX_TOKEN=$TOKEN cargo test real_server -- --ignored
# runs real_server_upload_and_duplicate, real_server_checksum_lookup_and_version and
# real_server_remote_checksum_index (3.x only, needs a Document on the server)
```
