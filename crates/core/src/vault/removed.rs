//! Deleting what has no version in the history: a folder in one go, and a large file.
//!
//! Notes and attachments go to the history like after any other deletion. What is too large for it,
//! or no note and no attachment, moves to the private state. So everything can come back.
use super::*;
use std::time::SystemTime;

/// A version of a file whose content is not read for it.
const LARGE: &str = "large:";
const KEPT: &str = "kept:";

fn stamp(meta: &fs::Metadata) -> (u64, SystemTime) {
    (
        meta.len(),
        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    )
}
/// Moves a file, also to another disk. The original goes only after the copy was read back.
fn carry(from: &Path, to: &Path) -> Result<()> {
    ensure!(!to.try_exists()?, t("That name is already in use."));
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let parent = to.parent().context(t("Destination not found."))?;
    let copy = copied(from, parent)?;
    copy.persist_noclobber(to)?;
    if let Err(problem) = fs::remove_file(from) {
        let _ = fs::remove_file(to);
        return Err(problem.into());
    }
    Ok(())
}
fn digest(mut from: impl Read, mut to: impl Write) -> Result<String> {
    let (mut sum, mut buffer) = (Sha256::new(), vec![0; 128 * 1024]);
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            return Ok(format!("{:x}", sum.finalize()));
        }
        sum.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
    }
}
fn copied(from: &Path, folder: &Path) -> Result<tempfile::NamedTempFile> {
    let before = stamp(&fs::metadata(from)?);
    let mut copy = tempfile::Builder::new()
        .prefix(".sanukite-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    let sum = digest(File::open(from)?, &mut copy)?;
    copy.as_file().sync_all()?;
    ensure!(
        digest(File::open(copy.path())?, std::io::sink())? == sum
            && stamp(&fs::metadata(from)?) == before,
        t("The original file changed.")
    );
    let times = fs::FileTimes::new().set_modified(before.1);
    let _ = copy.as_file().set_times(times);
    Ok(copy)
}

/// A path in the vault, where it is on the disk and what it was when it was looked at.
type Entry = (String, PathBuf, fs::Metadata);

struct Gone {
    path: String,
    history: Option<String>,
    kept: Option<String>,
}

impl Vault {
    fn kept_at(&self, name: &str) -> PathBuf {
        self.state.join("removed").join(name)
    }

    /// The version of a file that is too large to read for one, or nothing for any other.
    pub(super) fn large_version(&self, path: &str) -> Result<Option<String>> {
        let Ok(meta) = fs::metadata(self.locate(path, false)?) else {
            return Ok(None);
        };
        if !meta.is_file() || meta.len() <= MAX_FILE as u64 {
            return Ok(None);
        }
        let (size, at) = stamp(&meta);
        let at = at
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        Ok(Some(format!("{LARGE}{size}:{}", at.as_nanos())))
    }
    fn expect_large(&self, path: &str, version: &str) -> Result<PathBuf> {
        ensure!(
            self.large_version(path)?.as_deref() == Some(version),
            t("The original file changed.")
        );
        self.locate(path, false)
    }
    fn free_place(&self, path: &str) -> Result<PathBuf> {
        let place = self.locate(path, true)?;
        ensure!(!place.try_exists()?, t("That name is already in use."));
        let parent = place.parent().context(t("Destination not found."))?;
        fs::create_dir_all(parent)?;
        Ok(place)
    }
    pub(super) fn move_large(&self, path: &str, version: &str, to: &str) -> Result<()> {
        let from = self.expect_large(path, version)?;
        fs::rename(from, self.free_place(to)?)?;
        self.large_moved(path, to)
    }
    /// What an earlier, smaller state of the file left in the history goes with it. Its copy at the
    /// sync destination is not this file any more.
    pub(super) fn large_moved(&self, path: &str, to: &str) -> Result<()> {
        let tx = writing(&self.db)?;
        Self::take_history(&tx, path, to)?;
        Self::gone(&tx, path)?;
        tx.commit()?;
        Ok(())
    }
    pub(super) fn copy_large(&self, path: &str, version: &str, to: &str) -> Result<()> {
        let from = self.expect_large(path, version)?;
        let place = self.free_place(to)?;
        let folder = place.parent().context(t("Destination not found."))?;
        copied(&from, folder)?.persist_noclobber(&place)?;
        Ok(())
    }
    pub(super) fn remove_large(&self, path: &str, version: &str) -> Result<()> {
        let from = self.expect_large(path, version)?;
        let size = fs::metadata(&from)?.len();
        let (deletion, kept) = (id(), id());
        let tx = writing(&self.db)?;
        tx.execute(
            "INSERT INTO deletions(id,folder,folders,ready) VALUES(?,'','[]',0)",
            [&deletion],
        )?;
        tx.execute(
            "INSERT INTO deleted VALUES(?,?,NULL,?,?)",
            params![deletion, path, kept, size as i64],
        )?;
        tx.commit()?;
        let moved = self.keep(&from, &kept);
        // Also after a failure: what did not go is not listed as deleted.
        self.finish_deletions()?;
        moved
    }
    fn keep(&self, from: &Path, name: &str) -> Result<()> {
        let place = self.kept_at(name);
        fs::create_dir_all(place.parent().context(t("Destination not found."))?)?;
        carry(from, &place)
    }
    /// The next sync sends the deletion, and every window learns from it that the file went.
    fn gone(tx: &Transaction<'_>, path: &str) -> Result<()> {
        if portable(path) && allowed(path) {
            tx.execute(
                "INSERT OR REPLACE INTO outbox VALUES(?,?,NULL)",
                params![path, id()],
            )?;
        } else {
            tx.execute("DELETE FROM outbox WHERE path=?", [path])?;
        }
        Ok(())
    }

    /// Everything in a folder, with names that start with a dot. Nothing may be a link.
    fn inside(&self, source: &Path) -> Result<(Vec<Entry>, Vec<String>)> {
        let (mut files, mut folders) = (vec![], vec![]);
        for entry in WalkDir::new(source).min_depth(1) {
            let entry = entry?;
            ensure!(
                !entry.file_type().is_symlink(),
                t("The folder contains unsupported links.")
            );
            let meta = entry.metadata()?;
            check_entry(&meta)?;
            let path = self.relative_path(entry.path())?;
            if meta.is_dir() {
                folders.push(path);
            } else {
                files.push((path, entry.into_path(), meta));
            }
        }
        Ok((files, folders))
    }
    pub(super) fn folder_contents(&self, _path: &str, source: &Path) -> Result<Value> {
        let (files, folders) = self.inside(source)?;
        let shown = |path: &str| !path.split('/').any(|name| name.starts_with('.'));
        let notes = files
            .iter()
            .filter(|(path, ..)| note_path(path) && shown(path));
        Ok(json!({
            "notes": notes.count(),
            "files": files.iter().filter(|(path, ..)| shown(path)).count(),
            "folders": folders.iter().filter(|path| shown(path)).count(),
        }))
    }

    /// The caller holds both locks.
    pub(super) fn remove_folder(&self, path: &str, source: &Path) -> Result<Value> {
        ensure!(
            !self.unfinished_below(&[path])?,
            t("Check drafts or sync conflicts first.")
        );
        let (files, folders) = self.inside(source)?;
        let deletion = id();
        // Everything that can fail while it is read does so before the first file goes.
        let tx = writing(&self.db)?;
        tx.execute(
            "INSERT INTO deletions(id,folder,folders,ready) VALUES(?,?,?,0)",
            params![deletion, path, serde_json::to_string(&folders)?],
        )?;
        let mut going = vec![];
        for (name, place, meta) in &files {
            // A name that only this system allows could not be written again from the history.
            let small = allowed(name) && portable(name) && meta.len() <= MAX_FILE as u64;
            let (mut history, mut kept) = (None, None);
            if small {
                let body = self.bytes(name)?.context(t("Source file not found."))?;
                let version = id();
                tx.execute(
                    "INSERT INTO history VALUES(?,?,?,?)",
                    params![version, name, hash(&body), body],
                )?;
                history = Some(version);
            } else {
                kept = Some(id());
            }
            tx.execute(
                "INSERT INTO deleted VALUES(?,?,?,?,?)",
                params![deletion, name, history, kept, meta.len() as i64],
            )?;
            going.push((place, stamp(meta), kept));
        }
        tx.commit()?;
        let removed = (|| -> Result<()> {
            for (place, before, kept) in &going {
                ensure!(
                    stamp(&fs::symlink_metadata(place)?) == *before,
                    t("The file changed before deletion.")
                );
                match kept {
                    Some(name) => self.keep(place, name)?,
                    None => fs::remove_file(place)?,
                }
            }
            Ok(())
        })();
        if let Err(problem) = removed {
            // All of the folder stays when a part of it cannot go.
            self.finish_deletions()?;
            let _ = self.restore_folder(&deletion);
            return Err(problem);
        }
        for folder in folders.iter().rev() {
            // A file that came meanwhile keeps its folder.
            let _ = fs::remove_dir(self.root.join(folder));
        }
        let _ = fs::remove_dir(source);
        self.finish_deletions()?;
        self.take_bookmarks(path)?;
        let _ = self.index_ops("index", &json!({}));
        let notes = files.iter().filter(|(name, ..)| note_path(name)).count();
        Ok(json!({"id":deletion,"path":path,"files":files.len(),"notes":notes}))
    }

    /// Takes over which files of a deletion went, also after a crash in the middle of it.
    pub(super) fn finish_deletions(&self) -> Result<()> {
        let open: Vec<String> = self
            .db
            .prepare("SELECT id FROM deletions WHERE ready=0")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for deletion in open {
            let rows = self.members(&deletion)?;
            let tx = writing(&self.db)?;
            for row in rows {
                let place = self.root.join(&row.path);
                let went = match &row.kept {
                    Some(name) => self.kept_at(name).is_file(),
                    None => matches!(place.try_exists(), Ok(false)),
                };
                if went {
                    Self::gone(&tx, &row.path)?;
                    continue;
                }
                tx.execute(
                    "DELETE FROM deleted WHERE deletion=? AND path=?",
                    params![deletion, row.path],
                )?;
                if let Some(version) = row.history {
                    tx.execute("DELETE FROM history WHERE id=?", [version])?;
                }
            }
            tx.execute("UPDATE deletions SET ready=1 WHERE id=?", [&deletion])?;
            tx.commit()?;
        }
        self.forget_empty_deletions()
    }
    fn members(&self, deletion: &str) -> Result<Vec<Gone>> {
        Ok(self
            .db
            .prepare("SELECT path,history,kept FROM deleted WHERE deletion=? ORDER BY path")?
            .query_map([deletion], |row| {
                Ok(Gone {
                    path: row.get(0)?,
                    history: row.get(1)?,
                    kept: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    fn forget_empty_deletions(&self) -> Result<()> {
        self.db.execute(
            "DELETE FROM deletions WHERE ready=1 AND folders='[]'
             AND NOT EXISTS(SELECT 1 FROM deleted WHERE deletion=deletions.id)",
            [],
        )?;
        Ok(())
    }

    /// The folders that can come back in one go, the latest first.
    pub(super) fn deleted_folders(&self) -> Result<Value> {
        let rows = self
            .db
            .prepare(
                "SELECT id,folder,created FROM deletions WHERE ready=1 AND folder<>''
                 ORDER BY created DESC,rowid DESC",
            )?
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut found = vec![];
        for (deletion, path, created) in rows {
            let missing = self
                .members(&deletion)?
                .iter()
                .filter(|row| matches!(self.root.join(&row.path).try_exists(), Ok(false)))
                .count();
            if missing > 0 {
                found.push(json!({"id":deletion,"path":path,"files":missing,"deleted":created}));
            }
        }
        Ok(json!(found))
    }
    /// A file that is there again by now stays as it is.
    pub(super) fn restore_folder(&self, deletion: &str) -> Result<Value> {
        let (folder, folders): (String, String) = self
            .db
            .query_row(
                "SELECT folder,folders FROM deletions WHERE id=?",
                [deletion],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .context(t("No local version available to restore."))?;
        for path in std::iter::once(folder.clone()).chain(serde_json::from_str::<Vec<_>>(&folders)?)
        {
            // Names that start with a dot are no folders of the vault, but they were in this one.
            let place = self.root.join(&path);
            if !place.is_dir() {
                fs::create_dir_all(place)?;
            }
        }
        let (mut restored, mut skipped) = (0, vec![]);
        for row in self.members(deletion)? {
            let place = self.root.join(&row.path);
            let free = matches!(place.try_exists(), Ok(false));
            let back = match (&row.kept, &row.history) {
                _ if !free => Err(anyhow::anyhow!("taken")),
                (Some(name), _) => {
                    carry(&self.kept_at(name), &place).and_then(|()| self.back(&row.path))
                }
                (_, Some(version)) => self
                    .db
                    .query_row("SELECT body FROM history WHERE id=?", [version], |r| {
                        r.get::<_, Vec<u8>>(0)
                    })
                    .map_err(Into::into)
                    .and_then(|body| {
                        ensure!(!self.has_unresolved_changes(&row.path)?, "waits");
                        self.commit(&row.path, "", Some(&body), true)
                    }),
                _ => Ok(()),
            };
            if back.is_err() {
                skipped.push(row.path);
                continue;
            }
            restored += 1;
            self.give_bookmark(&row.path)?;
            self.db.execute(
                "DELETE FROM deleted WHERE deletion=? AND path=?",
                params![deletion, row.path],
            )?;
        }
        self.db.execute(
            "DELETE FROM deletions WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM deleted WHERE deletion=?1)",
            [deletion],
        )?;
        let _ = self.index_ops("index", &json!({}));
        Ok(json!({"path":folder,"restored":restored,"skipped":skipped}))
    }

    /// The bookmark of a note, or those of a folder, wait for the notes to come back.
    pub(super) fn take_bookmarks(&self, path: &str) -> Result<()> {
        let tx = writing(&self.db)?;
        for step in [
            "DELETE FROM unmarked WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'",
            "INSERT INTO unmarked SELECT path FROM bookmarks
             WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/' ORDER BY rowid",
            "DELETE FROM bookmarks WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'",
        ] {
            tx.execute(step, [path])?;
        }
        Ok(tx.commit()?)
    }
    pub(super) fn give_bookmark(&self, path: &str) -> Result<()> {
        if self
            .db
            .execute("DELETE FROM unmarked WHERE path=?", [path])?
            > 0
        {
            self.db
                .execute("INSERT OR IGNORE INTO bookmarks VALUES(?)", [path])?;
        }
        Ok(())
    }

    /// A file that came back alone does not belong to its deleted folder any more.
    pub(super) fn leave_deletion(&self, path: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM deleted WHERE path=? AND kept IS NULL", [path])?;
        self.forget_empty_deletions()
    }

    /// A file that never was at a sync destination has no deletion to send either.
    fn back(&self, path: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM outbox WHERE path=?1 AND body IS NULL
             AND NOT EXISTS(SELECT 1 FROM shadow WHERE path=?1)",
            [path],
        )?;
        Ok(())
    }
    /// Files outside the history that can come back to where they were.
    pub(super) fn kept_files(&self) -> Result<Vec<String>> {
        let rows = self
            .db
            .prepare("SELECT path,kept FROM deleted WHERE kept IS NOT NULL")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        Ok(rows
            .into_iter()
            .filter(|(path, name)| {
                !path.split('/').any(|part| part.starts_with('.'))
                    && self.kept_at(name).is_file()
                    && matches!(self.root.join(path).try_exists(), Ok(false))
            })
            .map(|(path, _)| path)
            .collect())
    }
    fn kept_name(&self, path: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT kept FROM deleted WHERE path=? AND kept IS NOT NULL ORDER BY rowid DESC",
                [path],
                |row| row.get(0),
            )
            .optional()?)
    }
    /// The same as `missing_note` for a file outside the history. The caller holds the edit lock.
    pub(super) fn kept_file(&self, path: &str, restore: Option<&str>) -> Result<Option<Value>> {
        let Some(name) = self.kept_name(path)? else {
            return Ok(None);
        };
        let kept = self.kept_at(&name);
        let Ok(meta) = fs::metadata(&kept) else {
            return Ok(None);
        };
        let place = self.root.join(path);
        ensure!(
            !place.try_exists()?,
            t("A note already exists at the original location.")
        );
        let version = format!("{KEPT}{name}");
        if let Some(expected) = restore {
            ensure!(version == expected, t("Review the version again."));
            fs::create_dir_all(place.parent().context(t("Destination not found."))?)?;
            carry(&kept, &place)?;
            self.db
                .execute("DELETE FROM deleted WHERE kept=?", [name])?;
            self.back(path)?;
            self.forget_empty_deletions()?;
        }
        Ok(Some(
            json!({"path":path,"version":version,"text":null,"size":meta.len()}),
        ))
    }
    /// Erases the files outside the history. The caller holds the edit lock.
    pub(super) fn erase_kept(&self, path: &str) -> Result<()> {
        while let Some(name) = self.kept_name(path)? {
            match fs::remove_file(self.kept_at(&name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => self
                    .db
                    .execute("DELETE FROM deleted WHERE kept=?", [name])?,
            };
        }
        self.db
            .execute("DELETE FROM deleted WHERE path=?", [path])?;
        self.forget_empty_deletions()
    }
}
