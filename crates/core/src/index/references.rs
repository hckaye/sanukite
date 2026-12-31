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
