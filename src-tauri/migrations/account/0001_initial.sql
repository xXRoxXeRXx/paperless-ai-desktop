-- The database of one Account (accounts/<id>.db): its Watched Folders, Local Files, Activity, remote
-- checksum index, pause state and what is known about its Instance (ADR-0006). Timestamps are Unix
-- milliseconds (UTC) unless noted.

-- What the Instance last reported and the Account's own settings, as JSON values by key (see
-- db::settings).
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- A configured local directory. Removable Watched Folders also store the volume they live on and
-- their path relative to the volume root, so they survive a changed drive letter or mount point.
CREATE TABLE watched_folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    volume_id TEXT,
    relative_path TEXT,
    exclusion_patterns TEXT NOT NULL DEFAULT '[]',
    added_at INTEGER NOT NULL,
    CHECK ((volume_id IS NULL) = (relative_path IS NULL))
);

CREATE INDEX idx_watched_folders_volume ON watched_folders(volume_id) WHERE volume_id IS NOT NULL;

-- One row per Local File the client has discovered.
CREATE TABLE local_files (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    watched_folder_id INTEGER NOT NULL REFERENCES watched_folders(id) ON DELETE CASCADE,
    relative_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    -- The identity of the content; reused while size and mtime stay the same.
    sha256 TEXT,
    -- Under the same rule, only for an Instance that looks Documents up by MD5 (Paperless-ngx 2.x).
    md5 TEXT,
    state TEXT NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'synchronized', 'duplicate', 'failed')),
    linked_document_id INTEGER,
    -- The Duplicate Copy Paperless-ngx >= 3.0 keeps of a Duplicate (unless
    -- PAPERLESS_CONSUMER_DELETE_DUPLICATES is set). The app never deletes it.
    duplicate_copy_document_id INTEGER,
    last_uploaded_sha256 TEXT,
    -- Crash safety without Idempotency-Key (Paperless-ngx): the content whose upload was started and
    -- has no answer yet. Set before the upload is sent; cleared once the Instance answered (a task
    -- id, an outcome or a refusal). A row found with it set after a crash or a dropped connection is
    -- first looked up by checksum before it is uploaded again.
    upload_started_sha256 TEXT,
    -- Waiting for the outcome of an upload (Paperless-ngx answers an upload with a task id only).
    -- While `task_sha256` is set, the row stays `pending` (Queued Synchronization) but is not taken
    -- by the queue: the poller asks for the outcome of `task_id` whenever `next_attempt_at` is due.
    -- `task_sha256` is the content that was uploaded, `task_started_at` when, and `task_version_of`
    -- the Linked Document a Document Version was uploaded to (NULL for a new upload).
    task_id TEXT,
    task_sha256 TEXT,
    task_started_at INTEGER,
    task_version_of INTEGER,
    -- Why it failed: a code the frontend translates (failure::FailureCode), and the Instance's own
    -- message or a technical detail that goes with the code.
    failure_code TEXT,
    failure_reason TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER,
    updated_at INTEGER NOT NULL,
    UNIQUE (watched_folder_id, relative_path)
);

CREATE INDEX idx_local_files_state_due ON local_files(state, next_attempt_at);
CREATE INDEX idx_local_files_awaiting ON local_files(task_sha256, next_attempt_at)
    WHERE task_sha256 IS NOT NULL;

-- Single row: whether Synchronization is paused, and the cursor of the remote checksum index.
-- remote_index_synced_at is the value sent back to the Instance as `modifiedFrom` (ISO-8601 text).
CREATE TABLE sync_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
    remote_index_synced_at TEXT
);

INSERT INTO sync_state (id) VALUES (1);

-- The remote checksum index: the checksums of every Document the API Key can read on a Paperless-AI
-- Instance, used to recognise Duplicates without uploading. Stays empty for a Paperless-ngx Instance,
-- which is asked for each checksum. `modified` is the Document's `modified` value as the API returns
-- it (ISO 8601 text).
CREATE TABLE remote_checksums (
    document_id INTEGER PRIMARY KEY,
    sha256 TEXT,
    original_sha256 TEXT,
    modified TEXT NOT NULL
);

CREATE INDEX idx_remote_checksums_sha256 ON remote_checksums(sha256) WHERE sha256 IS NOT NULL;
CREATE INDEX idx_remote_checksums_original_sha256 ON remote_checksums(original_sha256)
    WHERE original_sha256 IS NOT NULL;

-- The Activity log: what the client did recently (uploads, Duplicates, Document Versions, Failed
-- Synchronizations). Only the newest 500 rows are kept. The file is named by its Watched Folder
-- path and relative path as text, so entries outlive a removed Watched Folder. `document_id` is
-- NULL for failures and when the Instance named no Document. `reason_code` and `reason` are as
-- `failure_code` and `failure_reason` of a Local File.
CREATE TABLE activity (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    occurred_at INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('uploaded', 'duplicate', 'versionUploaded', 'failed')),
    folder_path TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    document_id INTEGER,
    duplicate_copy_document_id INTEGER,
    reason_code TEXT,
    reason TEXT
);
