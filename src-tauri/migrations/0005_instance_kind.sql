-- The kind of Instance the local Synchronization state belongs to (ADR-0004). Every binding made
-- before this migration belongs to a Paperless-AI Instance.
ALTER TABLE account_binding ADD COLUMN kind TEXT NOT NULL DEFAULT 'paperlessAi';
