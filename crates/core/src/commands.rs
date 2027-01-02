use crate::{
    vault::{hash, note_path},
    *,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_INPUT: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 2 * MAX_INPUT;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    version: String,
    api_version: u32,
    permissions: Vec<String>,
    commands: Vec<Action>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    title: String,
}
struct Package {
    metadata: Manifest,
    source: String,
    digest: String,
}
fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn package(directory: &Path) -> Result<Package> {
    let read = |name: &str, limit: u64| -> Result<String> {
        let path = directory.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file()
                && metadata.len() <= limit
                && path.canonicalize()?.parent() == Some(directory),
            crate::t("Check the plugin files.")
        );
        Ok(fs::read_to_string(path)?)
    };
    let manifest = read("plugin.toml", 32_768)?;
    let source = read("main.js", MAX_INPUT as u64)?;
    let metadata: Manifest = toml::from_str(&manifest)?;
    ensure!(
        metadata.api_version == 1 && !metadata.commands.is_empty() && !metadata.version.is_empty(),
        crate::t("API v1 required.")
    );
    ensure!(
        !metadata.id.is_empty()
            && metadata.id.len() <= 128
            && metadata
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)),
        crate::t("Invalid plugin ID.")
    );
    ensure!(
        metadata
            .commands
            .iter()
            .all(|c| identifier(&c.id) && !c.title.trim().is_empty()),
        crate::t("Invalid command name.")
    );
    let mut permissions = metadata.permissions.clone();
    permissions.sort();
    ensure!(
        permissions == ["selection.read"] || permissions == ["selection.propose", "selection.read"],
        crate::t("Permission not allowed.")
    );
    let digest = hash(format!("{manifest}\0{source}").as_bytes());
    Ok(Package {
        metadata,
        source,
        digest,
    })
}

// Validate in the host even when the isolated worker has checked its own output.
fn checked_output(raw: &str, can_propose: bool) -> Result<Value> {
    ensure!(raw.len() <= MAX_OUTPUT, crate::t("Result too large."));
    let result: Value = serde_json::from_str(raw)?;
    ensure!(
        result.as_object().is_some_and(|obj| obj.len() == 1),
        crate::t("Invalid result format.")
    );
    if let Some(text) = result["replacement"].as_str() {
        ensure!(can_propose, crate::t("This plugin cannot suggest edits."));
        ensure!(
            !text.contains('\0'),
            crate::t("Invalid characters in the result.")
        );
    } else {
        let items = result["items"]
            .as_array()
            .context(crate::t("Invalid list format."))?;
        ensure!(
            items.len() <= 100,
            crate::t("Lists can contain up to 100 items.")
        );
        for item in items {
            let entry = item.as_object().context(crate::t("Invalid list item."))?;
            let title = field(item, "title")?;
            ensure!(
                !title.trim().is_empty()
                    && title.len() <= 1024
                    && !title.contains('\0')
                    && entry
                        .keys()
                        .all(|key| matches!(key.as_str(), "title" | "description"))
                    && entry.get("description").is_none_or(|v| v
                        .as_str()
                        .is_some_and(|s| s.len() <= 4096 && !s.contains('\0'))),
                crate::t("Invalid title or description.")
            );
        }
    }
    Ok(result)
}

pub fn evaluate(source: &str, command: &str, selection: &str) -> Result<Value> {
    ensure!(
        identifier(command)
            && source.len() <= MAX_INPUT
            && !selection.is_empty()
            && selection.len() <= MAX_INPUT,
        crate::t("Select valid text.")
    );
    let task_lines = crate::markdown::task_lines(selection);
    let runtime = rquickjs::Runtime::new()?;
    runtime.set_memory_limit(16 * 1024 * 1024);
    runtime.set_max_stack_size(256 * 1024);
    let start = Instant::now();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        start.elapsed() > Duration::from_millis(250)
    })));
    let context = rquickjs::Context::full(&runtime)?;
    let output = context.with(|ctx| -> Result<String> {
        let js = format!(
            "'use strict';\n{source}\n;JSON.stringify({command}({{selection:{},taskLines:{}}}))",
            serde_json::to_string(selection)?,
            serde_json::to_string(&task_lines)?
        );
        ctx.eval::<String, _>(js)
            .map_err(|_| anyhow::anyhow!(crate::t("The command failed or timed out.")))
    })?;
    checked_output(&output, true)
}

#[test]
fn read_only_worker_cannot_submit_changes() {
    for output in [
        r#"{"replacement":"x"}"#,
        r#"{"items":[],"replacement":"x"}"#,
    ] {
        assert!(checked_output(output, false).is_err());
    }
    assert!(checked_output(r#"{"items":[{"title":"提案なし"}]}"#, false).is_ok());
}

impl Vault {
    pub fn propose(&self, path: &str, version: &str, after: &str, source: &str) -> Result<Value> {
        ensure!(
            note_path(path) && after.len() <= MAX_OUTPUT && !after.contains('\0'),
            crate::t("Invalid proposal format.")
        );
        let current = self.note(path)?;
        ensure!(
            current["version"] == version,
            crate::t("The original note changed.")
        );
        let before = field(&current, "text")?;
        ensure!(before != after, crate::t("No changes."));
        let id = id();
        self.db.execute("INSERT INTO proposals(id,path,source,version,original,replacement) VALUES(?,?,?,?,?,?)",params![id,path,source,version,before,after])?;
        Ok(
            json!({"id":id,"path":path,"source":source,"version":version,"before":before,"after":after}),
        )
    }
    fn command(&self, r: &Value) -> Result<Value> {
        let path = field(r, "path")?;
        let version = field(r, "version")?;
        let current = self.note(path)?;
        ensure!(
            current["version"] == version,
            crate::t("Save the note first.")
        );
        let text = field(&current, "text")?;
        let offset = |name: &str| -> Result<usize> {
            Ok(r[name]
                .as_u64()
                .context(crate::t("No text selected."))?
                .try_into()?)
        };
        let start = offset("start")?;
        let end = offset("end")?;
        let selection = text
            .get(start..end)
            .context(crate::t("Invalid text boundary."))?;
        let command = field(r, "command")?;
        let (source, result) = if let Some(plugin) = r["plugin"].as_str() {
            let (directory, approved) = self.db.query_row(
                "SELECT directory,hash FROM plugins WHERE id=?",
                [plugin],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
            let installed = package(Path::new(&directory))?;
            ensure!(
                approved == installed.digest
                    && installed.metadata.commands.iter().any(|c| c.id == command),
                crate::t("The code or permissions changed. Review them again.")
            );
            let can_propose = installed
                .metadata
                .permissions
                .iter()
                .any(|p| p == "selection.propose");
            let output = crate::isolate::run(&installed.source, command, selection)?;
            (
                format!("plugin/{plugin}/{approved}"),
                checked_output(&output, can_propose)?,
            )
        } else {
            let script = match command {
                "markdownList" => include_str!("../../../plugins/markdown-list/main.js"),
                "taskList" => include_str!("../../../plugins/task-list/main.js"),
                _ => bail!(crate::t("Built-in command not found.")),
            };
            (
                format!("Sanukite · {command}"),
                evaluate(script, command, selection)?,
            )
        };
        if let Some(items) = result.get("items") {
            ensure!(
                self.note(path)?["version"] == version,
                crate::t("The original note changed.")
            );
            return Ok(json!({"source":source,"items":items}));
        }
        ensure!(
            r["plugin"].is_string() || command == "markdownList",
            crate::t("This command is read-only.")
        );
        let mut after = text.to_owned();
        after.replace_range(start..end, field(&result, "replacement")?);
        self.propose(path, version, &after, &source)
    }
    fn accept(&self, entry: &str, undo: bool) -> Result<Value> {
        let _guard = self.lock()?;
        self.accept_locked(entry, undo)
    }
    /// The caller holds the edit lock.
    pub(crate) fn accept_locked(&self, entry: &str, undo: bool) -> Result<Value> {
        let (path,source,version,before,after,applied)=self.db.query_row(
            "SELECT path,source,version,original,replacement,applied FROM proposals WHERE id=? AND (applied IS NOT NULL OR created>=unixepoch()-86400)",[entry],
            |row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,Option<String>>(5)?))
        ).optional()?.context(crate::t("This suggestion expired or was already handled."))?;
        ensure!(undo == applied.is_some(), crate::t("Already processed."));
        if !undo
            && let Some((plugin, digest)) = source
                .strip_prefix("plugin/")
                .and_then(|s| s.split_once('/'))
        {
            let directory = self
                .db
                .query_row(
                    "SELECT directory FROM plugins WHERE id=? AND hash=?",
                    params![plugin, digest],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .context(crate::t("Permission expired."))?;
            ensure!(
                package(Path::new(&directory))?.digest == digest,
                crate::t("The code changed.")
            );
        }
        if !undo && let Some(app) = source.strip_prefix("app/") {
            self.app_allows(app)?;
        }
        if crate::apps::source_path(&path) {
            // HTML, CSS, JavaScript and JSON files have no drafts and never enter the sync log.
            let saved =
                self.accept_source(&path, &version, &before, &after, applied.as_deref(), undo)?;
            if undo {
                self.db
                    .execute("DELETE FROM proposals WHERE id=?", [entry])?;
            } else {
                self.db.execute(
                    "UPDATE proposals SET applied=? WHERE id=?",
                    params![field(&saved, "version")?, entry],
                )?;
            }
            return Ok(saved);
        }
        ensure!(
            !self.has_unresolved_changes(&path)?,
            crate::t("Resolve unsaved changes or conflicts first.")
        );
        let base = applied.as_deref().unwrap_or(&version);
        let old = self
            .bytes(&path)?
            .context(crate::t("Source file not found."))?;
        ensure!(
            hash(&old) == base,
            crate::t("The note changed. Review it again.")
        );
        let data = crate::vault::original_style(if undo { &before } else { &after }, &old);
        self.commit(&path, base, Some(&data), true)?;
        if undo {
            self.db
                .execute("DELETE FROM proposals WHERE id=?", [entry])?;
        } else {
            self.db.execute(
                "UPDATE proposals SET applied=? WHERE id=?",
                params![hash(&data), entry],
            )?;
        }
        self.note(&path)
    }
    pub fn proposals(&self, op: &str, r: &Value) -> Result<Value> {
        match op {
            "install" | "grant" => {
                ensure!(
                    cfg!(not(any(target_os = "ios", target_os = "android"))),
                    crate::t("External plugins are unavailable here.")
                );
                let directory = PathBuf::from(field(r, "directory")?).canonicalize()?;
                ensure!(
                    !directory.starts_with(&self.root),
                    crate::t("Select a folder outside the vault.")
                );
                let pkg = package(&directory)?;
                if op == "install" {
                    let mut data = serde_json::to_value(&pkg.metadata)?;
                    data["hash"] = json!(pkg.digest);
                    return Ok(data);
                }
                ensure!(
                    field(r, "hash")? == pkg.digest,
                    crate::t("The content changed.")
                );
                self.db.execute(
                    "INSERT OR REPLACE INTO plugins VALUES(?,?,?)",
                    params![
                        pkg.metadata.id,
                        directory
                            .to_str()
                            .context(crate::t("Specify a Unicode path."))?,
                        pkg.digest
                    ],
                )?;
                Ok(Value::Null)
            }
            "revoke" => {
                self.db
                    .execute("DELETE FROM plugins WHERE id=?", [field(r, "id")?])?;
                Ok(Value::Null)
            }
            "command" => self.command(r),
            "approve" | "undo" => self.accept(field(r, "id")?, op == "undo"),
            "reject" => {
                let _guard = self.lock()?;
                let removed = self.db.execute(
                    "DELETE FROM proposals WHERE id=? AND applied IS NULL",
                    [field(r, "id")?],
                )?;
                ensure!(removed == 1, crate::t("Already processed."));
                Ok(Value::Null)
            }
            "proposals" | "appliedProposals" => {
                let history = op == "appliedProposals";
                // The links that went along with a name can be many. They do not push out the rest.
                let mut q = self.db.prepare(
                    "SELECT id,path,source,version,original,replacement FROM (
                       SELECT *,rowid AS at,row_number() OVER (PARTITION BY source=?2 ORDER BY rowid DESC) AS place
                       FROM proposals WHERE (applied IS NOT NULL) = ?1 AND (?1 OR created >= unixepoch()-86400))
                     WHERE place<=50 OR NOT ?1 ORDER BY at DESC",
                )?;
                let rows = q.query_map(params![history, crate::t("Update links")], |row| {
                    Ok(json!({
                        "id":row.get::<_,String>(0)?, "path":row.get::<_,String>(1)?,
                        "source":row.get::<_,String>(2)?, "version":row.get::<_,String>(3)?,
                        "before":row.get::<_,String>(4)?, "after":row.get::<_,String>(5)?
                    }))
                })?;
                Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
            }
            _ => bail!(crate::t("Unknown action.")),
        }
    }
}
