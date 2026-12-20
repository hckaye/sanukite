PRAGMA application_id=1397444180;
PRAGMA user_version=1;

-- Includes TLS state so a backup is a consistent, single snapshot.
CREATE TABLE identity (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    root BLOB NOT NULL,
    private_key TEXT NOT NULL,
    origin TEXT,
    public INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE vaults (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE invites (
    digest BLOB PRIMARY KEY,
    vault TEXT NOT NULL REFERENCES vaults(id),
    expires INTEGER NOT NULL
);
CREATE TABLE devices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    digest BLOB NOT NULL UNIQUE,
    vault TEXT NOT NULL REFERENCES vaults(id)
);
CREATE TABLE changes (
    vault TEXT NOT NULL REFERENCES vaults(id) ON UPDATE CASCADE,
    seq INTEGER NOT NULL,
    change_id TEXT NOT NULL,
    path TEXT NOT NULL,
    base INTEGER NOT NULL,
    data BLOB, -- NULL is a tombstone. An empty file is a zero-length BLOB.
    PRIMARY KEY(vault, seq),
    UNIQUE(vault, change_id)
);
CREATE INDEX path_head ON changes(vault,path,seq DESC);
