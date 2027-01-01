use super::*;
use crate::markdown::{Document, begins_tag, metadata::Property, tag_prefix};

pub(super) fn in_note<'a>(
    text: &'a str,
    parsed: &'a Document,
    properties: &'a [Property],
) -> impl Iterator<Item = (&'a str, std::ops::Range<usize>)> {
    let yaml = properties
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case("tags") || p.name.eq_ignore_ascii_case("tag"))
        .flat_map(move |p| {
            p.values().filter_map(move |item| {
                let label = item.trim().strip_prefix('#').unwrap_or(item.trim());
                if tag_prefix(label) != Some(label) {
                    return None;
                }
                let raw = &text[p.range.clone()];
                let skip = raw.find(':').map_or(0, |i| i + 1);
                let range = raw[skip..]
                    .find(label)
                    .map(|offset| {
                        let start = p.range.start + skip + offset;
                        start..start + label.len()
                    })
                    .unwrap_or_else(|| p.range.clone());
                Some((label, range))
            })
        });
    let inline = parsed
        .spans
        .iter()
        .filter(|s| s.kind == "tag")
        .map(move |s| (&text[s.start + 1..s.end], s.start..s.end));
    inline.chain(yaml)
}

pub(super) fn index(
    db: &Connection,
    path: &str,
    text: &str,
    parsed: &Document,
    properties: &[Property],
) -> Result<()> {
    let mut insert = db.prepare_cached("INSERT OR IGNORE INTO tags VALUES(?,?,?)")?;
    let mut seen = BTreeSet::new();
    for (tag, _) in in_note(text, parsed, properties) {
        // Count notes rather than occurrences, including for a tag shared by siblings.
        for end in tag.match_indices('/').map(|(i, _)| i).chain([tag.len()]) {
            let label = &tag[..end];
            if seen.insert(label) {
                insert.execute(params![path, key(label), label])?;
            }
        }
    }
    Ok(())
}

pub(super) fn list(db: &Connection, r: &Value) -> Result<Value> {
    let query = key(r["query"]
        .as_str()
        .unwrap_or("")
        .trim()
        .trim_start_matches('#'));
    let limit = r["limit"].as_u64().unwrap_or(500).clamp(1, 5000) as usize;
    let mut q = db.prepare(
        "SELECT min(label), count(*) FROM tags WHERE instr(name,?1)>0
        GROUP BY name ORDER BY count(*) DESC, name LIMIT ?2",
    )?;
    let rows = q.query_map(params![query, limit], |row| {
        Ok(json!({"tag":row.get::<_,String>(0)?, "count":row.get::<_,i64>(1)?}))
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

/// The tags that the one in front of the caret can become. `line` is what stands before the caret
/// in its line.
pub(super) fn candidates(db: &Connection, r: &Value) -> Result<Value> {
    let line = field(r, "line")?;
    let limit = r["limit"].as_u64().unwrap_or(8).clamp(1, 50) as usize;
    let none = || Ok(json!({"typed":"","tags":[]}));
    let Some((before, typed)) = line.rsplit_once('#') else {
        return none();
    };
    // `[words](#heading)` is a link.
    if typed.is_empty()
        || typed.len() > 1024
        || !begins_tag(before)
        || before.ends_with("](")
        || tag_prefix(typed) != Some(typed.strip_suffix('/').unwrap_or(typed))
    {
        return none();
    }
    // A tag that is complete leaves Enter its own meaning. The note may be saved already with the
    // letters that were typed so far, and they are no tag. So only its text tells what it has.
    let name = key(typed);
    let path = r["path"].as_str().unwrap_or("");
    let own = r["text"].as_str().unwrap_or("");
    let complete: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM tags WHERE name=?1 AND path<>?2)",
        params![name, path],
        |row| row.get(0),
    )?;
    let twice = || {
        let whole = own
            .match_indices('#')
            .filter(|(at, _)| tag_prefix(&own[at + 1..]).is_some_and(|tag| key(tag) == name));
        whole.take(2).count() == 2
    };
    if complete || twice() {
        return none();
    }
    let mut q = db.prepare_cached(
        "SELECT min(label),count(*),substr(name,1,length(?1))=?1 AS first,max(path<>?2) FROM tags
        WHERE name<>?1 AND (first OR instr(name,'/'||?1)>0)
        GROUP BY name ORDER BY first DESC,count(*) DESC,length(name),name",
    )?;
    let mut rows = q.query(params![name, path])?;
    let mut tags = vec![];
    while tags.len() < limit
        && let Some(row) = rows.next()?
    {
        let (tag, others): (String, bool) = (row.get(0)?, row.get(3)?);
        if others || own.contains(&tag) {
            tags.push(json!({"tag":tag, "count":row.get::<_,i64>(1)?}));
        }
    }
    Ok(json!({"typed":typed,"tags":tags}))
}
