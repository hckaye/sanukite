//! Edit a single top-level property without reserializing the rest of a note.
use super::key;
use crate::{field, t};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashMap, ops::Range};

#[derive(Serialize)]
pub struct Property {
    pub name: String,
    pub kind: &'static str,
    pub value: String,
    pub editable: bool,
    #[serde(skip)]
    pub range: Range<usize>,
    #[serde(skip)]
    pub empty: bool,
    #[serde(skip)]
    comment: String,
}

impl Property {
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.value.split('\n').filter(|_| self.kind != "raw")
    }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with([
            '-', '?', '!', '&', '*', '|', '>', '%', '@', '\u{60}', '"', '\'',
        ])
        && !name.contains([':', '#', '[', ']', '{', '}', '\u{feff}'])
        && !name.chars().any(char::is_control)
}

// Only recognize scalar and list forms that can be round-tripped without guessing.
fn scalar(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.starts_with('"') {
        serde_json::from_str::<String>(value).ok()
    } else if let Some(single) = value.strip_prefix('\'') {
        let body = single.strip_suffix('\'')?;
        (!body.replace("''", "").contains('\'')).then(|| body.replace("''", "'"))
    } else if value.starts_with(['#', '[', '{', '&', '*', '!', '>', '|', ']', '}', '@', '%'])
        || value.contains(": ")
        || value.starts_with("- ")
        || value.starts_with("? ")
    {
        None
    } else {
        Some(value.to_owned())
    }
}

// Quotes can contain both commas and hashes. Return only delimiters outside them.
fn delimiters(raw: &str, separator: char) -> impl Iterator<Item = usize> + '_ {
    let mut quote = None;
    let mut escaped = false;
    let mut blank = true;
    raw.char_indices().filter_map(move |(i, c)| {
        let previous_blank = blank;
        blank = c.is_whitespace();
        if escaped {
            escaped = false;
        } else if quote == Some('"') && c == '\\' {
            escaped = true;
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() {
            if matches!(c, '"' | '\'') && (previous_blank || raw[..i].ends_with(['[', ','])) {
                quote = Some(c);
            } else if c == separator && (c != '#' || previous_blank) {
                return Some(i);
            }
        }
        None
    })
}

fn flow_list(raw: &str) -> Option<Vec<String>> {
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    let mut values = vec![];
    let mut from = 0;
    for i in delimiters(inner, ',').chain([inner.len()]) {
        let item = inner[from..i].trim();
        if !item.is_empty() {
            let value = scalar(item)?;
            if value.contains(['\r', '\n']) {
                return None;
            }
            values.push(value);
        }
        from = i + 1;
    }
    Some(values)
}

fn valid_date(s: &str, time: bool) -> bool {
    let bytes = s.as_bytes();
    if !(if time {
        matches!(bytes.len(), 16 | 19)
    } else {
        bytes.len() == 10
    }) || bytes[4] != b'-'
        || bytes[7] != b'-'
        || time
            && (bytes[10] != b'T' || bytes[13] != b':' || bytes.len() == 19 && bytes[16] != b':')
    {
        return false;
    }
    let number = |range: Range<usize>| {
        bytes[range]
            .iter()
            .try_fold(0u32, |n, &b| {
                b.is_ascii_digit().then(|| n * 10 + u32::from(b - b'0'))
            })
            .unwrap_or(u32::MAX)
    };
    let year = number(0..4);
    let month = number(5..7);
    let day = number(8..10);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    year <= 9999
        && (1..=days).contains(&day)
        && (!time
            || number(11..13) < 24
                && number(14..16) < 60
                && (bytes.len() != 19 || number(17..19) < 60))
}

fn classify(raw: &str) -> &'static str {
    if matches!(raw, "true" | "false") {
        "checkbox"
    } else if serde_json::from_str::<serde_json::Number>(raw).is_ok() {
        "number"
    } else if valid_date(raw, false) {
        "date"
    } else if valid_date(raw, true) {
        "datetime"
    } else {
        "text"
    }
}

fn parse_entry(name: &str, raw: &str, start: usize, end: usize) -> Property {
    let mut lines = raw.lines();
    let first = lines.next().unwrap_or("").trim();
    let mut entry = Property {
        name: name.to_owned(),
        kind: "raw",
        value: raw.trim().to_string(),
        editable: false,
        range: start..end,
        empty: false,
        comment: String::new(),
    };
    let i = delimiters(first, '#').next().unwrap_or(first.len());
    let value = first[..i].trim_end();
    entry.comment = first[value.len()..].to_string();
    let mut items = Vec::new();
    let mut simple = true;
    for line in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            simple = false;
            continue;
        }
        let Some(item) = line.strip_prefix("- ").filter(|_| value.is_empty()) else {
            return entry;
        };
        let end = delimiters(item, '#').next().unwrap_or(item.len());
        simple &= end == item.len();
        let Some(text) = scalar(&item[..end]).filter(|v| !v.contains(['\r', '\n'])) else {
            return entry;
        };
        items.push(text);
    }
    if value.starts_with('[') {
        let Some(list) = flow_list(value) else {
            return entry;
        };
        items = list;
    }
    if !items.is_empty() || value.starts_with('[') {
        entry.kind = "list";
        entry.value = items.join("\n");
    } else if let Some(text) = scalar(value) {
        entry.kind = classify(value);
        entry.empty = matches!(value, "" | "null" | "~");
        entry.value = if entry.empty { String::new() } else { text };
    }
    entry.editable = plain_name(name) && simple && entry.kind != "raw";
    entry
}

fn mapping(text: &str) -> Option<(usize, Vec<Property>)> {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = body.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let mut pos = text.len() - body.len() + first.len();
    let mut entries = Vec::new();
    let mut current: Option<(&str, usize, usize)> = None;
    let mut last = pos;
    let mut counts = HashMap::new();
    for line in lines {
        let end = matches!(line.trim_end(), "---" | "...");
        let row = line.trim_end();
        let next = !row.is_empty()
            && !row.starts_with(char::is_whitespace)
            && !row.starts_with('#')
            && !row.starts_with("- ");
        if next || end {
            if let Some((name, start, value)) = current.take() {
                entries.push(parse_entry(name, &text[value..last], start, last));
            }
            if end {
                for entry in &mut entries {
                    entry.editable &= counts.get(&key(&entry.name)) == Some(&1);
                }
                return Some((pos, entries));
            }
            if let Some((name, rest)) = row.split_once(':')
                && (rest.is_empty() || rest.starts_with(char::is_whitespace))
            {
                let name = name.trim_end();
                let label = scalar(name).unwrap_or_else(|| name.to_string());
                *counts.entry(key(&label)).or_insert(0) += 1;
                current = Some((name, pos, pos + row.len() - rest.len()));
            }
        }
        pos += line.len();
        if !row.is_empty() && !row.trim_start().starts_with('#') {
            last = pos
        }
    }
    None
}

pub fn properties(text: &str) -> Vec<Property> {
    mapping(text).map(|(_, fields)| fields).unwrap_or_default()
}

pub fn aliases(fields: &[Property]) -> Vec<String> {
    fields
        .iter()
        .filter(|p| matches!(p.name.as_str(), "aliases" | "alias"))
        .flat_map(|p| p.values())
        .filter(|v| !v.trim().is_empty() && !v.contains(['#', '|', '/', '\\', '\n', '\r']))
        .map(str::to_owned)
        .collect()
}

fn encode(kind: &str, value: &str) -> Result<String> {
    ensure!(
        value.len() <= 65536 && !value.contains('\0'),
        t("Invalid property value.")
    );
    match kind {
        "text" => Ok(serde_json::to_string(value)?),
        "list" => Ok(serde_json::to_string(
            &value
                .lines()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>(),
        )?),
        "number" | "checkbox" | "date" | "datetime"
            if value.trim() == value && classify(value) == kind =>
        {
            Ok(value.to_owned())
        }
        _ => anyhow::bail!(t("Invalid property value.")),
    }
}

pub fn edit(r: &Value) -> Result<Value> {
    let text = field(r, "text")?;
    let name = field(r, "name")?.trim();
    ensure!(plain_name(name), t("Invalid property name."));
    let parsed = mapping(text);
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let start = text.len() - body.len();
    ensure!(
        parsed.is_some() || body.lines().next().is_none_or(|s| s.trim_end() != "---"),
        t("Edit this property in source mode.")
    );
    let original = r["originalName"].as_str();
    let remove = r["remove"].as_bool().unwrap_or(false);
    let old = original.and_then(|n| parsed.as_ref()?.1.iter().find(|p| p.name == n));
    ensure!(
        (original.is_none() && !remove) || old.is_some_and(|p| p.editable),
        t("Edit this property in source mode.")
    );
    let folded = key(name);
    if let Some((_, fields)) = &parsed {
        ensure!(
            !fields
                .iter()
                .any(
                    |p| key(&scalar(&p.name).unwrap_or_else(|| p.name.clone())) == folded
                        && Some(p.name.as_str()) != original
                ),
            t("Property already exists.")
        );
    }
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut output = text.to_string();
    if remove {
        let old = old.unwrap();
        let comment = if old.comment.is_empty() {
            String::new()
        } else {
            format!("{}{eol}", old.comment.trim_start())
        };
        output.replace_range(old.range.clone(), &comment);
    } else {
        let raw = encode(field(r, "kind")?, field(r, "value")?)?;
        let mut line = format!("{name}: {raw}");
        if let Some(p) = old
            && !p.comment.is_empty()
        {
            line.push(' ');
            line.push_str(p.comment.trim_start());
        }
        line.push_str(eol);
        if let Some(p) = old {
            output.replace_range(p.range.clone(), &line);
        } else if let Some((pos, _)) = parsed {
            output.insert_str(pos, &line);
        } else {
            output.insert_str(start, &format!("---{eol}{line}---{eol}"));
        }
    }
    Ok(json!({"text":output}))
}
