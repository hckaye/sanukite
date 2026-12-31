use super::*;
use std::collections::HashMap;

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
            folders.sort();
            return Ok(json!(folders));
        }
        let path = field(request, "path")?;
        let _sync = if op == "moveFolder" {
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
        if op == "deleteFolder" {
            ensure!(
                fs::read_dir(&source)?.next().is_none(),
                t("The folder is not empty.")
            );
            fs::remove_dir(source)?;
            return Ok(Value::Null);
        }
        self.move_folder(path, &source, field(request, "to")?)
    }

    fn move_folder(&self, path: &str, source: &Path, to: &str) -> Result<Value> {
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
        // A draft can have no corresponding file yet. Check both subtrees.
        let mut blocked = self
            .db
            .prepare("SELECT path FROM drafts UNION SELECT path FROM conflicts")?;
        let prefixes = [format!("{}/", key(path)), format!("{}/", key(to))];
        for name in blocked.query_map([], |row| row.get::<_, String>(0))? {
            let name = key(&name?);
            ensure!(
                !prefixes.iter().any(|p| name.starts_with(p)),
                t("A draft or conflict prevents the move.")
            );
        }
        let mut mapping = HashMap::new();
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
                mapping.insert(old, new);
            }
        }
        let preview = self.link_preview(&mapping, None)?;
        // Record both sides before the filesystem operation. Recovery checks
        // which names exist after a crash without manufacturing new drafts.
        let tx = writing(&self.db)?;
        for (old, new) in &mapping {
            if !allowed(old) {
                continue;
            }
            let bytes = self.bytes(old)?.context(t("Source file not found."))?;
            tx.execute(
                "INSERT INTO staged VALUES(?,?,?,?,NULL,2),(?,?,'',NULL,?,2)",
                params![old, id(), hash(&bytes), &bytes, new, id(), &bytes],
            )?;
        }
        tx.commit()?;
        if let Err(err) = fs::rename(source, &dest) {
            self.db.execute("DELETE FROM staged WHERE queued=2", [])?;
            return Err(err.into());
        }
        #[cfg(unix)]
        for parent in [source.parent(), dest.parent()].into_iter().flatten() {
            File::open(parent)?.sync_all()?;
        }
        self.finish(None)?;
        self.move_shortcuts(path, to)?;
        let _ = self.index_ops("index", &json!({}));
        let mut result = json!({});
        self.suggest_links(&mut result, preview)?;
        Ok(result)
    }
}
