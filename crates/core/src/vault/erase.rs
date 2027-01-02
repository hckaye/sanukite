//! Erasing what this device still keeps of a deleted note.
//!
//! Deleting a note keeps its versions so that it can come back. Only the person decides to give
//! them up, one note at a time and after the warning made here.
use super::*;

impl Vault {
    fn linked(&self) -> Result<bool> {
        Ok(self.db.prepare("SELECT 1 FROM sync_meta")?.exists([])?)
    }
    /// The destination must know of the deletion first. Without its copy here, the next sync
    /// could neither send the deletion nor tell it from a new note there.
    fn erasable(&self, path: &str) -> Result<()> {
        ensure!(
            allowed(path) || self.kept_files()?.iter().any(|kept| kept == path),
            crate::t("Invalid path.")
        );
        ensure!(
            !self.walk(path, false)?.try_exists()?,
            crate::t("This note is in the folder. Delete it first.")
        );
        ensure!(
            !self
                .db
                .prepare("SELECT 1 FROM conflicts WHERE path=?")?
                .exists([path])?,
            crate::t("Resolve conflicts first.")
        );
        let known = "SELECT 1 FROM outbox WHERE path=?1
             UNION SELECT 1 FROM shadow WHERE path=?1 AND body IS NOT NULL";
        ensure!(
            !self.linked()? || !self.db.prepare(known)?.exists([path])?,
            crate::t(
                "The sync destination may still have this note. Sync its deletion first, then erase it here."
            )
        );
        Ok(())
    }
    pub(super) fn erase_warning(&self, path: &str) -> Result<Value> {
        self.erasable(path)?;
        let (versions, drafts): (i64, i64) = self.db.query_row(
            "SELECT (SELECT count(*) FROM history WHERE path=?1)
                  + (SELECT count(*) FROM outbox WHERE path=?1 AND body IS NOT NULL)
                  + (SELECT count(*) FROM deleted WHERE path=?1 AND kept IS NOT NULL),
                    (SELECT count(*) FROM drafts WHERE path=?1)",
            [path],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut warning = vec![crate::tr!(
            "Erases everything this device keeps of “{0}”: versions ({1}), drafts ({2}), and proposed changes. This cannot be undone.",
            path,
            versions,
            drafts
        )];
        if self.linked()? {
            warning.push(crate::t("Older versions may remain at the sync destination, in its history or trash, and in the history of your other devices. Erase them there as well.").to_owned());
        }
        warning.push(
            crate::t("Backups, exports and copies in other folders are not touched.").to_owned(),
        );
        Ok(json!({"warning":warning.join("\n\n")}))
    }
    /// `version` is the one the person looked at, like for a restoration.
    pub(super) fn erase_missing(&self, path: &str, version: &str) -> Result<Value> {
        let _sync = self.sync_lock()?;
        {
            let shown = self.missing_note(path, None)?;
            ensure!(
                shown["version"] == version,
                crate::t("Review the version again.")
            );
            let _lock = self.lock()?;
            self.erasable(path)?;
            let tx = writing(&self.db)?;
            for from in [
                "replaced WHERE id IN (SELECT id FROM history WHERE path=?1)",
                "history WHERE path=?1",
                "typing WHERE path=?1",
                "drafts WHERE path=?1",
                "proposals WHERE path=?1",
                "outbox WHERE path=?1",
                "unmarked WHERE path=?1",
            ] {
                tx.execute(&format!("DELETE FROM {from}"), [path])?;
            }
            tx.commit()?;
            self.erase_kept(path)?;
        }
        // The rows are gone. What is left is the text in unused parts of the two files, which
        // also holds what earlier deletions left there.
        let scrubbed = scrub(&self.db).and_then(|()| self.scrub_index(path));
        let note = scrubbed.is_err().then(|| {
            crate::t("The versions are gone from Sanukite. Traces may remain in its files until you erase a note again, because the files were in use or the disk is full.")
        });
        Ok(json!({"complete":note.is_none(),"note":note}))
    }
}

/// Write the file anew without unused pages, then empty the write-ahead log.
pub(crate) fn scrub(db: &Connection) -> Result<()> {
    db.execute_batch("VACUUM")?;
    let busy: i64 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    ensure!(busy == 0, "write-ahead log in use");
    Ok(())
}
