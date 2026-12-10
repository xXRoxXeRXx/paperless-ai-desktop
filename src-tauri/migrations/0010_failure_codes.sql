-- Failure reasons the app gives itself are stored as a code the frontend translates
-- (failure::FailureCode), no longer as English text. The text column keeps the Instance's own
-- message, or a technical detail that goes with a code.
ALTER TABLE local_files ADD COLUMN failure_code TEXT;
ALTER TABLE activity ADD COLUMN reason_code TEXT;

-- The English texts earlier versions wrote become codes. Any other text stays as it is.
UPDATE local_files SET failure_code = 'rejected', failure_reason = NULL
    WHERE failure_reason = 'The Instance rejected the file.';
UPDATE local_files SET failure_code = 'storeFailed', failure_reason = NULL
    WHERE failure_reason = 'The Instance could not store the file.';
UPDATE local_files SET failure_code = 'noOutcome', failure_reason = NULL
    WHERE failure_reason = 'Paperless-ngx did not report an outcome';
UPDATE local_files SET failure_code = 'taskRevoked', failure_reason = NULL
    WHERE failure_reason = 'Paperless-ngx cancelled the task.';
UPDATE local_files SET failure_code = 'consumeFailed', failure_reason = NULL
    WHERE failure_reason = 'Paperless-ngx could not consume the file.';
UPDATE local_files SET failure_code = 'unreadable', failure_reason = substr(failure_reason, 29)
    WHERE failure_reason LIKE 'The file could not be read: %';
UPDATE local_files SET failure_code = 'lookupFailed', failure_reason = substr(failure_reason, 48)
    WHERE failure_reason LIKE 'The Instance could not be asked for this file: %';

UPDATE activity SET reason_code = 'rejected', reason = NULL
    WHERE reason = 'The Instance rejected the file.';
UPDATE activity SET reason_code = 'storeFailed', reason = NULL
    WHERE reason = 'The Instance could not store the file.';
UPDATE activity SET reason_code = 'noOutcome', reason = NULL
    WHERE reason = 'Paperless-ngx did not report an outcome';
UPDATE activity SET reason_code = 'taskRevoked', reason = NULL
    WHERE reason = 'Paperless-ngx cancelled the task.';
UPDATE activity SET reason_code = 'consumeFailed', reason = NULL
    WHERE reason = 'Paperless-ngx could not consume the file.';
