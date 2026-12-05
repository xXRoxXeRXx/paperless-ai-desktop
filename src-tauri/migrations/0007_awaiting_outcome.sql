-- Waiting for the outcome of an upload (Paperless-ngx answers an upload with a task id only).
-- While `task_sha256` is set, the Local File stays `pending` (Queued Synchronization) but is not
-- taken by the queue: the poller asks for the outcome of `task_id` whenever `next_attempt_at` is
-- due. `task_sha256` is the content that was uploaded, `task_started_at` (Unix ms) when, and
-- `task_version_of` the Linked Document a Document Version was uploaded to (NULL for a new upload).
ALTER TABLE local_files ADD COLUMN task_sha256 TEXT;
ALTER TABLE local_files ADD COLUMN task_started_at INTEGER;
ALTER TABLE local_files ADD COLUMN task_version_of INTEGER;

-- The Duplicate Copy Paperless-ngx >= 3.0 keeps of a Duplicate (unless
-- PAPERLESS_CONSUMER_DELETE_DUPLICATES is set). The app never deletes it.
ALTER TABLE local_files ADD COLUMN duplicate_copy_document_id INTEGER;
ALTER TABLE activity ADD COLUMN duplicate_copy_document_id INTEGER;

CREATE INDEX idx_local_files_awaiting ON local_files(task_sha256, next_attempt_at)
    WHERE task_sha256 IS NOT NULL;
