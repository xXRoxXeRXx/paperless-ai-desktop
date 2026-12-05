-- Crash safety without Idempotency-Key (Paperless-ngx): the content whose upload was started for
-- this Local File and has no answer yet. Set before the upload is sent; cleared once the Instance
-- answered (a task id, an outcome or a refusal). A row found with it set after a crash or a dropped
-- connection is first looked up by checksum before it is uploaded again.
ALTER TABLE local_files ADD COLUMN upload_started_sha256 TEXT;
