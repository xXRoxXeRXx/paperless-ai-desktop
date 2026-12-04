-- Key/value store for app settings. Values are JSON (see db::settings).
CREATE TABLE app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
