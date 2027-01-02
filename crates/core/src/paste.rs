//! What another program puts on the clipboard as HTML, as Markdown.
//!
//! The reader takes HTML as browsers and word processors write it, so an end tag may be missing
//! and an unknown tag is only its content. Nothing is fetched and nothing runs.
use std::collections::HashMap;

/// A longer text pastes as plain text.
const MAX_INPUT: usize = 8 * 1024 * 1024;
/// What is nested deeper is read as if it were on this level.
const MAX_DEPTH: usize = 120;

enum Node {
    Text(String),
    Tag(Tag),
}
#[derive(Default)]
struct Tag {
    name: String,
    attributes: HashMap<String, String>,
    inside: Vec<Node>,
}
impl Tag {
    fn get(&self, name: &str) -> &str {
        self.attributes.get(name).map_or("", String::as_str)
    }
    /// One property of the style attribute, in small letters.
    fn style(&self, name: &str) -> String {
        self.get("style")
            .split(';')
            .filter_map(|rule| rule.split_once(':'))
            .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim().to_ascii_lowercase())
            .next_back()
            .unwrap_or_default()
    }
    fn is(&self, names: &[&str]) -> bool {
        names.contains(&self.name.as_str())
    }
}

/// The Markdown of a copied part of a page, or nothing when its plain text says as much.
pub fn markdown(html: &str) -> Option<String> {
    if html.len() > MAX_INPUT {
        return None;
    }
    let html = match html.split_once("<!--StartFragment-->") {
        Some((_, rest)) => rest.split("<!--EndFragment-->").next().unwrap_or(rest),
        None => html,
    };
    let mut page = read(html);
    // A spreadsheet puts the mark inside of its table.
    let first = page.iter().find_map(|node| match node {
        Node::Tag(tag) => Some(tag),
        Node::Text(_) => None,
    });
    if first.is_some_and(|tag| tag.is(&["tr", "col", "colgroup", "thead", "tbody"])) {
        page = vec![Node::Tag(Tag {
            name: "table".into(),
            inside: page,
            ..Tag::default()
        })];
    }
    if typed(&page) || !page.iter().any(tells) {
        return None;
    }
    let text = blocks(&page, &Look::default()).join("\n\n");
    (!text.trim().is_empty()).then_some(text)
}

const SKIPPED: &[&str] = &[
    "script",
    "style",
    "head",
    "title",
    "noscript",
    "template",
    "svg",
    "math",
    "iframe",
    "object",
    "button",
    "select",
    "textarea",
    "canvas",
    "audio",
    "video",
    "form-control",
];
const VOID: &[&str] = &[
    "br", "hr", "img", "input", "meta", "link", "col", "wbr", "area", "base", "embed", "source",
];
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "html",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
    "caption",
];

// ---- Reading ----

fn read(html: &str) -> Vec<Node> {
    let mut open = vec![Tag::default()];
    let mut rest = html;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            text(&mut open, rest);
            break;
        };
        text(&mut open, &rest[..at]);
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let first = rest[1..].chars().next().unwrap_or(' ');
        if first == '!' || first == '?' {
            rest = rest.split_once('>').map_or("", |(_, after)| after);
            continue;
        }
        if first == '/' {
            let (tag, after) = rest.split_once('>').unwrap_or((rest, ""));
            close(&mut open, tag[2..].trim().to_ascii_lowercase().as_str());
            rest = after;
            continue;
        }
        if !first.is_ascii_alphabetic() {
            text(&mut open, "<");
            rest = &rest[1..];
            continue;
        }
        let (tag, alone, after) = start(&rest[1..]);
        rest = after;
        if tag.is(SKIPPED) {
            if !alone && !tag.is(VOID) {
                rest = past_end(rest, &tag.name);
            }
            continue;
        }
        imply_ends(&mut open, &tag.name);
        if alone || tag.is(VOID) || open.len() > MAX_DEPTH {
            add(&mut open, Node::Tag(tag));
        } else {
            open.push(tag);
        }
    }
    while open.len() > 1 {
        end(&mut open);
    }
    open.pop().map(|root| root.inside).unwrap_or_default()
}
fn add(open: &mut [Tag], node: Node) {
    if let Some(last) = open.last_mut() {
        last.inside.push(node);
    }
}
fn text(open: &mut [Tag], raw: &str) {
    if !raw.is_empty() {
        add(open, Node::Text(unescape(raw)));
    }
}
fn end(open: &mut Vec<Tag>) {
    if open.len() > 1
        && let Some(tag) = open.pop()
    {
        add(open, Node::Tag(tag));
    }
}
fn close(open: &mut Vec<Tag>, name: &str) {
    if let Some(at) = open
        .iter()
        .rposition(|tag| tag.name == name)
        .filter(|&at| at > 0)
    {
        while open.len() > at {
            end(open);
        }
    }
}
/// An item ends the item before it, and a block ends a paragraph, although no end tag says so.
fn imply_ends(open: &mut Vec<Tag>, name: &str) {
    let (ends, within): (&[&str], &[&str]) = match name {
        "li" => (&["li"], &["ul", "ol"]),
        "td" | "th" => (&["td", "th"], &["tr", "table"]),
        "tr" => (&["tr"], &["table"]),
        "tbody" | "thead" | "tfoot" => (&["tbody", "thead", "tfoot"], &["table"]),
        "dt" | "dd" => (&["dt", "dd"], &["dl"]),
        _ if BLOCKS.contains(&name) => (&["p"], &["td", "th", "li", "blockquote", "div"]),
        _ => return,
    };
    let found = open
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, tag)| !tag.is(within));
    let found = found.filter(|(at, tag)| *at > 0 && tag.is(ends)).last();
    if let Some((at, _)) = found {
        while open.len() > at {
            end(open);
        }
    }
}
/// What follows the end tag of an element whose content is no part of the text.
fn past_end<'a>(rest: &'a str, name: &str) -> &'a str {
    let mut at = 0;
    while let Some(found) = rest[at..].find("</") {
        let tag = at + found + 2;
        let same = rest
            .get(tag..tag + name.len())
            .is_some_and(|word| word.eq_ignore_ascii_case(name));
        if same {
            return rest[tag..].split_once('>').map_or("", |(_, after)| after);
        }
        at = tag;
    }
    ""
}
/// A start tag without its "<", whether it has no content, and what follows it.
fn start(mut rest: &str) -> (Tag, bool, &str) {
    let word = |s: &str| {
        s.find(|c: char| c.is_whitespace() || "/>=".contains(c))
            .unwrap_or(s.len())
    };
    let at = word(rest);
    let mut tag = Tag {
        name: rest[..at].to_ascii_lowercase(),
        ..Tag::default()
    };
    rest = &rest[at..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix('>') {
            return (tag, false, after);
        }
        if let Some(after) = rest.strip_prefix("/>") {
            return (tag, true, after);
        }
        if rest.is_empty() {
            return (tag, false, rest);
        }
        let at = word(rest);
        if at == 0 {
            // A stray sign between two attributes.
            rest = &rest[rest.chars().next().map_or(1, char::len_utf8)..];
            continue;
        }
        let name = rest[..at].to_ascii_lowercase();
        rest = rest[at..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => after[1..].split_once(quote).unwrap_or((after, "")),
                _ => {
                    let at = after
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(after.len());
                    after.split_at(at)
                }
            };
        }
        tag.attributes
            .entry(name)
            .or_insert_with(|| unescape(value));
    }
}
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let sign = rest[1..]
            .find(';')
            .filter(|&end| end <= 32)
            .and_then(|end| Some((named(&rest[1..end + 1])?, end + 2)));
        if let Some((sign, end)) = sign {
            out.push_str(&sign);
            rest = &rest[end..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}
fn named(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code)
            .filter(|c| *c != '\0')
            .map(|c| c.to_string());
    }
    // The Markdown reader knows all names that HTML has.
    let whole = format!("&{name};");
    let mut events = pulldown_cmark::Parser::new(&whole);
    let decoded = events.find_map(|event| match event {
        pulldown_cmark::Event::Text(text) => Some(text.into_string()),
        _ => None,
    })?;
    (decoded != whole && decoded != "&")
        .then_some(decoded)
        .or_else(|| (name == "amp").then(|| "&".into()))
}

// ---- Writing ----

/// What the text around a piece already has.
#[derive(Clone, Default)]
struct Look {
    bold: bool,
    italic: bool,
    struck: bool,
    /// In a link, a heading or a cell nothing may take a line of its own.
    line: bool,
    linked: bool,
    cell: bool,
}

fn bold(tag: &Tag) -> bool {
    let weight = tag.style("font-weight");
    match weight.as_str() {
        "" => tag.is(&["b", "strong"]),
        "bold" | "bolder" => true,
        _ => weight.parse::<u32>().is_ok_and(|n| n >= 600),
    }
}
fn italic(tag: &Tag) -> bool {
    match tag.style("font-style").as_str() {
        "" => tag.is(&["i", "em", "cite", "dfn", "var"]),
        style => style.starts_with("italic") || style.starts_with("oblique"),
    }
}
fn struck(tag: &Tag) -> bool {
    tag.is(&["s", "del", "strike"])
        || tag.style("text-decoration").contains("line-through")
        || tag.style("text-decoration-line").contains("line-through")
}
fn hidden(tag: &Tag) -> bool {
    tag.style("display") == "none"
        || tag.style("mso-list") == "ignore"
        || tag.attributes.contains_key("hidden")
}
/// Letters of one width around anything but code of a page.
fn program(tag: &Tag) -> bool {
    !tag.is(&["pre", "code"]) && {
        let font = tag.style("font-family");
        ["mono", "consolas", "menlo", "courier"]
            .iter()
            .any(|name| font.contains(name))
    }
}
/// What an editor for programs or a terminal copies: colours and bold words, but no page. Its plain
/// text has the spaces. One line of code alone is part of a sentence, too.
fn typed(page: &[Node]) -> bool {
    let whole: Vec<&Tag> = page
        .iter()
        .filter_map(|node| match node {
            Node::Text(text) if text.trim().is_empty() => None,
            // Words beside it make it a page.
            Node::Text(_) => Some(None),
            Node::Tag(tag) if tag.is(SKIPPED) || tag.is(&["meta", "link", "br"]) => None,
            Node::Tag(tag) => Some(Some(tag)),
        })
        .collect::<Option<_>>()
        .unwrap_or_default();
    if let [tag] = whole[..] {
        if tag.is(&["html", "body"]) {
            return typed(&tag.inside);
        }
        if tag.is(&["pre"]) {
            return !words(&tag.inside).trim().contains('\n');
        }
    }
    !whole.is_empty() && whole.iter().all(|tag| program(tag))
}
fn address(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    if !["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return None;
    }
    let mut out = String::new();
    for c in raw.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '|' => out.push_str("%7C"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    Some(out)
}
/// Whether Markdown can say more about it than the plain text does.
fn tells(node: &Node) -> bool {
    let Node::Tag(tag) = node else { return false };
    if hidden(tag) {
        return false;
    }
    let itself = tag.is(&[
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "li",
        "table",
        "pre",
        "code",
        "blockquote",
        "hr",
        "mark",
    ]) || bold(tag)
        || italic(tag)
        || struck(tag)
        || tag.is(&["a"]) && address(tag.get("href")).is_some()
        || tag.is(&["img"]) && address(tag.get("src")).is_some()
        || tag.get("class").starts_with("MsoList");
    let filled = tag.is(&["hr", "img"]) || !words(&tag.inside).trim().is_empty();
    itself && filled || tag.inside.iter().any(tells)
}
/// The text of it alone, with its spaces.
fn words(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Tag(tag) if tag.is(&["br"]) => out.push('\n'),
            Node::Tag(tag) => {
                let block = tag.is(&["div", "p", "li", "tr"]);
                if block && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&words(&tag.inside));
            }
        }
    }
    out
}
fn has_block(tag: &Tag) -> bool {
    tag.inside.iter().any(|node| match node {
        Node::Tag(tag) => tag.is(BLOCKS) || has_block(tag),
        Node::Text(_) => false,
    })
}

fn blocks(nodes: &[Node], look: &Look) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut line = String::new();
    let finish = |line: &mut String, out: &mut Vec<String>| {
        let text = paragraph(line);
        line.clear();
        if !text.is_empty() {
            out.push(text);
        }
    };
    let mut at = 0;
    while at < nodes.len() {
        let node = &nodes[at];
        at += 1;
        let Node::Tag(tag) = node else {
            piece(node, look, &mut line);
            continue;
        };
        if hidden(tag) {
            continue;
        }
        if !tag.is(BLOCKS) && !has_block(tag) {
            piece(node, look, &mut line);
            continue;
        }
        finish(&mut line, &mut out);
        match tag.name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = usize::from(tag.name.as_bytes()[1] - b'0');
                // All of a heading is strong by itself.
                let title = one_line(
                    &tag.inside,
                    &Look {
                        bold: true,
                        line: true,
                        ..look.clone()
                    },
                );
                if !title.is_empty() {
                    out.push(format!("{} {title}", "#".repeat(level)));
                }
            }
            "hr" => out.push("---".into()),
            "pre" => out.push(fenced(tag)),
            "blockquote" => {
                let inside = blocks(&tag.inside, look).join("\n\n");
                if !inside.is_empty() {
                    let lines = inside
                        .lines()
                        .map(|l| format!("> {l}").trim_end().to_owned());
                    out.push(lines.collect::<Vec<_>>().join("\n"));
                }
            }
            "ul" | "ol" => {
                let list = list(tag, look);
                if !list.is_empty() {
                    out.push(list);
                }
            }
            "table" => out.extend(table(tag, look)),
            "p" if tag.get("class").starts_with("MsoList") => {
                // A word processor writes each item as a paragraph with its sign in it.
                let mut items = vec![word_item(tag, look)];
                while let Some((next, skip)) = following_item(&nodes[at..]) {
                    items.push(word_item(next, look));
                    at += skip;
                }
                out.push(items.join("\n"));
            }
            "li" => out.push(list_item(tag, "- ", look)),
            _ => {
                let inner = Look {
                    bold: look.bold,
                    ..look.clone()
                };
                if !tag.is(BLOCKS) && !tag.is(&["a", "span", "font"]) && !has_heading(tag) {
                    // Emphasis around several paragraphs: each has its own.
                    let inner = Look {
                        bold: inner.bold || bold(tag),
                        ..inner
                    };
                    let parts = blocks(&tag.inside, &inner);
                    let mark = if bold(tag) && !look.bold { "**" } else { "" };
                    out.extend(parts.into_iter().map(|part| {
                        if part.contains('\n') || part.starts_with(['#', '-', '>', '|', '`']) {
                            part
                        } else {
                            format!("{mark}{part}{mark}")
                        }
                    }));
                } else {
                    out.extend(blocks(&tag.inside, &inner));
                }
            }
        }
    }
    finish(&mut line, &mut out);
    // Two lists in a row would read as one.
    out
}
fn has_heading(tag: &Tag) -> bool {
    tag.inside.iter().any(|node| match node {
        Node::Tag(tag) => tag.is(&["h1", "h2", "h3", "h4", "h5", "h6"]) || has_heading(tag),
        Node::Text(_) => false,
    })
}
/// The collected pieces as the lines of a paragraph. Spaces at a break are gone, and no line
/// begins like a heading, a list or a quote.
fn paragraph(raw: &str) -> String {
    let lines: Vec<_> = raw.split('\n').map(|line| guarded(line.trim())).collect();
    let text = lines.join("\n");
    text.trim_matches('\n').replace("\n\n\n", "\n\n")
}
fn guarded(line: &str) -> String {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let number = (1..=9).contains(&digits)
        && line[digits..].starts_with(['.', ')'])
        && line[digits + 1..].starts_with(' ');
    if number {
        return format!("{}\\{}", &line[..digits], &line[digits..]);
    }
    let title = line.trim_start_matches('#');
    let heading =
        title.len() < line.len() && title.starts_with(' ') && line.len() - title.len() <= 6;
    let list = ["- ", "+ ", "* "].iter().any(|sign| line.starts_with(sign));
    if heading || list || line.starts_with('>') || line == "---" || line == "===" {
        return format!("\\{line}");
    }
    line.to_owned()
}
fn one_line(nodes: &[Node], look: &Look) -> String {
    let mut out = String::new();
    for node in nodes {
        piece(node, look, &mut out);
    }
    let mut line = String::new();
    for word in out.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    line
}

/// Writes a part of a line. Spaces count as one.
fn piece(node: &Node, look: &Look, out: &mut String) {
    // Paragraphs that have to share a line stay apart.
    let apart = look.line && matches!(node, Node::Tag(tag) if tag.is(BLOCKS));
    if apart && !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
    part(node, look, out);
    if apart && !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}
fn part(node: &Node, look: &Look, out: &mut String) {
    let tag = match node {
        Node::Text(text) => {
            for c in escaped(text, look).chars() {
                let space = matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c' | '\u{a0}');
                if !space {
                    out.push(c);
                } else if !out.is_empty() && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
            }
            return;
        }
        Node::Tag(tag) => tag,
    };
    if hidden(tag) {
        return;
    }
    match tag.name.as_str() {
        "br" => {
            out.push(if look.line { ' ' } else { '\n' });
            return;
        }
        "wbr" | "input" => return,
        "img" => {
            let small = |name| tag.get(name).parse::<u32>().is_ok_and(|size| size <= 2);
            if let Some(source) = address(tag.get("src"))
                && !small("width")
                && !small("height")
            {
                let name = escaped(tag.get("alt"), look).replace('\n', " ");
                out.push_str(&format!("![{}]({source})", name.trim()));
            }
            return;
        }
        "code" | "tt" | "samp" | "kbd" => {
            let text = words(&tag.inside);
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                let text = if look.cell {
                    text.replace('|', "\\|")
                } else {
                    text
                };
                let fence = "`".repeat(longest_run(&text) + 1);
                let edge = if text.starts_with('`') || text.ends_with('`') {
                    " "
                } else {
                    ""
                };
                out.push_str(&format!("{fence}{edge}{text}{edge}{fence}"));
            }
            return;
        }
        "a" if !look.linked => {
            if let Some(target) = address(tag.get("href")) {
                let inner = Look {
                    line: true,
                    linked: true,
                    ..look.clone()
                };
                let name = one_line(&tag.inside, &inner);
                let shown = words(&tag.inside);
                let same =
                    |text: &str| text.trim().trim_end_matches('/') == target.trim_end_matches('/');
                if !name.is_empty() {
                    spaced(out, &shown, |out| {
                        if same(&shown) {
                            out.push_str(&target);
                        } else {
                            out.push_str(&format!("[{name}]({target})"));
                        }
                    });
                }
                return;
            }
        }
        _ => (),
    }
    let mut inner = look.clone();
    let mut mark = String::new();
    if bold(tag) && !look.bold {
        mark.push_str("**");
        inner.bold = true;
    }
    if italic(tag) && !look.italic {
        mark.push('*');
        inner.italic = true;
    }
    if struck(tag) && !look.struck {
        mark.push_str("~~");
        inner.struck = true;
    }
    if tag.is(&["mark"]) {
        mark.push_str("==");
    }
    if mark.is_empty() {
        for node in &tag.inside {
            piece(node, &inner, out);
        }
        return;
    }
    let mut text = String::new();
    for node in &tag.inside {
        piece(node, &inner, &mut text);
    }
    // Each line has its own marks, and no space stands between a mark and a word.
    let back: String = mark.chars().rev().collect();
    let leading = words(&tag.inside).starts_with(char::is_whitespace);
    for (number, line) in text.split('\n').enumerate() {
        if number > 0 {
            out.push('\n');
        }
        let word = line.trim();
        if word.is_empty() {
            if !line.is_empty() && !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            continue;
        }
        let space = line.starts_with(' ') || number == 0 && leading;
        if space && !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
        // "**one****two**" would show its stars.
        if out.ends_with(&back) && !out.ends_with(&format!("\\{back}")) && mark != "*" {
            out.truncate(out.len() - back.len());
            out.push_str(word);
            out.push_str(&back);
        } else {
            out.push_str(&format!("{mark}{word}{back}"));
        }
        if line.ends_with(' ') {
            out.push(' ');
        }
    }
}
/// Keeps the spaces at both ends of a text outside of what is made of it.
fn spaced(out: &mut String, shown: &str, write: impl FnOnce(&mut String)) {
    if shown.starts_with(char::is_whitespace) && !out.is_empty() && !out.ends_with([' ', '\n']) {
        out.push(' ');
    }
    write(out);
    if shown.ends_with(char::is_whitespace) {
        out.push(' ');
    }
}
/// A text that has signs of Markdown in it stays that text.
fn escaped(text: &str, look: &Look) -> String {
    let signs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (at, &c) in signs.iter().enumerate() {
        let before = at.checked_sub(1).map(|n| signs[n]);
        let after = signs.get(at + 1).copied();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let marks = match c {
            '\\' => after.is_some_and(|c| c.is_ascii_punctuation()),
            '*' => !(blank(before) && blank(after)),
            '_' => !(word(before) && word(after)) && !(blank(before) && blank(after)),
            '`' => true,
            '[' => look.linked || after == Some('['),
            ']' => look.linked,
            '<' => after.is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!'),
            '~' | '=' => after == Some(c) && before != Some(c),
            '|' => look.cell,
            _ => false,
        };
        if marks {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
fn longest_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}
fn fenced(tag: &Tag) -> String {
    fn language(tag: &Tag) -> Option<String> {
        let named = tag.get("class").split_whitespace().find_map(|name| {
            ["language-", "lang-", "highlight-source-", "brush:"]
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix))
        });
        let clean = |name: &str| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-#_.".contains(c))
        };
        named
            .or(Some(tag.get("data-lang")).filter(|name| !name.is_empty()))
            .filter(|name| clean(name))
            .map(str::to_owned)
            .or_else(|| {
                tag.inside.iter().find_map(|node| match node {
                    Node::Tag(tag) => language(tag),
                    Node::Text(_) => None,
                })
            })
    }
    let text = words(&tag.inside)
        .replace("\r\n", "\n")
        .replace('\u{a0}', " ");
    let text = text
        .strip_prefix('\n')
        .unwrap_or(&text)
        .trim_end_matches('\n');
    let fence = "`".repeat(longest_run(text).max(2) + 1);
    format!(
        "{fence}{}\n{text}\n{fence}",
        language(tag).unwrap_or_default()
    )
}

fn indented(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("    {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn list(tag: &Tag, look: &Look) -> String {
    let mut number: u64 = tag.get("start").parse().unwrap_or(1);
    let mut items: Vec<String> = vec![];
    for node in &tag.inside {
        let Node::Tag(item) = node else { continue };
        if hidden(item) {
            continue;
        }
        // Some programs put a list directly into a list instead of into its item.
        if item.is(&["ul", "ol"]) {
            let inner = indented(&list(item, look));
            match items.last_mut() {
                Some(last) => *last = format!("{last}\n{inner}"),
                None => items.push(list(item, look)),
            }
            continue;
        }
        let sign = if tag.is(&["ol"]) {
            format!("{number}. ")
        } else {
            "- ".into()
        };
        number += 1;
        items.push(list_item(item, &sign, look));
    }
    items.join("\n")
}
fn checkbox(nodes: &[Node]) -> Option<bool> {
    nodes.iter().find_map(|node| match node {
        Node::Tag(tag)
            if tag.is(&["input"]) && tag.get("type").eq_ignore_ascii_case("checkbox") =>
        {
            Some(tag.attributes.contains_key("checked"))
        }
        Node::Tag(tag) if !tag.is(&["ul", "ol", "li"]) => checkbox(&tag.inside),
        _ => None,
    })
}
fn list_item(tag: &Tag, sign: &str, look: &Look) -> String {
    let ticked = match tag.get("aria-checked") {
        "true" => Some(true),
        "false" => Some(false),
        _ => checkbox(&tag.inside),
    };
    let sign = match ticked {
        Some(true) => format!("{sign}[x] "),
        Some(false) => format!("{sign}[ ] "),
        None => sign.to_owned(),
    };
    let parts = blocks(&tag.inside, look);
    let mut text = String::new();
    for (at, part) in parts.iter().enumerate() {
        if at == 0 {
            let mut lines = part.lines();
            text = format!("{sign}{}", lines.next().unwrap_or(""));
            let rest = lines.collect::<Vec<_>>().join("\n");
            if !rest.is_empty() {
                text = format!("{text}\n{}", indented(&rest));
            }
            continue;
        }
        let digits = part.chars().take_while(char::is_ascii_digit).count();
        let list = part.starts_with("- ") || digits > 0 && part[digits..].starts_with(". ");
        text.push_str(if list { "\n" } else { "\n\n" });
        text.push_str(&indented(part));
    }
    if text.is_empty() {
        sign.trim_end().to_owned()
    } else {
        text
    }
}
/// An item of a word processor: its level is in the style, and its sign is a text of its own.
fn word_item(tag: &Tag, look: &Look) -> String {
    fn sign(nodes: &[Node]) -> Option<String> {
        nodes.iter().find_map(|node| match node {
            Node::Tag(tag) if tag.style("mso-list") == "ignore" => Some(words(&tag.inside)),
            Node::Tag(tag) => sign(&tag.inside),
            Node::Text(_) => None,
        })
    }
    let style = tag.style("mso-list");
    let level = style
        .split_whitespace()
        .find_map(|word| word.strip_prefix("level")?.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 9);
    let shown = sign(&tag.inside).unwrap_or_default();
    let number: String = shown
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let sign = if number.is_empty() {
        "- ".into()
    } else {
        format!("{number}. ")
    };
    let line = one_line(
        &tag.inside,
        &Look {
            line: true,
            ..look.clone()
        },
    );
    format!("{}{sign}{line}", "    ".repeat(level - 1))
}
fn following_item(nodes: &[Node]) -> Option<(&Tag, usize)> {
    for (at, node) in nodes.iter().enumerate() {
        match node {
            Node::Text(text) if text.trim().is_empty() => (),
            Node::Tag(tag) if tag.is(&["p"]) && tag.get("class").starts_with("MsoList") => {
                return Some((tag, at + 1));
            }
            _ => return None,
        }
    }
    None
}

fn rows<'a>(nodes: &'a [Node], found: &mut Vec<&'a Tag>) {
    for node in nodes {
        if let Node::Tag(tag) = node {
            if tag.is(&["tr"]) {
                found.push(tag);
            } else if tag.is(&["thead", "tbody", "tfoot"]) {
                rows(&tag.inside, found);
            }
        }
    }
}
fn table(tag: &Tag, look: &Look) -> Vec<String> {
    let mut all = vec![];
    rows(&tag.inside, &mut all);
    let cells = |row: &'_ Tag| -> usize {
        row.inside
            .iter()
            .filter(|n| matches!(n, Node::Tag(t) if t.is(&["td", "th"])))
            .count()
    };
    let widest = all.iter().map(|row| cells(row)).max().unwrap_or(0);
    let nested = all.iter().any(|row| {
        row.inside.iter().any(|cell| match cell {
            Node::Tag(cell) => has_tag(cell, &["table", "pre", "ul", "ol", "h1", "h2", "h3"]),
            Node::Text(_) => false,
        })
    });
    // A table that only places things on the page.
    if widest < 2 || nested {
        return blocks_of_cells(&tag.inside, look);
    }
    let inner = Look {
        line: true,
        cell: true,
        ..look.clone()
    };
    let mut lines: Vec<Vec<String>> = vec![];
    let mut sides: Vec<&str> = vec![];
    for row in all {
        let mut line = vec![];
        for node in &row.inside {
            let Node::Tag(cell) = node else { continue };
            if !cell.is(&["td", "th"]) || hidden(cell) {
                continue;
            }
            let look = Look {
                bold: inner.bold || cell.is(&["th"]),
                ..inner.clone()
            };
            let side = match (cell.style("text-align"), cell.get("align")) {
                (style, _) if style == "right" => "--:",
                (style, _) if style == "center" => ":-:",
                (style, side) if style.is_empty() && side.eq_ignore_ascii_case("right") => "--:",
                (style, side) if style.is_empty() && side.eq_ignore_ascii_case("center") => ":-:",
                _ => "---",
            };
            if line.len() == sides.len() {
                sides.push(side);
            } else if lines.len() == 1 {
                // The first row below the titles says how the numbers stand.
                sides[line.len()] = side;
            }
            line.push(one_line(&cell.inside, &look));
            let wide = cell.get("colspan").parse::<usize>().unwrap_or(1).min(64);
            for _ in 1..wide {
                if line.len() == sides.len() {
                    sides.push("---");
                }
                line.push(String::new());
            }
        }
        if line.iter().any(|cell| !cell.is_empty()) {
            lines.push(line);
        }
    }
    let width = sides.len();
    let mut out = vec![];
    for (at, mut line) in lines.into_iter().enumerate() {
        line.resize(width, String::new());
        out.push(format!("| {} |", line.join(" | ")));
        if at == 0 {
            out.push(format!("| {} |", sides.join(" | ")));
        }
    }
    if out.is_empty() {
        vec![]
    } else {
        vec![out.join("\n")]
    }
}
fn has_tag(tag: &Tag, names: &[&str]) -> bool {
    tag.inside.iter().any(|node| match node {
        Node::Tag(tag) => tag.is(names) || has_tag(tag, names),
        Node::Text(_) => false,
    })
}
fn blocks_of_cells(nodes: &[Node], look: &Look) -> Vec<String> {
    nodes
        .iter()
        .flat_map(|node| match node {
            Node::Tag(tag) if tag.is(&["thead", "tbody", "tfoot", "tr"]) => {
                blocks_of_cells(&tag.inside, look)
            }
            Node::Tag(tag) => blocks(&tag.inside, look),
            Node::Text(_) => vec![],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::markdown;

    fn is(html: &str, text: &str) {
        assert_eq!(markdown(html).as_deref(), Some(text), "{html}");
    }

    #[test]
    fn a_page_keeps_its_headings_links_and_lists() {
        is(
            "<meta charset='utf-8'><h2>潮の<b>満ち引き</b></h2><p>詳しくは<a href=\"https://example.com/a b\">気象庁</a>で、\n  <strong>毎日 </strong>見る。</p>\
             <ul><li>満潮</li><li>干潮<ol start=3><li>朝<li>夜</ol></li></ul><hr><blockquote><p>一<br>二</p><p>三</p></blockquote>",
            "## 潮の満ち引き\n\n詳しくは[気象庁](https://example.com/a%20b)で、 **毎日** 見る。\n\n- 満潮\n- 干潮\n    3. 朝\n    4. 夜\n\n---\n\n> 一\n> 二\n>\n> 三",
        );
    }
    #[test]
    fn plain_text_stays_plain() {
        assert_eq!(markdown("<p>ただの<span>文</span></p><div>次</div>"), None);
        // An editor for programs copies colours, not a page.
        assert_eq!(
            markdown(
                "<div style=\"font-family: Consolas, 'Courier New', monospace;white-space: pre;\"><div><b>let</b> x = 1;</div></div>"
            ),
            None
        );
        // A word processor wraps everything in this.
        assert_eq!(
            markdown("<b style=\"font-weight:normal\"><p>文</p></b>"),
            None
        );
        // A terminal says nothing about its spaces, and its prompt is bold.
        assert_eq!(
            markdown(
                "<span style=\"font-family:monospace\"><span style=\"font-weight:bold\">me@pc</span><span>:~$ ls   -l</span><br></span>"
            ),
            None
        );
        // One name out of a program.
        assert_eq!(
            markdown(
                "<html><head><meta charset=\"utf-8\"></head><body><pre style=\"font-family:'JetBrains Mono',monospace\">count</pre></body></html>"
            ),
            None
        );
        assert_eq!(markdown("<a href=\"javascript:alert(1)\">押す</a>"), None);
        assert_eq!(markdown("<b> </b>"), None);
    }
    #[test]
    fn code_keeps_its_lines_and_language() {
        is(
            "<pre><code class=\"hljs language-rust\">fn a() {\n    <span>b</span>(&quot;&lt;&quot;);\n}\n</code></pre><p>と <code>a`b</code></p>",
            "```rust\nfn a() {\n    b(\"<\");\n}\n```\n\nと ``a`b``",
        );
    }
    #[test]
    fn a_browser_writes_the_style_of_code() {
        is(
            "<pre style=\"font-family: monospace; white-space: pre;\"><code style=\"font-family: monospace; white-space: pre;\">a\nb</code></pre>",
            "```\na\nb\n```",
        );
        is(
            "<span>の</span><code style=\"font-family: ui-monospace; white-space: break-spaces;\">ls</code>",
            "の`ls`",
        );
    }
    #[test]
    fn a_table_becomes_a_table() {
        is(
            "<table><thead><tr><th>場所</th><th>高さ</th></tr></thead><tbody><tr><td>浜|北</td><td style='text-align: right'><b>1.2</b></td></tr><tr><td>岩<br>場<td>3</table>",
            "| 場所 | 高さ |\n| --- | --: |\n| 浜\\|北 | **1.2** |\n| 岩 場 | 3 |",
        );
        // A spreadsheet copies its cells without the table around them.
        is(
            "<html><body><table><!--StartFragment--><col width=72><tr height=24><td><b>品名</b></td><td><b>個数</b></td></tr><tr><td>塩</td><td align=right>3</td></tr><!--EndFragment--></table></body></html>",
            "| **品名** | **個数** |\n| --- | --: |\n| 塩 | 3 |",
        );
        is(
            "<table><tr><th>一<th>二</tr><tr><td><p>三</p><p>四</p></td><td><div>x</div><div>y</div></td></tr></table>",
            "| 一 | 二 |\n| --- | --- |\n| 三 四 | x y |",
        );
        // One that only places things is no table.
        is(
            "<table><tr><td><h1>題</h1><p>文</p></td></tr></table>",
            "# 題\n\n文",
        );
    }
    #[test]
    fn tasks_pictures_and_marks() {
        is(
            "<ul><li><input type=checkbox checked> 済み</li><li><p><input type=\"checkbox\">まだ</p></li></ul><p><img src=\"https://e.com/a.png\" alt=\"海\"><img src=\"data:x\"><img src=\"https://e.com/t.gif\" width=1></p><p><em><strong>強い</strong></em>と<del>消した</del>と<mark>印</mark></p>",
            "- [x] 済み\n- [ ] まだ\n\n![海](https://e.com/a.png)\n\n***強い***と~~消した~~と==印==",
        );
    }
    #[test]
    fn signs_in_the_text_stay_signs() {
        is(
            "<p>2 * 3 と *a* と snake_case と _b_</p><p><b>x</b></p><p>1. 一</p><p># 題</p><p>&lt;b&gt; &amp; &copy; &#x3042;&nbsp;い</p>",
            "2 * 3 と \\*a\\* と snake_case と \\_b\\_\n\n**x**\n\n1\\. 一\n\n\\# 題\n\n\\<b> & © あ い",
        );
    }
    #[test]
    fn a_word_processor_writes_lists_as_paragraphs() {
        is(
            "<html><head><style>p{}</style></head><body><!--StartFragment--><p class=MsoListParagraphCxSpFirst style='mso-list:l0 level1 lfo1'><![if !supportLists]><span style='mso-list:Ignore'>·<span>&nbsp; </span></span><![endif]>一</p>\n<p class=MsoListParagraphCxSpLast style='mso-list:l0 level2 lfo1'><span style='mso-list:Ignore'>1.</span>二</p><!--EndFragment--></body></html>",
            "- 一\n    1. 二",
        );
    }
    #[test]
    fn broken_input_ends() {
        for html in [
            "<",
            "<a",
            "<a href=\"x",
            "</",
            "<b>x",
            "&",
            "&#99999999999;<i>a",
            "<p><p><ul><b>",
        ] {
            let _ = markdown(html);
        }
        let deep = "<h1>y</h1>".to_owned() + &"<div>".repeat(50_000) + "x";
        assert_eq!(markdown(&deep).as_deref(), Some("# y\n\nx"));
        is("<a href=https://e.com/>https://e.com</a>", "https://e.com/");
        is(
            "<p><a href='https://e.com'><b>一</b> [1]</a></p>",
            "[**一** \\[1\\]](https://e.com)",
        );
        is("<b>一</b><b>二</b>", "**一二**");
    }
}
