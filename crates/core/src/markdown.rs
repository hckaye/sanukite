use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Serialize;
use std::{ops::Range, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Default)]
pub struct Document {
    pub spans: Vec<Span>,
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
    /// Addresses that the browser or the mail program opens, in document order.
    pub web: Vec<Web>,
    /// Delimiters and indentation that a reading view leaves out, in document order.
    pub hidden: Vec<Range<usize>>,
    pub tables: Vec<Table>,
    /// Formulas outside of tables, in document order.
    pub math: Vec<Formula>,
    /// What a reading view leaves out for `%%comments%%`, in document order.
    pub comments: Vec<Range<usize>>,
    /// The bodies of the callouts that can be folded, in document order.
    pub folds: Vec<Fold>,
    /// Pictures, files and notes that stand in the text, in document order.
    pub embeds: Vec<Embed>,
    /// Names of characters, such as `&amp;`, outside of code and tables, in document order.
    pub entities: Vec<Entity>,
}
#[derive(Serialize)]
pub struct Entity {
    pub start: usize,
    pub end: usize,
    /// The characters that a reading view shows instead.
    pub text: String,
}
#[derive(Serialize)]
pub struct Embed {
    pub start: usize,
    pub end: usize,
    /// What to show where the thing itself cannot be shown: its description or the name of its file.
    pub name: Range<usize>,
}
/// Whole lines, from the one after the title on.
#[derive(Serialize)]
pub struct Fold {
    pub start: usize,
    pub end: usize,
    /// Whether it is folded until someone opens it.
    pub closed: bool,
}
#[derive(Serialize)]
pub struct Formula {
    pub start: usize,
    pub end: usize,
    /// Between two dollar signs on each side.
    pub display: bool,
    /// Whether nothing else stands on its lines, so that a reading view can centre it.
    pub alone: bool,
    /// The level of the heading around it, or 0.
    pub heading: u8,
    pub tex: String,
}
#[derive(Serialize)]
pub struct Web {
    pub address: String,
    pub start: usize,
    pub end: usize,
}
#[derive(Serialize)]
pub struct Table {
    pub start: usize,
    pub end: usize,
    /// One entry for each column: `left`, `center` or `right`.
    pub align: Vec<&'static str>,
    /// The first row is the heading.
    pub rows: Vec<Vec<Cell>>,
}
#[derive(Serialize)]
pub struct Cell {
    /// The content without Markdown delimiters.
    pub text: String,
    pub start: usize,
    pub end: usize,
    /// Destination of the first link in the cell.
    pub target: Option<String>,
    /// The text in pieces where some of it has a look or a link of its own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
}
#[derive(Serialize, Clone, Default)]
pub struct Piece {
    pub text: String,
    /// `strong`, `italic`, `code`, `strike`, `mark` or `underline`.
    pub look: Vec<&'static str>,
    /// The note or the file that the piece leads to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The address that the browser opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
    #[serde(skip)]
    pub(crate) link: Option<usize>,
}
#[derive(Serialize)]
pub struct Span {
    pub kind: String,
    pub start: usize,
    pub end: usize,
}
#[derive(Serialize)]
pub struct Heading {
    /// As it is written, for a link to it.
    pub title: String,
    /// Without Markdown, for a list of the headings.
    pub plain: String,
    pub level: u8,
    pub start: usize,
}
#[derive(Serialize)]
pub struct Link {
    pub target: String,
    pub start: usize,
    pub end: usize,
    #[serde(skip)]
    pub destination: Option<Range<usize>>,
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

mod code;
mod comments;
pub(crate) mod emphasis;
mod layout;
pub mod metadata;
mod references;
pub(crate) use references::{excerpt, found, linked, mention};

pub fn aliases(text: &str) -> Vec<String> {
    metadata::aliases(&metadata::properties(text))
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
    Parser::new_ext(text, options())
}
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_WIKILINKS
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

pub(crate) fn tag_prefix(value: &str) -> Option<&str> {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[-\p{L}\p{M}\p{Nd}\p{So}\p{Sk}\x{200d}_/]+").unwrap());
    let tag = TAG.find(value)?.as_str().trim_end_matches('/');
    (tag.len() <= 512
        && !tag.starts_with('/')
        && !tag.contains("//")
        && tag.chars().any(|c| !c.is_numeric())
        && tag.split('/').count() <= 32)
        .then_some(tag)
}

/// Styles, headings and links.
pub fn parse_at(text: &str, origin: Option<&str>) -> Document {
    parse(text, origin, None)
}

/// The same, with the tables and the source that a reading view leaves out.
pub fn layout_at(text: &str, origin: Option<&str>) -> Document {
    parse(text, origin, Some(layout::Layout::new(text)))
}

fn parse(text: &str, origin: Option<&str>, mut layout: Option<layout::Layout<'_>>) -> Document {
    let mut doc = Document::default();
    let mut literal = false;
    // The end of the last link. An address inside one is not a second link.
    let mut linked = 0;
    let mut heading: Option<String> = None;
    let mut options = options();
    // The index keeps every link and tag. Only a reading view turns a formula into a picture.
    options.set(Options::ENABLE_MATH, layout.is_some());
    let read = emphasis::readable(text);
    for event in Parser::new_ext(&read, options).into_offset_iter() {
        let (event, range) = emphasis::original(text, &read, event);
        if let Some(layout) = &mut layout {
            layout.event(&event, &range);
        }
        if let Some(heading) = &mut heading {
            match &event {
                Event::Text(words) | Event::Code(words) | Event::InlineMath(words) => {
                    heading.push_str(words);
                }
                Event::SoftBreak | Event::HardBreak => heading.push(' '),
                Event::End(TagEnd::Heading(_)) => {
                    if let Some(last) = doc.headings.last_mut() {
                        last.plain = heading.replace("==", "").trim().to_owned();
                    }
                }
                _ => {}
            }
        }
        if matches!(event, Event::Start(Tag::Heading { .. })) {
            heading = Some(String::new());
        } else if matches!(event, Event::End(TagEnd::Heading(_))) {
            heading = None;
        }
        let start = range.start;
        let end = range.end;
        let raw = &text[range];
        let kind = match event {
            Event::Start(ref block @ (Tag::MetadataBlock(_) | Tag::CodeBlock(_))) => {
                literal = true;
                if matches!(block, Tag::MetadataBlock(_)) {
                    property_links(raw, start, &mut doc);
                }
                "code"
            }
            Event::End(TagEnd::CodeBlock | TagEnd::MetadataBlock(_)) => {
                literal = false;
                continue;
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level = level as u8;
                doc.headings.push(Heading {
                    title: heading_title(raw).to_owned(),
                    plain: String::new(),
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
                // In a table the bar before the other name of a note is written as "\\|".
                let escaped = wiki && dest_url.ends_with('\\') && raw.contains("\\|");
                let url = &dest_url[..dest_url.len() - usize::from(escaped)];
                if raw.starts_with('!') && layout.is_some() {
                    let name = embed_name(raw);
                    doc.embeds.push(Embed {
                        start,
                        end,
                        name: start + name.start..start + name.end,
                    });
                }
                linked = end;
                if !wiki && let Some(address) = web_address(url) {
                    doc.web.push(Web {
                        address,
                        start,
                        end,
                    });
                }
                if !url.contains(':') && !url.starts_with('/') && !url.is_empty() {
                    let target = match origin {
                        Some(path) if !wiki => local_target(path, url),
                        _ => Some(url.to_owned()),
                    };
                    let destination = if wiki {
                        let begin = if raw.starts_with("![[") { 3 } else { 2 };
                        raw.get(begin..).and_then(|s| {
                            s.find(['#', '|', ']'])
                                .map(|n| start + begin..start + begin + n - usize::from(escaped))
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
            Event::Text(_) if !literal && (raw.contains('#') || raw.contains("://")) => {
                // The same splits an address, so that is read from the source too.
                for (offset, _) in raw.match_indices("http") {
                    let at = start + offset;
                    let inside = text[..at]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || "/_-.".contains(c));
                    if at < linked || inside {
                        continue;
                    }
                    let Some(address) = web_address(bare_address(&text[at..])) else {
                        continue;
                    };
                    linked = at + address.len();
                    doc.spans.push(Span {
                        kind: "link".to_owned(),
                        start: at,
                        end: linked,
                    });
                    doc.web.push(Web {
                        address,
                        start: at,
                        end: linked,
                    });
                }
                // Markdown can split underscores into adjacent text events. Recognize
                // the opening hash in prose, then read the whole tag from the source.
                for (offset, _) in raw.match_indices('#') {
                    let at = start + offset;
                    if !begins_tag(&text[..at]) {
                        continue;
                    }
                    let Some(tag) = tag_prefix(&text[at + 1..]) else {
                        continue;
                    };
                    doc.spans.push(Span {
                        kind: "tag".to_owned(),
                        start: at,
                        end: at + 1 + tag.len(),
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
    if let Some(layout) = layout {
        layout.finish(&mut doc);
    }
    doc
}

/// Links to notes and addresses in the properties, as `up: "[[Plan]]"`.
fn property_links(raw: &str, start: usize, doc: &mut Document) {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\[\[([^\[\]\r\n|]+)(?:\|[^\[\]\r\n]*)?\]\]|https?://[^\s"',\]]+"#).unwrap()
    });
    for found in LINK.captures_iter(raw) {
        let Some(whole) = found.get(0) else { continue };
        let line = raw[..whole.start()].rfind('\n').map_or(0, |n| n + 1);
        if raw[line..].trim_start().starts_with('#') {
            continue;
        }
        let (from, to) = (start + whole.start(), start + whole.end());
        doc.spans.push(Span {
            kind: "link".to_owned(),
            start: from,
            end: to,
        });
        let Some(target) = found.get(1) else {
            if let Some(address) = web_address(whole.as_str()) {
                doc.web.push(Web {
                    address,
                    start: from,
                    end: to,
                });
            }
            continue;
        };
        let name = target.as_str().find('#').unwrap_or(target.len());
        doc.links.push(Link {
            target: target.as_str().trim().to_owned(),
            start: from,
            end: to,
            destination: (name > 0)
                .then_some(start + target.start()..start + target.start() + name),
            wiki: true,
        });
    }
}

/// Whether a hash behind this text can begin a tag.
pub(crate) fn begins_tag(before: &str) -> bool {
    before
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || "(（「『【、，>*~".contains(c))
}

fn picture_size(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text.bytes().all(|b| b.is_ascii_digit() || b == b'x')
}

/// What stands for a picture, a file or a note that cannot be shown.
fn embed_name(raw: &str) -> Range<usize> {
    // The size of a picture is no name of it.
    let size = picture_size;
    let file = |from: usize, to: usize| {
        let path = &raw[from..to];
        let path = path[..path
            .find(['#', '?'])
            .filter(|at| *at > 0)
            .unwrap_or(path.len())]
            .trim_end_matches(['/', '\\']);
        let name = path.rfind('/').map_or(0, |at| at + 1);
        from + name..from + path.len()
    };
    let text = |from: usize, to: usize| {
        let mut to = to;
        while let Some(bar) = raw[from..to].rfind('|') {
            if !size(raw[from + bar + 1..to].trim()) {
                break;
            }
            to = from + bar;
        }
        (!raw[from..to].trim().is_empty()).then_some(from..to)
    };
    let found = if let Some(inner) = raw.strip_prefix("![[").and_then(|s| s.strip_suffix("]]")) {
        let end = 3 + inner.len();
        match inner.find('|') {
            Some(bar) => text(3 + bar + 1, end)
                .filter(|name| !size(raw[name.clone()].trim()))
                .unwrap_or_else(|| file(3, 3 + bar)),
            None => file(3, end),
        }
    } else if let Some(at) = raw.rfind("](") {
        text(2, at)
            .filter(|name| !size(raw[name.clone()].trim()))
            .unwrap_or_else(|| {
                let rest = &raw[at + 2..];
                let end = rest.find([' ', ')']).unwrap_or(rest.len());
                file(at + 2, at + 2 + end)
            })
    } else {
        0..raw.len()
    };
    if raw.get(found.clone()).is_some_and(|name| !name.is_empty()) {
        found
    } else {
        0..raw.len()
    }
}

/// What the browser or the mail program may get. No other scheme leaves the note.
pub fn web_address(value: &str) -> Option<String> {
    let rest = ["https://", "http://", "mailto:"]
        .iter()
        .find_map(|scheme| {
            let head = value.get(..scheme.len())?;
            head.eq_ignore_ascii_case(scheme)
                .then(|| &value[scheme.len()..])
        })?;
    (value.len() <= 2048
        && rest.starts_with(|c: char| c.is_alphanumeric() || c == '[')
        && !value.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then(|| value.to_owned())
}

/// The address at the start of a text that has no other mark of a link. The punctuation of the
/// sentence around it stays outside.
fn bare_address(text: &str) -> &str {
    let end = text
        .find(|c: char| c.is_whitespace() || "<>\"`|「」『』（）【】、。，！？".contains(c))
        .unwrap_or(text.len());
    let mut address = &text[..end];
    loop {
        let open = |a: char, b: char| {
            address.matches(b).count() > address.matches(a).count() && address.ends_with(b)
        };
        let shorter = address.trim_end_matches(|c| ".,;:!?'*_~".contains(c));
        if shorter.len() < address.len() {
            address = shorter;
        } else if open('(', ')') || open('[', ']') {
            address = &address[..address.len() - 1];
        } else {
            return address;
        }
    }
}

fn heading_title(raw: &str) -> &str {
    raw.lines()
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('#')
        .trim()
}
