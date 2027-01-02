//! Another name or place for a note, an attachment or a folder, and the links that lead there.
//!
//! The links change with the move. What cannot change now, as in a note with an unsaved text, waits
//! as a proposal. One step takes all of it back.
use super::*;
use std::collections::{BTreeSet, HashMap};

/// What a request wants for the links.
#[derive(Clone, Default)]
pub(super) struct Relink {
    pub wanted: bool,
    /// Change the notes now. Otherwise each change only becomes a proposal.
    pub at_once: bool,
    /// Only the links in these notes.
    only: Option<BTreeSet<String>>,
}
impl Relink {
    pub fn asked(request: &Value) -> Self {
        let at_once = request["links"] == "update";
        Self {
            wanted: at_once || request["suggestLinks"] == true,
            at_once,
            only: None,
        }
    }
    pub fn preview(&self, mut changes: Value) -> Value {
        if let (Some(only), Some(list)) = (&self.only, changes.as_array_mut()) {
            list.retain(|change| change["path"].as_str().is_some_and(|p| only.contains(p)));
        }
        changes
    }
}

impl Vault {
    /// The caller holds the edit lock.
    pub(super) fn relink(&self, result: &mut Value, preview: Value, at_once: bool) -> Result<()> {
        let (mut updated, mut proposals, mut skipped) = (vec![], vec![], vec![]);
        for entry in preview.as_array().context(t("Cannot check links."))? {
            let path = field(entry, "path")?;
            let Ok(item) = self.propose(
                path,
                field(entry, "version")?,
                field(entry, "after")?,
                t("Update links"),
            ) else {
                skipped.push(path);
                continue;
            };
            if at_once && let Ok(saved) = self.accept_locked(field(&item, "id")?, false) {
                // Nobody approved it, so it is not listed among what was.
                self.db.execute(
                    "UPDATE proposals SET source='' WHERE id=?",
                    [item["id"].as_str()],
                )?;
                updated.push(json!({"id":item["id"],"path":path,"version":saved["version"]}));
            } else {
                proposals.push(item);
            }
        }
        result["updated"] = Value::Array(updated);
        result["proposals"] = Value::Array(proposals);
        result["skipped"] = json!(skipped);
        Ok(())
    }

    /// The caller holds the edit lock.
    pub(super) fn rename_locked(
        &self,
        path: &str,
        version: &str,
        to: &str,
        preview: Value,
        at_once: bool,
    ) -> Result<Value> {
        ensure!(
            !self.has_unresolved_changes(to)? && !self.has_unresolved_changes(path)?,
            t("Check drafts or sync conflicts first.")
        );
        if self.large_version(path)?.is_some() {
            self.move_large(path, version, to)?;
        } else {
            let data = self.expected(path, version)?;
            self.commit(to, "", Some(&data), true)?;
            self.commit(path, version, None, true)?;
            self.move_history(path, to, version)?;
        }
        self.move_shortcuts(path, to)?;
        let mut result = json!({});
        self.relink(&mut result, preview, at_once)?;
        let now = self.named(to)?;
        for (name, value) in now.as_object().into_iter().flatten() {
            result[name] = value.clone();
        }
        Ok(result)
    }
    fn expected(&self, path: &str, version: &str) -> Result<Vec<u8>> {
        let data = self
            .bytes(path)?
            .context(crate::t("Source file not found."))?;
        ensure!(
            hash(&data) == version,
            crate::t("The original file changed.")
        );
        Ok(data)
    }
    /// A note with its text, or an attachment with its version.
    fn named(&self, path: &str) -> Result<Value> {
        if note_path(path) {
            return self.note(path);
        }
        let version = match self.large_version(path)? {
            Some(version) => version,
            None => rev(self.bytes(path)?.as_deref()),
        };
        Ok(json!({"path":path,"version":version}))
    }
    pub(super) fn copy_file(&self, path: &str, version: &str, to: &str) -> Result<Value> {
        ensure!(
            !self.has_unresolved_changes(to)?,
            t("Check drafts or sync conflicts first.")
        );
        if self.large_version(path)?.is_some() {
            self.copy_large(path, version, to)?;
        } else {
            let data = self.expected(path, version)?;
            self.commit(to, "", Some(&data), true)?;
        }
        self.named(to)
    }

    /// Takes back a move: `path` goes back to `to`, and so do the links. A note that was written in
    /// since then keeps that, and only its links change.
    pub(super) fn undo_move(&self, request: &Value) -> Result<Value> {
        let (path, to) = (field(request, "path")?, field(request, "to")?);
        let ids: Vec<String> = serde_json::from_value(request["links"].clone())?;
        let folder = request["folder"] == true;
        let _sync = folder.then(|| self.sync_lock()).transpose()?;
        let _lock = self.lock()?;
        if !folder {
            same_kind(path, to)?;
            let now = self.named(path)?;
            ensure!(
                now["version"] == field(request, "version")?,
                crate::t("The original file changed.")
            );
        }
        // Nothing may change before it is clear that the old name is free.
        let origin = self.walk_as(path, false, folder)?;
        ensure!(origin.exists(), crate::t("Source file not found."));
        ensure!(
            !self.walk_as(to, true, folder)?.try_exists()?,
            crate::t("That name is already in use.")
        );
        ensure!(
            if folder {
                !self.unfinished_below(&[path, to])?
            } else {
                !self.has_unresolved_changes(path)? && !self.has_unresolved_changes(to)?
            },
            t("Check drafts or sync conflicts first.")
        );
        let mut later = BTreeSet::new();
        for id in &ids {
            let Some((note, applied)) = self
                .db
                .query_row(
                    "SELECT path,applied IS NOT NULL FROM proposals WHERE id=?",
                    [id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
                )
                .optional()?
            else {
                continue;
            };
            if !applied {
                // It waited for a decision that is not needed any more.
                self.db.execute("DELETE FROM proposals WHERE id=?", [id])?;
            } else if self.accept_locked(id, true).is_err() {
                self.db.execute("DELETE FROM proposals WHERE id=?", [id])?;
                // The change is for the note under the name that it gets back.
                let back = match note.strip_prefix(path) {
                    Some(rest) if rest.is_empty() || folder && rest.starts_with('/') => {
                        format!("{to}{rest}")
                    }
                    _ => note,
                };
                later.insert(back);
            }
        }
        let links = Relink {
            wanted: true,
            at_once: true,
            only: Some(later),
        };
        if folder {
            return self.move_folder(path, &origin, to, links);
        }
        let moves = HashMap::from([(path.to_owned(), to.to_owned())]);
        let preview = if links.only.as_ref().is_some_and(BTreeSet::is_empty) {
            json!([])
        } else {
            links.preview(self.link_preview(&moves, Some(path))?)
        };
        let now = self.named(path)?;
        self.rename_locked(path, field(&now, "version")?, to, preview, true)
    }
}
