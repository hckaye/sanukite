BEGIN IMMEDIATE;
-- When a version was replaced. Versions kept before this table existed have no time.
CREATE TABLE IF NOT EXISTS replaced(id TEXT PRIMARY KEY,at INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS replacing AFTER INSERT ON history BEGIN
  INSERT OR IGNORE INTO replaced VALUES(new.id,unixepoch());
END;
-- The run of saves that a note is in: its last version, when the run last kept a version and
-- how much text it has removed since then.
CREATE TABLE IF NOT EXISTS typing(path TEXT PRIMARY KEY,version TEXT NOT NULL,since INTEGER NOT NULL,removed INTEGER NOT NULL);
PRAGMA user_version=4;
COMMIT;
