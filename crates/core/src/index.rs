use crate::{
    markdown::{key, target_key},
    vault::{db, hash, note_path, text_of, writing},
    *,
};
use rusqlite::{Connection, OptionalExtension, params};
mod attached;
mod graph;
mod references;
mod search;
mod tags;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{LazyLock, Mutex},
};

// Only in-process UI calls can request cancellation. Each active request owns
// a separate SQLite connection, so interrupting it never interrupts a save.
static SEARCHES: LazyLock<Mutex<HashMap<uuid::Uuid, rusqlite::InterruptHandle>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct ActiveSearch(uuid::Uuid);

impl ActiveSearch {
    fn start(db: &Connection, value: &Value) -> Result<Self> {
        let id = uuid::Uuid::parse_str(field(value, "searchId")?)?;
        let mut active = SEARCHES
            .lock()
            .map_err(|_| anyhow::anyhow!(crate::t("Cannot start search.")))?;
        ensure!(
            !active.contains_key(&id),
            crate::t("This search is already in progress.")
        );
        active.insert(id, db.get_interrupt_handle());
        Ok(Self(id))
    }
}
impl Drop for ActiveSearch {
    fn drop(&mut self) {
        if let Ok(mut active) = SEARCHES.lock() {
            active.remove(&self.0);
        }
    }
}
pub fn cancel(r: &Value) -> Result<Value> {
    let id = uuid::Uuid::parse_str(field(r, "searchId")?)?;
    if let Ok(active) = SEARCHES.lock()
        && let Some(handle) = active.get(&id)
    {
        handle.interrupt();
    }
    Ok(Value::Null)
}

/// The note that is meant among those with the same content: the only one, or the only one that
/// kept its name, as when a folder with several empty notes has a new name.
pub(crate) fn the_one(path: &str, mut found: Vec<String>) -> Option<String> {
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    if found.len() > 1 {
        found.retain(|other| name(other) == name(path));
    }
    (found.len() == 1).then(|| found.remove(0))
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY, modified TEXT, stem TEXT, title TEXT);
CREATE INDEX IF NOT EXISTS stems ON files(stem);
CREATE INDEX IF NOT EXISTS titles ON files(title);
CREATE VIRTUAL TABLE IF NOT EXISTS docs USING fts5(path,body,tokenize='trigram');
CREATE TABLE IF NOT EXISTS links(path TEXT, target TEXT, PRIMARY KEY(path,target));
CREATE INDEX IF NOT EXISTS targets ON links(target);
";
impl Vault {
    pub(crate) fn index_db(&self) -> Result<Connection> {
        let index = db(&self.state.join("search.sqlite"), 6, |db, found| {
            if found < 1 {
                db.execute_batch(SCHEMA)?;
            }
            // When each path came and went, to tell a note that was moved from its copies.
            db.execute_batch(
                "DROP TABLE IF EXISTS known;
                CREATE TABLE known(path TEXT PRIMARY KEY, came INTEGER, gone INTEGER, version TEXT);
                INSERT OR IGNORE INTO known SELECT path,0,NULL,'' FROM files;",
            )?;
            // Re-index the old link keys without touching drafts, pending edits or Markdown.
            db.execute_batch("CREATE TABLE IF NOT EXISTS aliases(path TEXT,target TEXT,title TEXT,PRIMARY KEY(path,target));
                CREATE INDEX IF NOT EXISTS alias_keys ON aliases(target);
                CREATE TABLE IF NOT EXISTS tags(path TEXT, name TEXT, label TEXT, PRIMARY KEY(path,name));
                CREATE INDEX IF NOT EXISTS tag_names ON tags(name,path);
                UPDATE files SET modified='';")
        })?;
        // Only the disposable search index can use relaxed fsync, never drafts or the outbox.
        index.pragma_update(None, "synchronous", "NORMAL")?;
        Ok(index)
    }
    fn index_one(
        &self,
        db: &Connection,
        path: &str,
        data: Option<&[u8]>,
        stamp: &str,
    ) -> Result<()> {
        let row = db
            .query_row("SELECT rowid FROM files WHERE path=?", [path], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?;
        if let Some(row) = row {
            db.execute("DELETE FROM docs WHERE rowid=?", [row])?;
            db.execute("DELETE FROM links WHERE path=?", [path])?;
            db.execute("DELETE FROM aliases WHERE path=?", [path])?;
            db.execute("DELETE FROM tags WHERE path=?", [path])?;
            db.execute("DELETE FROM files WHERE path=?", [path])?;
        }
        if data.is_none() {
            db.execute(
                "UPDATE known SET gone=unixepoch() WHERE path=? AND gone IS NULL",
                [path],
            )?;
        }
        if let Some(data) = data {
            let text = text_of(data)?;
            db.execute(
                "INSERT INTO known VALUES(?1,unixepoch(),NULL,?2)
                 ON CONFLICT(path) DO UPDATE SET version=?2,
                    came=CASE WHEN gone IS NULL THEN came ELSE unixepoch() END,gone=NULL",
                params![path, hash(data)],
            )?;
            let stem = key(&path[..path.len() - 3]);
            let title = stem.rsplit('/').next().unwrap_or("");
            db.execute(
                "INSERT INTO files VALUES(?,?,?,?)",
                params![path, stamp, stem, title],
            )?;
            db.execute(
                "INSERT INTO docs(rowid,path,body) VALUES(?,?,?)",
                params![db.last_insert_rowid(), path, text],
            )?;
            let mut q = db.prepare_cached("INSERT OR IGNORE INTO links VALUES(?,?)")?;
            let parsed = markdown::parse_at(&text, Some(path));
            let properties = markdown::metadata::properties(&text);
            tags::index(db, path, &text, &parsed, &properties)?;
            for link in parsed.links {
                q.execute(params![path, target_key(&link.target)])?;
            }
            for alias in markdown::metadata::aliases(&properties) {
                db.execute(
                    "INSERT OR IGNORE INTO aliases VALUES(?,?,?)",
                    params![path, target_key(&alias), alias],
                )?;
            }
        }
        Ok(())
    }
    /// Whether a note that is at `to` can be the one that went from `path`. It is a copy when it
    /// was there before the other went.
    pub(crate) fn may_be_moved(&self, db: &Connection, path: &str, to: &str) -> Result<bool> {
        let times = |path: &str| {
            db.query_row("SELECT came,gone FROM known WHERE path=?", [path], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .optional()
        };
        Ok(match (times(path)?, times(to)?) {
            (_, None | Some((_, Some(_)))) => true,
            // A new name can be seen a little before the old one is missed.
            (Some((_, Some(gone))), Some((came, None))) => came + 10 >= gone,
            (_, Some((_, None))) => false,
        })
    }
    /// The same for a note whose text nobody has read: the index knows what it held.
    pub(crate) fn moved_unread(&self, path: &str) -> Result<Value> {
        self.index_all()?;
        let db = self.index_db()?;
        let found: Vec<String> = db
            .prepare(
                "SELECT other.path FROM known JOIN known other USING(version)
                 WHERE known.path=?1 AND version<>'' AND other.path<>?1 AND other.gone IS NULL",
            )?
            .query_map([path], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut new = vec![];
        for to in found {
            if self.may_be_moved(&db, path, &to)? {
                new.push(to);
            }
        }
        Ok(json!(the_one(path, new)))
    }
    pub fn update_index(&self, path: &str, data: Option<&[u8]>) -> Result<()> {
        if !note_path(path) {
            return Ok(());
        }
        let db = self.index_db()?;
        let tx = writing(&db)?;
        self.index_one(&tx, path, data, "")?;
        tx.commit()?;
        Ok(())
    }
    /// The full-text index keeps the words of a removed note until its parts are merged.
    pub(crate) fn scrub_index(&self, path: &str) -> Result<()> {
        self.update_index(path, None)?;
        let db = self.index_db()?;
        db.execute("DELETE FROM known WHERE path=?", [path])?;
        db.execute("INSERT INTO docs(docs) VALUES('optimize')", [])?;
        vault::erase::scrub(&db)
    }
    fn index_all(&self) -> Result<Value> {
        let files = self.listing(true)?.files;
        let db = self.index_db()?;
        let mut saved = db
            .prepare("SELECT path,modified FROM files")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
        let mut skipped = vec![];
        let mut count = 0;
        for batch in files.chunks(32) {
            let mut work = vec![];
            for file in batch {
                let (path, stamp) = (&file.path, &file.stamp);
                if saved.remove(path).as_deref() != Some(stamp.as_str()) {
                    work.push((path, stamp));
                }
            }
            if work.is_empty() {
                continue;
            }
            let tx = writing(&db)?;
            for (path, stamp) in work {
                let Ok(Some(bytes)) = self.bytes(path) else {
                    skipped.push(path);
                    continue;
                };
                if text_of(&bytes).is_err() {
                    skipped.push(path);
                    continue;
                }
                self.index_one(&tx, path, Some(&bytes), stamp)?;
                count += 1;
            }
            tx.commit()?;
        }
        if !saved.is_empty() {
            let tx = writing(&db)?;
            for p in saved.keys() {
                // Keep a note that was saved after the listing.
                if !self
                    .locate(p, false)
                    .is_ok_and(|file| file.try_exists().unwrap_or(false))
                {
                    self.index_one(&tx, p, None, "")?;
                }
            }
            tx.commit()?;
        }
        Ok(json!({"count":files.len()-skipped.len(),"updated":count,"skipped":skipped}))
    }
    fn new_link_path(&self, db: &Connection, target: &str) -> Result<Option<String>> {
        let name = target.split(['#', '|']).next().unwrap_or_default().trim();
        let name = name.strip_prefix("./").unwrap_or(name);
        if name.len() > 1024 || name.is_empty() || name.ends_with('/') || name.contains(['[', ']'])
        {
            return Ok(None);
        }
        let path = if note_path(name) {
            name.to_string()
        } else {
            let file = name.rsplit('/').next().unwrap_or(name);
            if file.rsplit_once('.').is_some_and(|(_, ext)| {
                ext.bytes().all(|c| c.is_ascii_alphanumeric())
                    && ext.bytes().any(|c| c.is_ascii_alphabetic())
            }) {
                return Ok(None);
            }
            format!("{name}.md")
        };
        // Preview only. The caller must still use an empty version when creating the note.
        if !self.resolve(db, target)?.is_empty() {
            return Ok(None);
        }
        let Ok(dest) = self.walk(&path, true) else {
            return Ok(None);
        };
        if dest.try_exists()? || self.has_unresolved_changes(&path)? {
            return Ok(None);
        }
        Ok(Some(path))
    }

    fn resolve(&self, db: &Connection, target: &str) -> Result<Vec<String>> {
        Self::resolve_key(db, &target_key(target))
    }
    pub(crate) fn resolve_key(db: &Connection, k: &str) -> Result<Vec<String>> {
        if k.is_empty() {
            return Ok(vec![]);
        }
        let (lookup, sql) = if let Some(full) = k.strip_prefix("./") {
            (full, "SELECT path FROM files WHERE stem=?1 ORDER BY path")
        } else {
            (
                k,
                "SELECT path FROM files WHERE stem=?1 OR title=?1 OR path IN(SELECT path FROM aliases WHERE target=?1) ORDER BY stem=?1 DESC,title=?1 DESC,path",
            )
        };
        let mut q = db.prepare_cached(sql)?;
        let names = q
            .query_map([lookup], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(names)
    }
    // A short title is safe only while a link to it selects exactly this note.
    // At the root, "./" distinguishes a precise path from a title or alias.
    fn wiki_name(
        &self,
        db: &Connection,
        path: &str,
        original: &str,
        short: bool,
    ) -> Result<String> {
        let stem = &path[..path.len() - 3];
        if !short && stem.contains('/') {
            return Ok(stem.into());
        }
        let title = stem.rsplit('/').next().unwrap_or(stem);
        if self.resolve(db, title)?.iter().all(|p| p == original) {
            Ok(title.into())
        } else if stem.contains('/') {
            Ok(stem.into())
        } else {
            Ok(format!("./{stem}"))
        }
    }
    // The link keys that lead to exactly this note.
    fn keys_of(&self, db: &Connection, path: &str) -> Result<BTreeSet<String>> {
        let stem = target_key(path);
        let title = stem.rsplit('/').next().unwrap_or("");
        let mut keys = BTreeSet::from([format!("./{stem}"), stem.clone(), title.to_owned()]);
        for alias in db
            .prepare("SELECT target FROM aliases WHERE path=?")?
            .query_map([path], |r| r.get::<_, String>(0))?
        {
            keys.insert(alias?);
        }
        let mut exact = BTreeSet::new();
        for key in keys {
            if self.resolve(db, &key)? == [path] {
                exact.insert(key);
            }
        }
        Ok(exact)
    }
    fn inbound(&self, db: &Connection, path: &str) -> Result<BTreeSet<String>> {
        let mut candidates = BTreeSet::new();
        let mut q = db.prepare("SELECT path FROM links WHERE target=?")?;
        for target in self.keys_of(db, path)? {
            for entry in q.query_map([target], |r| r.get::<_, String>(0))? {
                candidates.insert(entry?);
            }
        }
        Ok(candidates)
    }
    pub fn rename_preview(&self, path: &str, to: &str) -> Result<Value> {
        vault::same_kind(path, to)?;
        ensure!(
            self.locate(path, false)?.is_file(),
            crate::t("Original note not found.")
        );
        ensure!(
            !self.locate(to, true)?.try_exists()?,
            crate::t("That name is already in use.")
        );
        self.link_preview(
            &HashMap::from([(path.to_owned(), to.to_owned())]),
            Some(path),
        )
    }
    pub(crate) fn link_preview(
        &self,
        moves: &HashMap<String, String>,
        single: Option<&str>,
    ) -> Result<Value> {
        if moves.is_empty() {
            return Ok(json!([]));
        }
        // A note that cannot be read may hold a link that would break. One that is no text has none,
        // and does not keep the others from getting another name.
        let scanned = self.index_all()?;
        let skipped = scanned["skipped"].as_array().into_iter().flatten();
        let mut skipped = skipped.filter_map(Value::as_str);
        ensure!(
            skipped.all(|path| matches!(self.bytes(path), Ok(Some(_)))),
            crate::t("Some notes could not be read.")
        );
        let db = self.index_db()?;
        let mut result = vec![];
        let attachment = match single {
            Some(path) if !note_path(path) => Some(attached::Attached::new(self, path)?),
            _ => None,
        };
        let sources = if let Some(attachment) = &attachment {
            attachment.inbound(&db)?
        } else if let Some(path) = single {
            let mut sources = self.inbound(&db, path)?;
            sources.insert(path.to_owned());
            sources
        } else {
            // Build one proposal per source, even when it links to several moved files.
            db.prepare("SELECT DISTINCT path FROM links")?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<BTreeSet<_>>>()?
        };
        for source in sources {
            let destination = moves.get(&source).unwrap_or(&source);
            let moved =
                source.rsplit_once('/').map(|p| p.0) != destination.rsplit_once('/').map(|p| p.0);
            let bytes = self
                .bytes(&source)?
                .context(crate::t("Reload the linking note."))?;
            let before = text_of(&bytes)?;
            let mut after = before.clone();
            let mut end = before.len();
            for link in markdown::parse_at(&before, Some(&source))
                .links
                .into_iter()
                .rev()
            {
                let Some(range) = link.destination else {
                    continue;
                };
                if range.end > end {
                    continue;
                }
                let raw = &before[range.clone()];
                let targets = self.resolve(&db, &link.target)?;
                let target = link.target.split(['#', '|']).next().unwrap_or("");
                let exact = target.strip_prefix("./").unwrap_or(target);
                let path = match targets.as_slice() {
                    [path] => path.as_str(),
                    [] if attachment.as_ref().is_some_and(|a| a.found_by(target)) => {
                        single.unwrap_or(exact)
                    }
                    [] if moves.contains_key(exact) || moved => exact,
                    _ => continue,
                };
                let to = moves.get(path).map(String::as_str).unwrap_or(path);
                if to.contains(['#', '[', ']', '|']) || path.contains(['#', '[', ']', '|']) {
                    continue;
                }
                let next = if link.wiki {
                    if to == path {
                        continue;
                    }
                    let original = raw.trim();
                    if let Some(attachment) = &attachment {
                        let new = attachment.renamed(original, to);
                        if new == original {
                            continue;
                        }
                        end = range.start;
                        after.replace_range(range, &raw.replacen(original, &new, 1));
                        continue;
                    }
                    if !note_path(path) {
                        let Some(new) = original
                            .strip_suffix(path)
                            .map(|prefix| format!("{prefix}{to}"))
                        else {
                            continue;
                        };
                        end = range.start;
                        after.replace_range(range, &raw.replacen(original, &new, 1));
                        continue;
                    }
                    let old = target_key(path);
                    let title = old.rsplit('/').next().unwrap_or("");
                    let k = target_key(original);
                    // A frontmatter alias continues to work; only literal names move.
                    if (k != old && k != title && k != format!("./{old}")) || targets.is_empty() {
                        continue;
                    }
                    let mut new = if original.starts_with("./") {
                        format!("./{}", &to[..to.len() - 3])
                    } else {
                        self.wiki_name(&db, to, path, !original.contains('/'))?
                    };
                    if original.to_ascii_lowercase().ends_with(".md") {
                        new.push_str(&to[to.len() - 3..]);
                    }
                    raw.replacen(original, &new, 1)
                } else if path != to {
                    markdown::relative_url(destination, to)
                } else if moved {
                    // Markdown paths are relative to the file containing the link.
                    // Only propose a new path to a file known to exist inside this Vault.
                    let Some(target) = link.target.strip_prefix("./") else {
                        continue;
                    };
                    let target = target.split('#').next().unwrap_or("");
                    if !self.walk(target, false).is_ok_and(|file| file.is_file()) {
                        continue;
                    }
                    markdown::relative_url(destination, target)
                } else {
                    continue;
                };
                end = range.start;
                after.replace_range(range, &next);
            }
            if before != after {
                result.push(
                    json!({"path":destination,"version":hash(&bytes),"before":before,"after":after}),
                );
            }
        }
        Ok(Value::Array(result))
    }
    pub(crate) fn suggest_links(&self, result: &mut Value, preview: Value) -> Result<()> {
        let mut proposals = vec![];
        let mut skipped = vec![];
        for entry in preview.as_array().context(t("Cannot check links."))? {
            let path = field(entry, "path")?;
            match self.propose(
                path,
                field(entry, "version")?,
                field(entry, "after")?,
                t("Update links"),
            ) {
                Ok(item) => proposals.push(item),
                Err(_) => skipped.push(path),
            }
        }
        result["proposals"] = Value::Array(proposals);
        result["skipped"] = json!(skipped);
        Ok(())
    }
    // Candidates for the text typed after "[[". Every client inserts the same strings:
    // a note by its path, an alias as "path|alias" and a heading as "path#heading".
    fn link_candidates(&self, db: &Connection, r: &Value) -> Result<Value> {
        let query = field(r, "query")?;
        ensure!(
            query.len() <= 1024 && !query.contains(['\0', '\n', '\r', '[', ']', '|']),
            crate::t("Cannot find link suggestions.")
        );
        let limit = r["limit"].as_u64().unwrap_or(8).clamp(1, 50) as usize;
        let current = r["path"].as_str().filter(|p| note_path(p));
        // Prefer the unsaved editor text for headings of the note being edited.
        let own = || -> Option<String> {
            if let Some(text) = r["text"].as_str() {
                return Some(text.to_owned());
            }
            let bytes = self.bytes(current?).ok()??;
            text_of(&bytes).ok()
        };
        let mut out = vec![];
        if let Some((note, heading)) = query.split_once('#') {
            let needle = key(heading.trim());
            if note.trim().is_empty() {
                if let Some(text) = own() {
                    headings_of(&text, "", t("This note"), &needle, limit, &mut out);
                }
                return Ok(Value::Array(out));
            }
            for path in self.resolve(db, note)?.iter().take(5) {
                let Ok(Some(bytes)) = self.bytes(path) else {
                    continue;
                };
                let Ok(text) = text_of(&bytes) else {
                    continue;
                };
                let name = self.wiki_name(db, path, path, false)?;
                headings_of(&text, &name, &name, &needle, limit, &mut out);
            }
            return Ok(Value::Array(out));
        }
        let needle = key(query.trim());
        let mut ranked: Vec<(i64, u8, Value)> = vec![];
        let mut notes = db.prepare_cached(
            "SELECT path,CASE WHEN title=?1 THEN 0 WHEN substr(title,1,length(?1))=?1 THEN 1
                WHEN instr(title,?1)>0 THEN 2 ELSE 3 END AS rank
             FROM files WHERE instr(stem,?1)>0 ORDER BY rank,length(title),path LIMIT ?2",
        )?;
        let mut rows = notes.query(params![needle, limit])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let stem = &path[..path.len() - 3];
            let (folder, name) = stem.rsplit_once('/').unwrap_or(("", stem));
            let insert = self.wiki_name(db, &path, &path, false)?;
            ranked.push((
                row.get(1)?,
                0,
                json!({"insert":insert,"label":name,"detail":folder,"kind":"note"}),
            ));
        }
        let mut names = db.prepare_cached(
            "SELECT path,title,CASE WHEN target=?1 THEN 0 WHEN substr(target,1,length(?1))=?1 THEN 1
                ELSE 2 END AS rank
             FROM aliases WHERE instr(target,?1)>0 ORDER BY rank,length(target),path LIMIT ?2",
        )?;
        let mut rows = names.query(params![needle, limit])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let alias: String = row.get(1)?;
            let stem = self.wiki_name(db, &path, &path, false)?;
            ranked.push((
                row.get(2)?,
                1,
                json!({"insert":format!("{stem}|{alias}"),"label":alias,"detail":stem,"kind":"alias"}),
            ));
        }
        // In a table, a bar without a backslash is the edge of a cell.
        if r["table"] == true {
            for (_, _, item) in &mut ranked {
                item["insert"] = json!(item["insert"].as_str().unwrap_or("").replace('|', "\\|"));
            }
        }
        ranked.sort_by_key(|(rank, kind, _)| (*rank, *kind));
        out.extend(ranked.into_iter().take(limit).map(|(_, _, item)| item));
        if out.len() < limit
            && let Some(text) = own()
        {
            headings_of(&text, "", t("This note"), &needle, limit, &mut out);
        }
        Ok(Value::Array(out))
    }
    pub fn index_ops(&self, op: &str, r: &Value) -> Result<Value> {
        if op == "index" {
            return self.index_all();
        }
        if op == "renamePreview" {
            return self.rename_preview(field(r, "path")?, field(r, "to")?);
        }
        let db = self.index_db()?;
        if op == "linkCandidates" {
            return self.link_candidates(&db, r);
        }
        if op == "tagCandidates" {
            return tags::candidates(&db, r);
        }
        if op == "tags" {
            return tags::list(&db, r);
        }
        if op == "graph" {
            return graph::get(&db, r);
        }
        if op == "aliases" {
            let mut q = db.prepare("SELECT path,title FROM aliases ORDER BY title,path")?;
            let rows = q.query_map([], |r| {
                Ok(json!({"path":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?}))
            })?;
            return Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?));
        }
        if op == "resolve" {
            return Ok(json!(self.resolve(&db, field(r, "target")?)?));
        }
        if op == "newLinkPath" {
            return Ok(json!({"path":self.new_link_path(&db, field(r, "target")?)?}));
        }
        if op == "missingLinks" {
            let targets: BTreeSet<String> = serde_json::from_value(r["targets"].clone())?;
            let mut missing = vec![];
            for target in targets.into_iter().take(500) {
                if self.new_link_path(&db, &target)?.is_some() {
                    missing.push(target);
                }
            }
            return Ok(json!(missing));
        }
        if op == "backlinks" {
            let path = field(r, "path")?;
            if !note_path(path) {
                return Ok(json!(attached::Attached::new(self, path)?.inbound(&db)?));
            }
            return Ok(json!(self.inbound(&db, path)?));
        }
        if op == "linkedMentions" {
            return self.linked_mentions(&db, r);
        }
        if op == "noteEmbeds" {
            return self.note_embeds(&db, r);
        }
        let limit = r["limit"].as_u64().unwrap_or(50).clamp(1, 500) as usize;
        let _active = r
            .get("searchId")
            .map(|_| ActiveSearch::start(&db, r))
            .transpose()?;
        let mentions = op == "mentions";
        let term = if mentions {
            format!("mentions:{}", field(r, "path")?)
        } else {
            field(r, "query")?.trim().to_owned()
        };
        let query = term.as_str();
        ensure!(
            query.len() <= 4096 && !query.contains('\0'),
            crate::t("Search term too long.")
        );
        // Rank names before limiting the (potentially much larger) body result set.
        // In particular a short Japanese query must not sort every note body.
        let needle = key(query);
        let paged = op == "searchPage" || mentions;
        let want = limit + usize::from(paged);
        let mut rank = -1i64;
        let mut name = String::new();
        let mut rowid = 0i64;
        if let Some(cursor) = r["cursor"].as_str().filter(|s| !s.is_empty() && paged) {
            let (term, level, path, row): (String, i64, String, i64) =
                serde_json::from_str(cursor)?;
            ensure!(
                term == query && (0..=4).contains(&level) && row >= 0,
                crate::t("Reopen the search results.")
            );
            (rank, name, rowid) = (level, path, row);
        }
        if mentions {
            let expr = references::mentions(&db, field(r, "path")?)?;
            return expr.search(&db, query, rowid, limit, true);
        }
        if let Some(expr) = search::parse(query)? {
            return expr.search(&db, query, rowid, limit, paged);
        }
        let literal = search::literal(query)?;
        let result = |path: &str, text: &str| {
            search::result(path, text, literal.find(text).map(|m| m.range()))
        };
        // Seek past the last returned name or FTS row. A name can also be a
        // body hit on any later page, so exclude all named hits in SQL.
        const NAMED: &str = "WITH ranked(path,rank) AS (
                SELECT path,CASE WHEN title=?1 OR stem=?1 THEN 0 ELSE 2 END
                    FROM files WHERE instr(stem,?1)>0
                UNION ALL
                SELECT path,CASE WHEN target=?1 THEN 1 ELSE 3 END
                    FROM aliases WHERE instr(target,?1)>0
            ) ";
        let mut out = Vec::with_capacity(limit);
        let tx = db.unchecked_transaction()?;
        let mut more = false;
        if rank < 4 {
            let mut names = tx.prepare(&format!(
                "{NAMED}, best AS (
                SELECT path,min(rank) AS relevance FROM ranked GROUP BY path
                HAVING (min(rank),path)>(?2,?3)
                ORDER BY relevance,path LIMIT ?4
            )
            SELECT best.path,best.relevance,docs.body FROM best
            JOIN files ON files.path=best.path JOIN docs ON docs.rowid=files.rowid
            ORDER BY best.relevance,best.path"
            ))?;
            let mut named = names.query(params![needle, rank, name, want])?;
            while let Some(row) = named.next()? {
                if out.len() == limit {
                    more = true;
                    break;
                }
                name = row.get(0)?;
                rank = row.get(1)?;
                let text = row.get_ref(2)?.as_str()?;
                out.push(result(&name, text));
            }
        }
        if out.len() < want && !more {
            let (condition, pattern) = if query.chars().count() >= 3 {
                ("docs MATCH ?2", search::phrase(query))
            } else {
                (
                    "(instr(lower(path),lower(?2)) OR instr(lower(body),lower(?2)))",
                    query.into(),
                )
            };
            let mut stmt = tx.prepare(&format!(
                "{NAMED} SELECT rowid,path,body FROM docs WHERE {condition} AND rowid>?3
                AND rowid NOT IN (SELECT files.rowid FROM ranked JOIN files USING(path))
                ORDER BY rowid LIMIT ?4"
            ))?;
            let mut rows = stmt.query(params![needle, pattern, rowid, want - out.len()])?;
            while let Some(row) = rows.next()? {
                if out.len() == limit {
                    more = true;
                    break;
                }
                rowid = row.get(0)?;
                rank = 4;
                name.clear();
                let text = row.get_ref(2)?.as_str()?;
                out.push(result(row.get_ref(1)?.as_str()?, text));
            }
        }
        tx.commit()?;
        if !paged {
            return Ok(Value::Array(out));
        }
        let next = more
            .then(|| serde_json::to_string(&(query, rank, name, rowid)))
            .transpose()?;
        Ok(json!({"items":out,"next":next}))
    }
}

// A heading that contains wiki-link syntax cannot be addressed as "note#heading".
fn headings_of(
    text: &str,
    prefix: &str,
    detail: &str,
    needle: &str,
    limit: usize,
    out: &mut Vec<Value>,
) {
    let mut seen = BTreeSet::new();
    for heading in markdown::parse_at(text, None).headings {
        if out.len() >= limit {
            break;
        }
        let title = heading.title;
        if title.is_empty()
            || title.contains(['|', '[', ']', '#', '^'])
            || !key(&title).contains(needle)
            || !seen.insert(key(&title))
        {
            continue;
        }
        out.push(json!({"insert":format!("{prefix}#{title}"),"label":title,"detail":detail,"kind":"heading"}));
    }
}
