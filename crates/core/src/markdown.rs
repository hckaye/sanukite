use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Default)]
pub struct Document {
    pub spans: Vec<Span>,
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
}
#[derive(Serialize)]
pub struct Span {
    pub kind: String,
    pub start: usize,
    pub end: usize,
}
#[derive(Serialize)]
pub struct Heading {
    pub title: String,
    pub level: u8,
    pub start: usize,
}
#[derive(Serialize)]
pub struct Link {
    pub target: String,
    pub start: usize,
    pub end: usize,
    #[serde(skip)]
    pub destination: Option<std::ops::Range<usize>>,
    #[serde(skip)]
    pub wiki: bool,
}

pub fn key(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}
pub fn target_key(value: &str) -> String {
    let s = key(value.split(['#', '|']).next().unwrap_or("").trim());
    s.strip_suffix(".md").unwrap_or(&s).to_owned()
}

// Accept only simple top-level alias fields. Unsupported YAML remains untouched.
pub fn aliases(text: &str) -> Vec<String> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return vec![];
    }
    let mut result = vec![];
    let mut list = false;
    let mut push = |raw: &str| {
        let value = raw.trim();
        let name = if value.starts_with('"') {
            serde_json::from_str::<String>(value).ok()
        } else if value.starts_with('\'') {
            value
                .strip_prefix('\'')
                .and_then(|v| v.strip_suffix('\''))
                .map(|v| v.replace("''", "'"))
        } else {
            (!value.starts_with(['#', '[', '{', '&', '*', '!', '>', '|']))
                .then(|| value.split(" #").next().unwrap().trim().to_owned())
        };
        if let Some(name) = name
            && !name.trim().is_empty()
            && !name.contains(['#', '|', '/', '\\', '\n', '\r'])
        {
            result.push(name)
        }
    };
    for line in lines {
        if matches!(line.trim_end(), "---" | "...") {
            return result;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if list && let Some(item) = line.trim_start().strip_prefix("- ") {
            push(item);
            continue;
        }
        list = false;
        let Some(raw) = line
            .strip_prefix("aliases:")
            .or_else(|| line.strip_prefix("alias:"))
        else {
            continue;
        };
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('#') {
            list = true;
            continue;
        }
        if let Some(items) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let mut quoted = None;
            let mut start = 0;
            for (i, c) in items.char_indices() {
                if quoted == Some(c) {
                    quoted = None
                } else if quoted.is_none() && matches!(c, '\'' | '"') {
                    quoted = Some(c)
                } else if c == ',' && quoted.is_none() {
                    push(&items[start..i]);
                    start = i + 1;
                }
            }
            if quoted.is_none() {
                push(&items[start..]);
            }
        } else {
            push(raw)
        }
    }
    vec![]
}

fn directory(path: &str) -> Vec<&str> {
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    parts
}

// Prefix exact Markdown paths with ./ so root notes remain distinct from short wiki titles.
fn local_target(origin: &str, raw: &str) -> Option<String> {
    let (path, suffix) = raw.split_at(raw.find('#').unwrap_or(raw.len()));
    // URI fragments are percent-encoded, whereas the text in [[...]] is literal.
    let suffix = percent_decode_str(suffix).decode_utf8().ok()?;
    if path.is_empty() {
        return Some(suffix.into_owned());
    }
    if path.contains('?') {
        return None;
    }
    let path = percent_decode_str(path).decode_utf8().ok()?;
    if path.starts_with('/') || path.contains([':', '\\', '\0', '#', '|']) {
        return None;
    }
    let mut parts = directory(origin);
    for part in path.split('/') {
        match part {
            ".." => {
                parts.pop()?;
            }
            "." => (),
            "" => return None,
            _ => parts.push(part),
        }
    }
    Some(format!("./{}{suffix}", parts.join("/")))
}

pub fn relative_url(source: &str, destination: &str) -> String {
    use std::fmt::Write;
    let source = directory(source);
    let destination: Vec<_> = destination.split('/').collect();
    let common = source
        .iter()
        .zip(&destination[..destination.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut url = "../".repeat(source.len() - common);
    for c in destination[common..].join("/").chars() {
        // Leave readable file names intact while protecting Markdown delimiters.
        if c.is_ascii_control() || " %#<>()?\"\\&".contains(c) {
            write!(url, "%{:02X}", c as u32).unwrap();
        } else {
            url.push(c);
        }
    }
    url
}

fn parser(text: &str) -> Parser<'_> {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_WIKILINKS;
    Parser::new_ext(text, opts)
}

// Line numbers are relative to the selection. No context outside it is exposed.
pub fn task_lines(text: &str) -> Vec<usize> {
    if !text.contains('[') {
        return vec![];
    }
    let (mut from, mut line) = (0, 1);
    let mut lines = vec![];
    for (event, range) in parser(text).into_offset_iter() {
        if let Event::TaskListMarker(_) = event {
            line += text[from..range.start]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            from = range.start;
            lines.push(line);
        }
    }
    lines
}

pub fn parse_at(text: &str, origin: Option<&str>) -> Document {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[\s(（])(#[-\p{L}\p{M}0-9_/]+)").unwrap());
    let mut doc = Document::default();
    let mut literal = false;
    for (event, range) in parser(text).into_offset_iter() {
        let start = range.start;
        let end = range.end;
        let raw = &text[range];
        let kind = match event {
            Event::Start(Tag::MetadataBlock(_) | Tag::CodeBlock(_)) => {
                literal = true;
                "code"
            }
            Event::End(TagEnd::CodeBlock | TagEnd::MetadataBlock(_)) => {
                literal = false;
                continue;
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level = level as u8;
                doc.headings.push(Heading {
                    title: raw
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('#')
                        .trim()
                        .to_string(),
                    level,
                    start,
                });
                doc.spans.push(Span {
                    kind: format!("heading{level}"),
                    start,
                    end: start + raw.trim_end_matches(['\r', '\n']).len(),
                });
                continue;
            }
            Event::Start(
                Tag::Link {
                    dest_url,
                    link_type,
                    ..
                }
                | Tag::Image {
                    dest_url,
                    link_type,
                    ..
                },
            ) => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                let url = dest_url.as_ref();
                if !url.contains(':') && !url.starts_with('/') && !url.is_empty() {
                    let target = match origin {
                        Some(path) if !wiki => local_target(path, url),
                        _ => Some(url.to_owned()),
                    };
                    let destination = if wiki {
                        let begin = if raw.starts_with("![[") { 3 } else { 2 };
                        raw.get(begin..).and_then(|s| {
                            s.find(['#', '|', ']'])
                                .map(|n| start + begin..start + begin + n)
                        })
                    } else if link_type == LinkType::Inline {
                        // Only replace a literal inline destination. Never edit reference definitions,
                        // escaped syntax, the link's label or its optional title.
                        raw.find("](").and_then(|p| {
                            let body = raw[p + 2..].trim_start().trim_start_matches('<');
                            let p = start + raw.len() - body.len();
                            let n = url.find('#').unwrap_or(url.len());
                            (n > 0 && body.starts_with(url)).then_some(p..p + n)
                        })
                    } else {
                        None
                    };
                    if let Some(target) = target {
                        doc.links.push(Link {
                            target,
                            start,
                            end,
                            destination,
                            wiki,
                        });
                    }
                }
                "link"
            }
            Event::Start(Tag::Strong) => "strong",
            Event::Start(Tag::Emphasis) => "italic",
            Event::Start(Tag::Strikethrough) => "strike",
            Event::Start(Tag::BlockQuote(_)) => "quote",
            Event::Code(_) => "code",
            Event::TaskListMarker(_) => "task",
            Event::Text(_) if !literal && raw.contains('#') => {
                for capture in TAG.captures_iter(raw) {
                    let tag = capture.get(2).unwrap();
                    doc.spans.push(Span {
                        kind: "tag".to_owned(),
                        start: start + tag.start(),
                        end: start + tag.end(),
                    });
                }
                continue;
            }
            _ => continue,
        };
        doc.spans.push(Span {
            kind: kind.to_string(),
            start,
            end,
        });
    }
    doc
}
