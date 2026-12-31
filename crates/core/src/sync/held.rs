//! Files that sync leaves out, one by one, while it transfers the others.
use super::*;
use crate::{
    markdown::key,
    vault::{Found, Listing, portable},
};
use std::collections::{HashMap, HashSet};

pub(super) const HELD: &str = "held-";
/// Losing this many synced files at once, and more than half of them, looks like a folder
/// that is only partly there.
const LOST: usize = 10;

/// What a scan may send, and what it has to leave out. The list goes to the sync details.
#[derive(Default)]
pub(super) struct Local {
    pub files: Vec<Found>,
    pub held: Vec<(String, &'static str, u64)>,
}
impl Local {
    pub fn stamps(&self) -> Vec<(&str, &str)> {
        self.files
            .iter()
            .map(|file| (file.path.as_str(), file.stamp.as_str()))
            .collect()
    }
}

impl Vault {
    pub(super) fn prepare_held(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS held(path TEXT PRIMARY KEY,reason TEXT,bytes INTEGER)",
        )?;
        Ok(())
    }
    /// Files that the destination has and that nobody deleted here.
    fn synced_paths(&self) -> Result<HashSet<String>> {
        Ok(self
            .db
            .prepare(
                "SELECT path FROM shadow WHERE body IS NOT NULL
                 AND path NOT IN (SELECT path FROM outbox WHERE body IS NULL)",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub(super) fn local_files(&self, listing: Listing) -> Result<Local> {
        let synced = self.synced_paths()?;
        // One name can stand for a file on every system. The spelling at the destination wins.
        let mut names: HashMap<String, String> = synced
            .iter()
            .map(|path| (key(path), path.clone()))
            .collect();
        let mut local = Local::default();
        for path in listing.unreadable {
            local.held.push((path, "unreadable", 0));
        }
        for file in listing.files {
            let reason = if !portable(&file.path) {
                "name"
            } else if !synced.contains(&file.path)
                && names
                    .entry(key(&file.path))
                    .or_insert_with(|| file.path.clone())
                    != &file.path
            {
                "duplicate"
            } else if file.bytes > sanukite_transport::MAX_FILE as u64 {
                "size"
            } else {
                local.files.push(file);
                continue;
            };
            local.held.push((file.path, reason, file.bytes));
        }
        Ok(local)
    }
    /// Another program changed only the case of a name. The content is here under the new
    /// spelling, so the old one can go without guessing that a missing file was deleted.
    pub(super) fn follow_case_changes(&self, files: &[Found]) -> Result<()> {
        let _lock = self.lock()?;
        let mut gone = self.synced_paths()?;
        let mut unknown: HashMap<String, Vec<&str>> = HashMap::new();
        for file in files {
            if !gone.remove(&file.path) && portable(&file.path) {
                unknown.entry(key(&file.path)).or_default().push(&file.path);
            }
        }
        for old in &gone {
            let Some([new]) = unknown.get(&key(old)).map(Vec::as_slice) else {
                continue;
            };
            if self.has_unresolved_changes(old)? || self.has_unresolved_changes(new)? {
                continue;
            }
            // A file system that ignores case still finds the file under the old spelling.
            let same = match (self.bytes(old), self.bytes(new)) {
                (Ok(Some(_)), Ok(_)) => true,
                (Ok(None), Ok(body)) => Self::tracked_body(&self.db, old)? == body,
                _ => false,
            };
            if same {
                let tx = writing(&self.db)?;
                Self::queue_deletion(&tx, old)?;
                tx.commit()?;
                self.move_shortcuts(old, new)?;
            }
        }
        Ok(())
    }
    /// Caller holds the edit lock and has made sure that the file is gone.
    fn queue_deletion(tx: &rusqlite::Transaction<'_>, path: &str) -> Result<()> {
        if let Some(body) = Self::tracked_body(tx, path)? {
            tx.execute(
                "INSERT INTO history VALUES(?,?,?,?)",
                params![id(), path, rev(Some(&body)), body],
            )?;
        }
        tx.execute("DELETE FROM outbox WHERE path=?", [path])?;
        tx.execute(
            "INSERT INTO outbox SELECT path,?2,NULL FROM shadow WHERE path=?1 AND body IS NOT NULL",
            params![path, id()],
        )?;
        Ok(())
    }
    /// Remember what this scan leaves out. Absence is never a deletion, so a missing file
    /// waits for a decision and the others go on. When most of them are missing at once,
    /// nothing is transferred, because the folder itself may be the part that is not there.
    pub(super) fn hold(&self, local: &Local) -> Result<()> {
        let present: HashSet<&str> = local
            .files
            .iter()
            .map(|file| file.path.as_str())
            .chain(local.held.iter().map(|(path, _, _)| path.as_str()))
            .collect();
        let mut waiting = self
            .db
            .prepare(
                "SELECT path,EXISTS(SELECT 1 FROM shadow s WHERE s.path=p.path AND s.body IS NOT NULL)
                 FROM (SELECT path FROM shadow WHERE body IS NOT NULL
                       UNION SELECT path FROM outbox WHERE body IS NOT NULL) p
                 WHERE path NOT IN (SELECT path FROM outbox WHERE body IS NULL)
                 AND path NOT IN (SELECT path FROM conflicts) ORDER BY path",
            )?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let total = waiting.iter().filter(|(_, synced)| *synced).count();
        waiting.retain(|(path, _)| !present.contains(path.as_str()));
        let mut lost = waiting.iter().filter(|(_, synced)| *synced).count();
        lost += local
            .held
            .iter()
            .filter(|(_, reason, _)| *reason == "unreadable")
            .count();
        let tx = writing(&self.db)?;
        tx.execute("DELETE FROM held", [])?;
        {
            let mut add = tx.prepare("INSERT OR REPLACE INTO held VALUES(?,?,?)")?;
            for (path, reason, bytes) in &local.held {
                add.execute(params![path, reason, *bytes as i64])?;
            }
            for (path, _) in &waiting {
                add.execute(params![path, "missing", 0])?;
            }
        }
        tx.commit()?;
        ensure!(
            lost == 0 || !(present.is_empty() || lost >= LOST && lost * 2 > total),
            crate::tr!(
                "Many synced files are missing ({0}). Reconnect the folder, or review the missing files.",
                lost
            )
        );
        Ok(())
    }
    /// The person confirmed that the missing files are deleted. The count is what they saw.
    pub(super) fn delete_missing(&self, expected: i64) -> Result<Value> {
        let _sync = self.sync_lock()?;
        let _lock = self.lock()?;
        let paths = self
            .db
            .prepare("SELECT path FROM held WHERE reason='missing'")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(
            paths.len() as i64 == expected,
            crate::t("The missing files changed. Review them again.")
        );
        let tx = writing(&self.db)?;
        for path in &paths {
            // One that came back or got a draft since the scan stays, and the next scan
            // looks at it again.
            if matches!(self.bytes(path), Ok(None)) && !self.has_unresolved_changes(path)? {
                Self::queue_deletion(&tx, path)?;
            }
        }
        tx.execute("DELETE FROM held WHERE reason='missing'", [])?;
        tx.commit()?;
        Ok(Value::Null)
    }

    /// Whether a received file can be created under its name. An empty folder that differs
    /// only in case takes the spelling of the destination.
    fn make_way(&self, path: &str) -> Result<()> {
        if self.locate(path, true).is_ok() {
            return Ok(());
        }
        let mut parent = self.root.clone();
        for part in path.split('/') {
            let names: Vec<_> = std::fs::read_dir(&parent)
                .into_iter()
                .flatten()
                .collect::<std::io::Result<_>>()?;
            let twin = names
                .iter()
                .find(|entry| key(&entry.file_name().to_string_lossy()) == key(part));
            if let Some(twin) = twin
                && names.iter().all(|entry| entry.file_name() != part)
                && only_folders(&twin.path())
            {
                std::fs::rename(twin.path(), parent.join(part))?;
            }
            parent.push(part);
        }
        self.locate(path, true)?;
        Ok(())
    }
    pub(super) fn cannot_place(&self, path: &str, local: &Body) -> Result<bool> {
        if local.is_some() || self.make_way(path).is_ok() {
            return Ok(false);
        }
        // Distinguish one name in use from a folder that went away.
        std::fs::read_dir(&self.root)?;
        Ok(true)
    }
    /// A file that is waiting to be sent must not join a received one whose name differs only
    /// in case. The other systems could not store both.
    pub(super) fn hold_twins(&self) -> Result<()> {
        let synced = self.synced_paths()?;
        let names: HashSet<String> = synced.iter().map(|path| key(path)).collect();
        let waiting = self
            .db
            .prepare("SELECT path FROM outbox WHERE body IS NOT NULL")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for path in waiting {
            if !synced.contains(&path) && names.contains(&key(&path)) {
                self.db.execute(
                    "INSERT OR REPLACE INTO held SELECT path,'duplicate',length(body) FROM outbox
                     WHERE path=?",
                    [path],
                )?;
            }
        }
        Ok(())
    }
    /// Whether the folder lists exactly this spelling. Some file systems open any other one.
    pub(super) fn spelled(&self, path: &str) -> bool {
        let mut parent = self.root.clone();
        path.split('/').all(|part| {
            let found = std::fs::read_dir(&parent)
                .is_ok_and(|mut names| names.any(|e| e.is_ok_and(|e| e.file_name() == part)));
            parent.push(part);
            found
        })
    }
    /// Keep a received version that has no place here yet, and go on with the next change.
    pub(super) fn hold_received(
        &self,
        path: &str,
        seq: i64,
        base: &Body,
        remote: &Body,
    ) -> Result<()> {
        let tx = writing(&self.db)?;
        if let Some(bytes) = base {
            tx.execute(
                "INSERT INTO history VALUES(?,?,?,?)",
                params![id(), path, rev(Some(bytes)), bytes],
            )?;
        }
        tx.execute(
            "DELETE FROM conflicts WHERE path=? AND id LIKE 'held-%'",
            [path],
        )?;
        // An unresolved conflict keeps the text from this device.
        let updated = tx.execute(
            "UPDATE conflicts SET remote=?2 WHERE path=?1",
            params![path, remote],
        )?;
        if updated == 0 && remote.is_some() {
            tx.execute(
                "INSERT INTO conflicts VALUES(?,?,NULL,?)",
                params![format!("{HELD}{}", id()), path, remote],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO shadow VALUES(?,?,?)",
            params![path, seq, remote],
        )?;
        tx.execute("UPDATE sync_meta SET cursor=?", [seq])?;
        tx.commit()?;
        Ok(())
    }
    /// Write the versions whose name became free since they were received.
    pub(super) fn place_received(&self) -> Result<()> {
        let _lock = self.lock()?;
        let rows = self
            .db
            .prepare("SELECT id,path FROM conflicts WHERE id LIKE 'held-%'")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (entry, path) in rows {
            let draft = self
                .db
                .prepare("SELECT 1 FROM drafts WHERE path=?")?
                .exists([&path])?;
            if draft || !matches!(self.bytes(&path), Ok(None)) || self.make_way(&path).is_err() {
                continue;
            }
            let body: Body =
                self.db
                    .query_row("SELECT remote FROM conflicts WHERE id=?", [&entry], |r| {
                        r.get(0)
                    })?;
            self.commit(&path, "", body.as_deref(), false)?;
            self.db
                .execute("DELETE FROM conflicts WHERE id=?", [&entry])?;
        }
        Ok(())
    }
    /// The visible files that never sync, whatever their state. Hidden ones, like the settings
    /// of another app, are left out here too. Every client shows the texts as they are.
    pub(super) fn outside(&self) -> Result<Value> {
        let mut total = 0;
        let mut kinds: HashMap<String, usize> = HashMap::new();
        let mut items = vec![];
        let visible = |e: &walkdir::DirEntry| {
            let name = e.file_name().to_string_lossy();
            e.depth() == 0 || !name.starts_with('.') && !name.starts_with("~$")
        };
        for entry in walkdir::WalkDir::new(&self.root)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(visible)
        {
            // The scan reports what it cannot read.
            let Ok(entry) = entry else { continue };
            let link = entry.file_type().is_symlink();
            let path = self.shown_path(entry.path());
            let name = entry.file_name().to_string_lossy();
            // Windows puts these into folders by itself.
            let system = ["desktop.ini", "thumbs.db"]
                .iter()
                .any(|own| name.eq_ignore_ascii_case(own));
            if !link && (!entry.file_type().is_file() || sanukite_transport::allowed(&path))
                || system
            {
                continue;
            }
            total += 1;
            let kind = if link {
                crate::t("links").to_owned()
            } else {
                std::path::Path::new(name.as_ref())
                    .extension()
                    .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
                    .unwrap_or_else(|| crate::t("no file type").to_owned())
            };
            *kinds.entry(kind).or_default() += 1;
            if items.len() < 50 {
                let bytes = if link {
                    0
                } else {
                    entry.metadata().map_or(0, |m| m.len())
                };
                let reason = if link { "link" } else { "type" };
                items.push(json!({"path":path,"bytes":bytes,"note":explain(reason)}));
            }
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let more = kinds.len() > 6;
        let mut summary = kinds
            .iter()
            .take(6)
            .map(|(kind, count)| format!("{kind} {count}"))
            .collect::<Vec<_>>()
            .join(" · ");
        if more {
            summary.push_str(" · …");
        }
        Ok(json!({
            "total":total,
            "title":crate::tr!("Files that do not sync ({0})", total),
            "summary":summary,
            "about":crate::t("Only Markdown, images, PDF, audio and video sync. Copy other files to your devices yourself."),
            "items":items,
        }))
    }
    /// Give the local file that uses this name another one, so that a received file fits.
    pub(super) fn free_name(&self, path: &str, entry: &str) -> Result<()> {
        let Some(other) = self
            .listing(false)?
            .files
            .into_iter()
            .map(|file| file.path)
            .find(|other| other != path && key(other) == key(path))
        else {
            return Ok(());
        };
        ensure!(
            !self.has_unresolved_changes(&other)?,
            crate::t("Check drafts or sync conflicts first.")
        );
        let body = self
            .bytes(&other)?
            .context(crate::t("Check file access."))?;
        self.commit(&local_copy(&other, entry), "", Some(&body), true)?;
        self.commit(&other, &rev(Some(&body)), None, true)?;
        // Nothing to delete at a destination that never had this spelling.
        self.db.execute(
            "DELETE FROM outbox WHERE path=?1 AND body IS NULL
             AND NOT EXISTS(SELECT 1 FROM shadow WHERE path=?1 AND body IS NOT NULL)",
            [&other],
        )?;
        Ok(())
    }
}

/// Shown as is by every client, next to the path.
pub(super) fn explain(reason: &str) -> &'static str {
    crate::t(match reason {
        "missing" => "No longer in this folder",
        "name" => "Other systems cannot store this name",
        "duplicate" => "Another file has the same name in different case",
        "size" => "Too large to sync",
        "type" => "This type of file does not sync",
        "link" => "Links to other places do not sync",
        _ => "Cannot be read",
    })
}

pub(super) fn local_copy(path: &str, entry: &str) -> String {
    let (prefix, ext) = path.rsplit_once('.').unwrap_or((path, "md"));
    crate::tr!(
        "{0} (local {1}).{2}",
        prefix,
        &entry[entry.len() - 8..],
        ext
    )
}

pub(super) fn other_copy(path: &str, entry: &str) -> String {
    let (prefix, ext) = path.rsplit_once('.').unwrap_or((path, "md"));
    crate::tr!(
        "{0} (other device {1}).{2}",
        prefix,
        &entry[entry.len() - 8..],
        ext
    )
}

fn only_folders(path: &std::path::Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|e| e.file_type().is_ok_and(|t| t.is_dir()) && only_folders(&e.path()))
        })
    })
}
