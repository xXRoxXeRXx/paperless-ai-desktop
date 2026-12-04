-- The remote checksum index: the checksums of every Document the API Key can read on a Built-in
-- Archive Instance, used to recognise Duplicates without uploading. Empty in Companion Mode, where
-- the Instance reports no checksums. `modified` is the Document's `modified` value as the API
-- returns it (ISO 8601 text).
CREATE TABLE remote_checksums (
    document_id INTEGER PRIMARY KEY,
    sha256 TEXT,
    original_sha256 TEXT,
    modified TEXT NOT NULL
);

CREATE INDEX idx_remote_checksums_sha256 ON remote_checksums(sha256) WHERE sha256 IS NOT NULL;
CREATE INDEX idx_remote_checksums_original_sha256 ON remote_checksums(original_sha256)
    WHERE original_sha256 IS NOT NULL;
