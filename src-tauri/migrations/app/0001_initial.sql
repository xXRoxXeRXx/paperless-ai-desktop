-- The app database (app.db): the Account list and the settings of the app itself. Everything that
-- belongs to one Account lives in that Account's own file (migrations/account, ADR-0006).

-- Settings of the app as JSON values by key (see db::settings).
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- The Accounts of the client. AUTOINCREMENT: an id is never reused, because it names the Account's
-- database file. `name` is the Account Name, which starts as the display name. `added_at` is Unix
-- milliseconds (UTC).
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('paperlessAi', 'paperlessNgx')),
    instance_url TEXT NOT NULL,
    user_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    name TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    UNIQUE (kind, instance_url, user_id)
);
