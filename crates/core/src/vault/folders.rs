use super::*;
use std::collections::HashMap;

/// A staged row of a folder move: the new name, the version, and the old name in place of
/// the old content. Earlier releases staged both contents as 2.
const MOVED: i64 = 4;

impl Vault {
    pub(super) fn folder_op(&self, op: &str, request: &Value) -> Result<Value> {
        if op == "folders" {
            let mut folders = vec![];
            for item in WalkDir::new(&self.root)
                .min_depth(1)
                .into_iter()
                .filter_entry(|e| {
                    e.file_type().is_dir()
                        && e.file_name().to_str().is_some_and(local_component)
                        && e.metadata().is_ok_and(|m| check_entry(&m).is_ok())
                })
            {
                // An unreadable folder is still listed. Only what it contains is unknown.
                match item {
                    Ok(item) => folders.push(self.relative_path(item.path())?),
                    Err(e) if e.depth() == 0 => return Err(e.into()),
                    Err(_) => (),
                }
            }
            folders.sort_by(|a, b| crate::order::compare(a, b));
            if request["sort"] == "nameDescending" {
                folders.reverse();
            }
            return Ok(json!(folders));
        }
        let path = field(request, "path")?;
        let _sync = if matches!(op, "moveFolder" | "deleteFolder") {
            Some(self.sync_lock()?)
        } else {
            None
        };
        let _guard = self.lock()?;
        let source = self.walk_as(path, op == "createFolder", true)?;
        if op == "createFolder" {
            ensure!(!source.try_exists()?, t("That name is already in use."));
            fs::create_dir_all(source)?;
            return Ok(Value::Null);
        }
        ensure!(source.is_dir(), t("Folder not found."));
        if op == "folderContents" {
            return self.folder_contents(path, &source);
        }
        if op == "deleteFolder" {
            if request["contents"] == true {
                return self.remove_folder(path, &source);
            }
            ensure!(
                fs::read_dir(&source)?.next().is_none(),
                t("The folder is not empty.")
            );
            fs::remove_dir(source)?;
            return Ok(Value::Null);
        }
        let links = Relink::asked(request);
        self.move_folder(path, &source, field(request, "to")?, links)
    }

    /// The caller holds both locks.
    pub(super) fn move_folder(
        &self,
        path: &str,
        source: &Path,
        to: &str,
        links: Relink,
    ) -> Result<Value> {
        let dest = self.walk_as(to, true, true)?;
        ensure!(
            !key(to).starts_with(&format!("{}/", key(path))),
            t("A folder cannot be moved into itself.")
        );
        ensure!(!dest.try_exists()?, t("That name is already in use."));
        ensure!(
            dest.parent().is_some_and(Path::is_dir),
            t("The destination folder does not exist.")
        );
        ensure!(
            !self.unfinished_below(&[path, to])?,
            t("A draft or conflict prevents the move.")
        );
        let mut mapping = HashMap::new();
        let mut large = vec![];
        for entry in WalkDir::new(source).min_depth(1) {
            let entry = entry?;
            ensure!(
                !entry.file_type().is_symlink(),
                t("The folder contains unsupported links.")
            );
            check_entry(&entry.metadata()?)?;
            if !entry.file_type().is_file() {
                continue;
            }
            let old = self.relative_path(entry.path())?;
            if old.split('/').all(safe_component) {
                let new = format!("{to}{}", &old[path.len()..]);
                if allowed(&old) && entry.metadata()?.len() > MAX_FILE as u64 {
                    large.push((old.clone(), new.clone()));
                }
                mapping.insert(old, new);
            }
        }
        let preview = links.preview(self.link_preview(&mapping, None)?);
        // Record both names and the version before the filesystem operation. The files hold
        // the content all the time, so no copy of it is needed. Recovery checks which names
        // exist after a crash without manufacturing new drafts.
        let tx = writing(&self.db)?;
        for (old, new) in &mapping {
            if !allowed(old) || large.iter().any(|(name, _)| name == old) {
                continue;
            }
            let bytes = self.bytes(old)?.context(t("Source file not found."))?;
            tx.execute(
                "INSERT INTO staged VALUES(?,?,?,?,NULL,?)",
                params![new, id(), hash(&bytes), old.as_bytes(), MOVED],
            )?;
        }
        tx.commit()?;
        if let Err(err) = fs::rename(source, &dest) {
            self.db
                .execute("DELETE FROM staged WHERE queued=?", [MOVED])?;
            return Err(err.into());
        }
        #[cfg(unix)]
        for parent in [source.parent(), dest.parent()].into_iter().flatten() {
            File::open(parent)?.sync_all()?;
        }
        self.finish_moves()?;
        for (old, new) in large {
            self.large_moved(&old, &new)?;
        }
        self.move_shortcuts(path, to)?;
        let _ = self.index_ops("index", &json!({}));
        let mut result = json!({"path":to});
        self.relink(&mut result, preview, links.at_once)?;
        Ok(result)
    }

    /// Whether something below one of the folders waits for a decision. A draft can have no file yet.
    pub(super) fn unfinished_below(&self, folders: &[&str]) -> Result<bool> {
        let prefixes: Vec<_> = folders.iter().map(|f| format!("{}/", key(f))).collect();
        let mut waiting = self
            .db
            .prepare("SELECT path FROM drafts UNION SELECT path FROM conflicts")?;
        for name in waiting.query_map([], |row| row.get::<_, String>(0))? {
            let name = key(&name?);
            if prefixes.iter().any(|p| name.starts_with(p)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Take over what is known about the old names of moved files, one file at a time in
    /// memory. A row whose move did not happen, or whose file has changed since, only goes
    /// away: the next scan finds both names as they are.
    pub(super) fn finish_moves(&self) -> Result<()> {
        let rows = self
            .db
            .prepare("SELECT path,id,version,old FROM staged WHERE queued=? ORDER BY path")?
            .query_map([MOVED], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<(String, String, String, Vec<u8>)>>>()?;
        if rows.is_empty() {
            return Ok(());
        }
        let tx = writing(&self.db)?;
        for (new, change, version, old) in rows {
            let old = String::from_utf8(old)?;
            if let Ok(Some(body)) = self.bytes(&new)
                && hash(&body) == version
                && matches!(self.bytes(&old), Ok(None))
            {
                Self::settle_move(&tx, &old, &new, &change, body)?;
            }
        }
        tx.execute("DELETE FROM staged WHERE queued=?", [MOVED])?;
        tx.commit()?;
        Ok(())
    }
    /// The versions of a note and the run of typing it is in go with it.
    pub(super) fn take_history(tx: &Transaction<'_>, old: &str, new: &str) -> Result<()> {
        for table in ["history", "typing"] {
            tx.execute(
                &format!("UPDATE OR REPLACE {table} SET path=?2 WHERE path=?1"),
                params![old, new],
            )?;
        }
        Ok(())
    }
    /// The same for one note with a new name. What its old name held last is what the note says
    /// now, so it is no earlier version.
    pub(super) fn move_history(&self, old: &str, new: &str, version: &str) -> Result<()> {
        let tx = writing(&self.db)?;
        tx.execute(
            "DELETE FROM history WHERE rowid=(SELECT max(rowid) FROM history WHERE path=?1)
            AND version=?2",
            params![old, version],
        )?;
        Self::take_history(&tx, old, new)?;
        tx.commit()?;
        Ok(())
    }
    fn settle_move(
        tx: &Transaction<'_>,
        old: &str,
        new: &str,
        change: &str,
        body: Vec<u8>,
    ) -> Result<()> {
        // Another note can have had the new name. Its last copy goes to the history first.
        Self::record_external_change(tx, new, &body)?;
        Self::take_history(tx, old, new)?;
        let linked = tx.prepare("SELECT 1 FROM sync_meta")?.exists([])?;
        let tracked: Option<Option<Vec<u8>>> = tx
            .query_row("SELECT body FROM outbox WHERE path=?", [old], |r| r.get(0))
            .optional()?;
        if portable(new) && (linked || matches!(&tracked, Some(Some(_)))) {
            // Without a destination, only a note that already had a copy here keeps one.
            // The first scan of a new connection finds the others.
            tx.execute(
                "INSERT OR REPLACE INTO outbox VALUES(?,?,?)",
                params![new, change, body],
            )?;
        } else {
            tx.execute("DELETE FROM outbox WHERE path=?", [new])?;
        }
        let known = tx
            .prepare("SELECT 1 FROM shadow WHERE path=? AND body IS NOT NULL")?
            .exists([old])?;
        if linked || known {
            tx.execute(
                "INSERT OR REPLACE INTO outbox VALUES(?,?,NULL)",
                params![old, id()],
            )?;
        } else {
            tx.execute("DELETE FROM outbox WHERE path=?", [old])?;
        }
        Ok(())
    }
}
