-- What was deleted in one go, so that it can come back in one go. A folder has its name and the
-- folders below it. `ready` is 0 while the files go.
CREATE TABLE IF NOT EXISTS deletions(id TEXT PRIMARY KEY,folder TEXT NOT NULL,folders TEXT NOT NULL,created INTEGER NOT NULL DEFAULT(unixepoch()),ready INTEGER NOT NULL);
-- Its files. `history` names the version in the history, or `kept` the file in the folder
-- "removed" of the private state, for what is too large or no note and no attachment.
CREATE TABLE IF NOT EXISTS deleted(deletion TEXT NOT NULL,path TEXT NOT NULL,history TEXT,kept TEXT,size INTEGER NOT NULL,PRIMARY KEY(deletion,path));
CREATE INDEX IF NOT EXISTS deleted_paths ON deleted(path);
-- Deleted notes that had a bookmark, which comes back with them.
CREATE TABLE IF NOT EXISTS unmarked(path TEXT PRIMARY KEY);
