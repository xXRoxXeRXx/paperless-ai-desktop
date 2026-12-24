-- Sent Files (#59): a file the user sent from the file manager is a row of `local_files` too, so it
-- goes through the same queue, but it belongs to no Watched Folder. It names the directory it was
-- sent from in `sent_from` instead, and its `relative_path` is the file name.
--
-- SQLite cannot drop the NOT NULL of `watched_folder_id`, so the table is copied. What the other
-- columns mean is in 0001_initial.sql.
CREATE TABLE local_files_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    watched_folder_id INTEGER REFERENCES watched_folders(id) ON DELETE CASCADE,
    sent_from TEXT,
    relative_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    sha256 TEXT,
    md5 TEXT,
    state TEXT NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'synchronized', 'duplicate', 'failed')),
    linked_document_id INTEGER,
    duplicate_copy_document_id INTEGER,
    last_uploaded_sha256 TEXT,
    upload_started_sha256 TEXT,
    task_id TEXT,
    task_sha256 TEXT,
    task_started_at INTEGER,
    task_version_of INTEGER,
    failure_code TEXT,
    failure_reason TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER,
    updated_at INTEGER NOT NULL,
    UNIQUE (watched_folder_id, relative_path),
    CHECK ((watched_folder_id IS NULL) = (sent_from IS NOT NULL))
);

INSERT INTO local_files_new (
    id, watched_folder_id, relative_path, size, mtime, sha256, md5, state, linked_document_id,
    duplicate_copy_document_id, last_uploaded_sha256, upload_started_sha256, task_id, task_sha256,
    task_started_at, task_version_of, failure_code, failure_reason, attempts, next_attempt_at,
    updated_at
)
SELECT
    id, watched_folder_id, relative_path, size, mtime, sha256, md5, state, linked_document_id,
    duplicate_copy_document_id, last_uploaded_sha256, upload_started_sha256, task_id, task_sha256,
    task_started_at, task_version_of, failure_code, failure_reason, attempts, next_attempt_at,
    updated_at
FROM local_files;

DROP TABLE local_files;
ALTER TABLE local_files_new RENAME TO local_files;

CREATE INDEX idx_local_files_state_due ON local_files(state, next_attempt_at);
CREATE INDEX idx_local_files_awaiting ON local_files(task_sha256, next_attempt_at)
    WHERE task_sha256 IS NOT NULL;
CREATE UNIQUE INDEX idx_local_files_sent ON local_files(sent_from, relative_path)
    WHERE sent_from IS NOT NULL;
