-- MD5 of a Local File's current content, kept next to sha256 under the same size + mtime rule.
-- Computed only for an Instance that looks Documents up by MD5 (Paperless-ngx 2.x); SHA-256 stays
-- the identity of the content everywhere else.
ALTER TABLE local_files ADD COLUMN md5 TEXT;
