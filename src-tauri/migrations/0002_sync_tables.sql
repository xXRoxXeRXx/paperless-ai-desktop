-- Synchronization state. Timestamps are Unix milliseconds (UTC) unless noted.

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
    sha256 TEXT,
    state TEXT NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'synchronized', 'duplicate', 'failed')),
    linked_document_id INTEGER,
    last_uploaded_sha256 TEXT,
    task_id TEXT,
    failure_reason TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER,
    updated_at INTEGER NOT NULL,
    UNIQUE (watched_folder_id, relative_path)
);

CREATE INDEX idx_local_files_state_due ON local_files(state, next_attempt_at);

-- Single row: whether Synchronization is paused, and the cursor of the remote checksum index.
-- remote_index_synced_at is the value sent back to the Instance as `modifiedFrom` (ISO-8601 text).
CREATE TABLE sync_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
    remote_index_synced_at TEXT
);

INSERT INTO sync_state (id) VALUES (1);

-- Single row: the Account (Instance URL + user) the local state belongs to.
CREATE TABLE account_binding (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    instance_url TEXT NOT NULL,
    user_id TEXT NOT NULL
);
