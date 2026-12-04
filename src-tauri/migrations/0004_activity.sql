-- The Activity log: what the client did recently (uploads, Duplicates, Document Versions, Failed
-- Synchronizations). Only the newest 500 rows are kept. The file is named by its Watched Folder
-- path and relative path as text, so entries outlive a removed Watched Folder. `document_id` is
-- NULL when the Instance named no Document (Companion Mode `forwarded`) and for failures.
CREATE TABLE activity (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    occurred_at INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('uploaded', 'duplicate', 'versionUploaded', 'failed')),
    folder_path TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    document_id INTEGER,
    reason TEXT
);
