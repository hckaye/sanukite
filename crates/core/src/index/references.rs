use super::*;
use regex::RegexBuilder;

pub(super) fn mentions(db: &Connection, path: &str) -> Result<search::Expression> {
    ensure!(note_path(path), crate::t("Select a Markdown file."));
    let stem = path[..path.len() - 3].rsplit('/').next().unwrap_or("");
    let mut names = vec![stem.to_owned()];
    let mut q = db.prepare("SELECT title FROM aliases WHERE path=?1")?;
    for alias in q.query_map([path], |r| r.get::<_, String>(0))? {
        names.push(alias?);
    }
    names.retain(|name| !name.is_empty() && name.len() <= 4096);
    ensure!(!names.is_empty(), crate::t("Select a Markdown file."));
    names.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    names.dedup();
    // A trigram OR is safe only if every alias can produce a trigram.
    let filter =
        (names.len() <= 64 && names.iter().all(|s| s.chars().nth(2).is_some())).then(|| {
            format!(
                "body : ({})",
                names
                    .iter()
                    .map(|s| search::phrase(s))
                    .collect::<Vec<_>>()
                    .join(" OR ")
            )
        });
    let pattern = names
        .iter()
        .map(|s| regex::escape(s))
        .collect::<Vec<_>>()
        .join("|");
    let names = RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .size_limit(2 * 1024 * 1024)
        .dfa_size_limit(512 * 1024)
        .build()
        .map_err(|_| anyhow::anyhow!(t("Search term too long.")))?;
    Ok(search::Expression::Mentions {
        path: path.to_owned(),
        names,
        filter,
    })
}

impl Vault {
    /// The sentences in other notes that link here, one entry for each link. Entries of the
    /// same note follow each other.
    pub(super) fn linked_mentions(&self, db: &Connection, request: &Value) -> Result<Value> {
        let path = field(request, "path")?;
        ensure!(note_path(path), crate::t("Select a Markdown file."));
        let limit = request["limit"].as_u64().unwrap_or(50).clamp(1, 500) as usize;
        let (term, from, after): (String, String, Option<usize>) = match request["cursor"].as_str()
        {
            Some(cursor) if !cursor.is_empty() => serde_json::from_str(cursor)?,
            _ => (path.to_owned(), String::new(), None),
        };
        ensure!(term == path, crate::t("Reopen the search results."));
        let keys = self.keys_of(db, path)?;
        let mut sources = self.inbound(db, path)?;
        sources.remove(path);
        let mut body = db.prepare(
            "SELECT docs.body FROM files JOIN docs ON docs.rowid=files.rowid WHERE files.path=?",
        )?;
        let mut items = vec![];
        let mut next = None;
        'notes: for source in sources.range(from.clone()..) {
            let Some(text) = body
                .query_row([source], |row| row.get::<_, String>(0))
                .optional()?
            else {
                continue;
            };
            let found =
                markdown::linked(&text, source, |target| keys.contains(&target_key(target)));
            for hit in found {
                if *source == from && after.is_some_and(|after| hit.link.start <= after) {
                    continue;
                }
                if items.len() == limit {
                    let last: &Value = &items[limit - 1];
                    next = Some(serde_json::to_string(&(
                        path,
                        &last["path"],
                        &last["matchStart"],
                    ))?);
                    break 'notes;
                }
                let snippet = format!("{}{}{}", hit.lead, hit.name, hit.tail);
                items.push(
                    json!({"path":source,"snippet":snippet,"lead":hit.lead,"name":hit.name,
                    "tail":hit.tail,"matchStart":hit.link.start,"matchEnd":hit.link.end,
                    "matchText":&text[hit.link]}),
                );
            }
        }
        Ok(json!({"items":items,"next":next,"notes":sources.len()}))
    }

    pub(super) fn note_embeds(&self, db: &Connection, request: &Value) -> Result<Value> {
        let current = field(request, "path")?;
        ensure!(note_path(current), crate::t("Select a Markdown file."));
        let targets = request["targets"]
            .as_array()
            .context(crate::t("Select a Markdown file."))?;
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for target in targets.iter().filter_map(Value::as_str).take(8) {
            if target.len() > 4096 || target.contains([':', '\0']) || !seen.insert(target) {
                continue;
            }
            let paths = self.resolve(db, target)?;
            let [path] = paths.as_slice() else { continue };
            if path == current || !note_path(path) {
                continue;
            }
            // An index entry can outlive access to the file. Only embed bytes
            // from a currently readable file inside this vault.
            let Some(text) = self
                .bytes(path)
                .ok()
                .flatten()
                .and_then(|b| text_of(&b).ok())
            else {
                continue;
            };
            let fragment = target
                .split('|')
                .next()
                .and_then(|s| s.split_once('#'))
                .map(|(_, s)| s.trim())
                .unwrap_or("");
            let Some(body) = markdown::excerpt(&text, fragment) else {
                continue;
            };
            let end = body.char_indices().nth(4096).map_or(body.len(), |(n, _)| n);
            out.push(json!({"target":target, "path":path, "text":&body[..end], "truncated":end<body.len()}));
        }
        Ok(Value::Array(out))
    }
}
