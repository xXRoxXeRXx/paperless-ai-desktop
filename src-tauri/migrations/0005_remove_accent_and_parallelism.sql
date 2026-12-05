-- The accent colour and the number of parallel uploads are no longer settings: the app uses
-- the default accent and uploads one Local File at a time.
DELETE FROM app_settings WHERE key IN ('ui.accent', 'upload_parallelism');
