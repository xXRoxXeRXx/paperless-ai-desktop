-- The tag of a Watched Folder (#58): every new upload from the folder carries it. NULL: no tag, as
-- for the Watched Folders of earlier versions.
ALTER TABLE watched_folders ADD COLUMN tag TEXT;

-- 1 while the last upload went without the tag, because the user may not view or create tags on the
-- Paperless-ngx Instance.
ALTER TABLE watched_folders ADD COLUMN tag_refused INTEGER NOT NULL DEFAULT 0;
