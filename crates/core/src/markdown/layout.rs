//! What a reading view needs beyond the styles of the text: the delimiters it leaves out,
//! the markers of lists, rules, footnotes and the cells of tables.
use super::{Cell, Document, Formula, Span, Table, code::Block};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Tag, TagEnd};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

/// Where the paragraph ends that a text begins with.
pub(super) fn blank(text: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if at > 0 && line.trim_matches([' ', '\t', '>', '\r', '\n']).is_empty() {
            return Some(at);
        }
        at += line.len();
    }
    None
}

/// An open element whose delimiters surround its content.
struct Frame {
    range: Range<usize>,
    content: Option<Range<usize>>,
    heading: bool,
    visible: bool,
}

pub(super) struct Layout<'a> {
    text: &'a str,
    spans: Vec<Span>,
    hidden: Vec<Range<usize>>,
    tables: Vec<Table>,
    frames: Vec<Frame>,
    numbered: Vec<bool>,
    quotes: usize,
    // The last line whose indentation was looked at.
    line: Option<usize>,
    code: Option<Block>,
    math: Vec<Formula>,
    level: u8,
    coloured: usize,
    // What the text of a cell is inside of now.
    look: Vec<&'static str>,
    link: Option<usize>,
    // The file of a picture that had no words yet.
    picture: Option<String>,
    // Where the words between two pairs of equals signs begin.
    mark: Option<usize>,
    properties: bool,
    // The end of the last piece of text, to tell the sign of an escape from a backslash.
    prose: usize,
    // Tags like `<b>` that wait for their end: the name, the look and where the tag stands.
    html: Vec<(&'static str, &'static str, Range<usize>)>,
    folds: Vec<super::Fold>,
    entities: Vec<super::Entity>,
}

impl<'a> Layout<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            spans: vec![],
            hidden: vec![],
            tables: vec![],
            frames: vec![],
            numbered: vec![],
            quotes: 0,
            line: None,
            code: None,
            math: vec![],
            level: 0,
            coloured: 0,
            look: vec![],
            link: None,
            picture: None,
            mark: None,
            properties: false,
            prose: 0,
            html: vec![],
            folds: vec![],
            entities: vec![],
        }
    }

    fn span(&mut self, kind: impl Into<String>, start: usize, end: usize) {
        if start < end {
            self.spans.push(Span {
                kind: kind.into(),
                start,
                end,
            });
        }
    }

    fn hide(&mut self, start: usize, end: usize) {
        if start < end {
            self.hidden.push(start..end);
        }
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |n| n + 1)
    }

    fn trimmed_end(&self, range: &Range<usize>) -> usize {
        range.start + self.text[range.clone()].trim_end().len()
    }

    // The spaces that place a line below its list item. Quote marks are found line by line.
    // Returns the start of a line that was not looked at before.
    fn indentation(&mut self, at: usize) -> Option<usize> {
        if self.numbered.is_empty() && self.quotes == 0 {
            return None;
        }
        let line = self.line_start(at);
        if self.line.replace(line) == Some(line)
            || !self.text[line..at].bytes().all(|b| b" \t>".contains(&b))
        {
            return None;
        }
        self.hide(line, at);
        Some(line)
    }

    // Every line of the outermost quote loses its marks, also a line without text.
    fn quote(&mut self, range: &Range<usize>) {
        let start = self.line_start(range.start);
        let mut at = start;
        for line in self.text[start..range.end].split_inclusive('\n') {
            let marks = line
                .bytes()
                .take_while(|b| b" \t>".contains(b))
                .collect::<Vec<_>>();
            if let Some(last) = marks.iter().rposition(|b| *b == b'>') {
                let space = usize::from(marks.get(last + 1) == Some(&b' '));
                self.hide(at, at + last + 1 + space);
            }
            at += line.len();
        }
    }

    // `> [!note] Title` colours its quote. Without a title the name of its kind is the title.
    fn callout(&mut self, range: &Range<usize>) {
        static MARK: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^[ \t>]*(\[!)([A-Za-z][\w-]*)(\][+-]?)[ \t]*([^\r\n]*)").unwrap()
        });
        let raw = &self.text[range.clone()];
        let Some(found) = MARK.captures(raw) else {
            return;
        };
        let place = |n: usize| {
            found.get(n).map_or(0..0, |part| {
                range.start + part.start()..range.start + part.end()
            })
        };
        let (open, name, close) = (place(1), place(2), place(3));
        let mut title = place(4);
        title.end = title.start + self.text[title.clone()].trim_end().len();
        let tone = match self.text[name.clone()].to_lowercase().as_str() {
            "abstract" | "summary" | "tldr" | "tip" | "hint" | "important" => "teal",
            "success" | "check" | "done" => "green",
            "question" | "help" | "faq" | "warning" | "caution" | "attention" => "orange",
            "failure" | "fail" | "missing" | "danger" | "error" | "bug" => "red",
            "example" => "purple",
            "quote" | "cite" => "gray",
            // note, info, todo and any name of the person's own.
            _ => "blue",
        };
        // The marks of quotes around it belong to its first line.
        let before = self.text[..range.start].trim_end_matches([' ', '\t', '>']);
        self.span(
            format!("callout-{tone}"),
            before.len(),
            self.trimmed_end(range),
        );
        let end = self.trimmed_end(range);
        let next = |at: usize| self.text[at..].find('\n').map(|n| at + n + 1);
        if let Some(sign) = self.text[close.clone()].strip_prefix(']')
            && !sign.is_empty()
            && let Some(start) = next(title.end).filter(|start| *start < end)
        {
            let closed = sign == "-";
            let end = next(end).unwrap_or(self.text.len());
            self.folds.push(super::Fold { start, end, closed });
        }
        if title.is_empty() {
            // The name of the kind begins with a capital letter where a client can show it so.
            self.span("titlecase", name.start, name.end);
            self.hide(open.start, open.end);
            self.hide(close.start, close.end);
            title = name;
        } else {
            self.hide(open.start, title.start);
        }
        self.span("callout-title", title.start, title.end);
    }

    fn item(&mut self, start: usize, end: usize) {
        // An item deeper than it has to be starts with the spaces that are too many.
        let start = end - self.text[start..end].trim_start().len();
        let line = self.indentation(start).unwrap_or(start);
        let depth = self.numbered.len().min(6);
        self.span(format!("item{depth}"), line, end);
        let marker = self.text[start..end]
            .find(char::is_whitespace)
            .unwrap_or(end - start);
        let kind = if self.numbered.last() == Some(&true) {
            "number"
        } else {
            "bullet"
        };
        self.span(kind, start, start + marker);
    }

    // The fences of a code block or of the properties at the top of a note.
    fn fences(&mut self, range: &Range<usize>) {
        let end = self.trimmed_end(range);
        let raw = &self.text[range.start..end];
        let Some(first) = raw.find('\n') else {
            self.hide(range.start, end);
            return;
        };
        self.hide(range.start, range.start + first);
        let last = raw.rfind('\n').unwrap_or(first) + 1;
        let closing = raw[last..].trim_start_matches([' ', '\t', '>']);
        if closing.len() >= 3 && closing.bytes().all(|b| b"`~-.".contains(&b)) {
            self.hide(range.start + last, end);
        }
    }

    // The signs of YAML around the value of a property: quotes, the brackets of a list and those
    // of a link. The dash of an item is its bullet.
    fn value(&mut self, line: &str, at: usize, from: usize) {
        let text = &line[from..];
        let mut start = from + text.len() - text.trim_start().len();
        let end = from + text.trim_end().len();
        if start >= end {
            return;
        }
        if from == 0 {
            if !line[start..end].starts_with("- ") {
                return;
            }
            self.span("bullet", at + start, at + start + 1);
            start += 2;
        }
        let inner = &line[start..end];
        if inner.starts_with('[') && !inner.starts_with("[[") && inner.ends_with(']') {
            self.hide(at + start, at + start + 1);
            self.hide(at + end - 1, at + end);
        }
        let mut open: Option<(usize, char)> = None;
        let mut before = ' ';
        for (n, c) in inner.char_indices() {
            let place = at + start + n;
            match open {
                Some((from, quote)) if c == quote && before != '\\' => {
                    let rest = inner[n + 1..].trim_start();
                    if rest.is_empty() || rest.starts_with([',', ']', '#']) {
                        self.hide(from, from + 1);
                        self.hide(place, place + 1);
                    }
                    open = None;
                }
                None if matches!(c, '"' | '\'') && matches!(before, ' ' | '[' | ',') => {
                    open = Some((place, c));
                }
                _ => {}
            }
            before = c;
        }
        let mut from = 0;
        while let Some(link) = inner[from..].find("[[").map(|n| from + n) {
            let Some(close) = inner[link..].find("]]").map(|n| link + n) else {
                break;
            };
            let name = inner[link..close].find('|').map_or(2, |bar| bar + 1);
            self.hide(at + start + link, at + start + link + name);
            self.hide(at + start + close, at + start + close + 2);
            from = close + 2;
        }
    }

    fn open(&mut self, tag: &Tag<'_>, range: &Range<usize>) {
        match tag {
            Tag::List(first) => self.numbered.push(first.is_some()),
            Tag::Item => self.item(range.start, self.trimmed_end(range)),
            Tag::BlockQuote(_) => {
                if self.quotes == 0 {
                    self.quote(range);
                }
                self.callout(range);
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.span("block", range.start, self.trimmed_end(range));
                if let CodeBlockKind::Fenced(info) = kind {
                    // The spaces in front of the first fence go with it.
                    self.indentation(range.start);
                    self.fences(range);
                    self.code = Some(Block::new(info));
                }
            }
            Tag::MetadataBlock(_) => {
                self.span("block", range.start, self.trimmed_end(range));
                self.span("properties", range.start, self.trimmed_end(range));
                self.fences(range);
                let mut at = range.start;
                for line in self.text[range.clone()].split_inclusive('\n') {
                    let name = line.find(':').unwrap_or(0);
                    let named = !line.starts_with([' ', '\t', '-', '#']) && name > 0;
                    if named {
                        self.span("property", at, at + name);
                    }
                    if !line.trim_start().starts_with('#') {
                        self.value(line, at, if named { name + 1 } else { 0 });
                    }
                    at += line.len();
                }
            }
            Tag::FootnoteDefinition(name) => {
                let end = range.start + name.len() + "[^]:".len();
                if self.text.get(range.start..end).is_some() {
                    self.span("footnote", range.start, end);
                    self.hide(range.start, range.start + 2);
                    self.hide(end - 2, end);
                }
            }
            Tag::Table(align) => self.tables.push(Table {
                start: range.start,
                end: self.trimmed_end(range),
                align: align
                    .iter()
                    .map(|a| match a {
                        Alignment::Center => "center",
                        Alignment::Right => "right",
                        Alignment::None | Alignment::Left => "left",
                    })
                    .collect(),
                rows: vec![],
            }),
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = self.tables.last_mut() {
                    table.rows.push(vec![]);
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.tables.last_mut().and_then(|t| t.rows.last_mut()) {
                    row.push(Cell {
                        text: String::new(),
                        start: range.start,
                        end: range.end,
                        target: None,
                        pieces: vec![],
                    });
                }
            }
            Tag::Heading { .. }
            | Tag::Strong
            | Tag::Emphasis
            | Tag::Strikethrough
            | Tag::Link { .. }
            | Tag::Image { .. } => {
                if let Tag::Heading { level, .. } = tag {
                    self.level = *level as u8;
                }
                self.reach(range);
                self.frames.push(Frame {
                    range: range.start..self.trimmed_end(range),
                    content: None,
                    heading: matches!(tag, Tag::Heading { .. }),
                    // A picture or an embedded note takes the place of the whole source.
                    visible: matches!(tag, Tag::Image { .. }),
                });
            }
            _ => {}
        }
    }

    // Widen the content of every open element by this piece.
    fn reach(&mut self, range: &Range<usize>) {
        if let Some(line) = self.indentation(range.start)
            && !self.numbered.is_empty()
        {
            self.span("continued", line, range.end);
        }
        for frame in &mut self.frames {
            let content = frame.content.get_or_insert_with(|| range.clone());
            content.start = content.start.min(range.start);
            content.end = content.end.max(range.end);
        }
    }

    fn close(&mut self) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        let Some(content) = frame.content else { return };
        if frame.visible {
            return;
        }
        self.hide(frame.range.start, content.start);
        let mut end = content.end;
        if frame.heading
            && let Some(n) = self
                .text
                .get(end..frame.range.end)
                .and_then(|tail| tail.find('\n'))
        {
            // The underline of a heading is a line of its own.
            end += n + 1;
        }
        self.hide(end, frame.range.end);
    }

    fn write(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        self.picture = None;
        if let Some(cell) = self
            .tables
            .last_mut()
            .and_then(|t| t.rows.last_mut())
            .and_then(|row| row.last_mut())
        {
            cell.text.push_str(value);
            match cell.pieces.last_mut() {
                Some(last) if last.look == self.look && last.link == self.link => {
                    last.text.push_str(value);
                }
                _ => cell.pieces.push(super::Piece {
                    text: value.to_owned(),
                    look: self.look.clone(),
                    link: self.link,
                    ..Default::default()
                }),
            }
        }
    }

    /// `==words==` are marked as with a pen. The signs count only as a pair around words of one
    /// paragraph, so that a comparison in a sentence stays as it is.
    fn marks(&mut self, range: &Range<usize>, value: &str, table: bool) {
        let raw = &self.text[range.clone()];
        let mut from = 0;
        for (at, _) in raw.match_indices("==") {
            let (before, after) = (
                self.text[..range.start + at].chars().next_back(),
                self.text[range.start + at + 2..].chars().next(),
            );
            let word = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && c != '=');
            let begins = self.mark.is_none()
                && before != Some('=')
                && word(after)
                && self.closes(range.start + at + 2, table);
            let ends = self.mark.is_some() && word(before) && after != Some('=');
            if !begins && !ends {
                continue;
            }
            if table && raw == value {
                self.write(&raw[from..at]);
                from = at + 2;
            }
            let place = range.start + at;
            self.hide(place, place + 2);
            if let Some(start) = self.mark.take() {
                self.span("mark", start, place + 2);
                self.look.retain(|look| *look != "mark");
            } else {
                self.mark = Some(place);
                self.look.push("mark");
            }
        }
        if table {
            self.write(if raw == value { &raw[from..] } else { value });
        }
    }
    /// `<b>`, `<u>` and the like around words of one paragraph have the look they ask for. In a
    /// table `<br>` begins a new line. Any other tag stays as it is written.
    fn tag(&mut self, range: &Range<usize>, value: &str, table: bool) -> bool {
        const LOOKS: [(&str, &str); 12] = [
            ("b", "strong"),
            ("strong", "strong"),
            ("i", "italic"),
            ("em", "italic"),
            ("s", "strike"),
            ("del", "strike"),
            ("strike", "strike"),
            ("mark", "mark"),
            ("u", "underline"),
            ("ins", "underline"),
            ("kbd", "code"),
            ("code", "code"),
        ];
        let inner = value.trim_start_matches('<').trim_end_matches('>');
        let (ends, name) = match inner.strip_prefix('/') {
            Some(name) => (true, name.trim_end()),
            None => (false, inner.trim_end_matches('/').trim_end()),
        };
        if table && !ends && name.eq_ignore_ascii_case("br") {
            self.hide(range.start, range.end);
            self.write("\n");
            return true;
        }
        let Some((name, look)) = LOOKS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) else {
            return false;
        };
        if ends {
            if self.html.last().is_none_or(|(open, ..)| open != name) {
                return false;
            }
            let Some((_, look, open)) = self.html.pop() else {
                return false;
            };
            self.span(look, open.start, range.end);
            self.hide(open.start, open.end);
            self.hide(range.start, range.end);
            if let Some(at) = self.look.iter().rposition(|l| *l == look) {
                self.look.remove(at);
            }
            return true;
        }
        let rest = &self.text[range.end..];
        let end = if table {
            rest.find(['|', '\n'])
        } else {
            blank(rest)
        };
        let rest = rest[..end.unwrap_or(rest.len())].to_ascii_lowercase();
        if rest.contains(&format!("</{name}>")) {
            self.html.push((name, look, range.clone()));
            self.look.push(look);
            return true;
        }
        false
    }
    fn closes(&self, at: usize, table: bool) -> bool {
        let rest = &self.text[at..];
        let end = if table {
            rest.find(['|', '\n'])
        } else {
            blank(rest)
        };
        let rest = &rest[..end.unwrap_or(rest.len())];
        rest.match_indices("==").any(|(n, _)| {
            let before = rest[..n].chars().next_back();
            before.is_some_and(|c| !c.is_whitespace() && c != '=')
                && !rest[n + 2..].starts_with('=')
        })
    }

    pub fn event(&mut self, event: &Event<'_>, range: &Range<usize>) {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => self.properties = true,
            Event::End(TagEnd::MetadataBlock(_)) => self.properties = false,
            Event::Start(Tag::Strong) => self.look.push("strong"),
            Event::Start(Tag::Emphasis) => self.look.push("italic"),
            Event::Start(Tag::Strikethrough) => self.look.push("strike"),
            Event::Start(tag @ (Tag::Link { .. } | Tag::Image { .. })) => {
                self.link = self.link.or(Some(range.start));
                if let Tag::Image { dest_url, .. } = tag {
                    let name = dest_url.trim_end_matches('\\').rsplit('/').next();
                    let name = name.unwrap_or_default();
                    self.picture = Some(name.to_owned());
                }
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => {
                self.look.pop();
            }
            Event::End(end @ (TagEnd::Link | TagEnd::Image)) => {
                // A picture in a cell without words of its own goes by the name of its file.
                if *end == TagEnd::Image
                    && let Some(name) = self.picture.take()
                    && self.inside_table(range)
                {
                    self.write(&name);
                }
                self.link = None;
            }
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableCell,
            ) => {
                if self.mark.take().is_some() {
                    self.look.retain(|look| *look != "mark");
                }
                for (_, look, _) in std::mem::take(&mut self.html) {
                    self.look.retain(|open| *open != look);
                }
            }
            _ => {}
        }
        match event {
            Event::Start(tag) => self.open(tag, range),
            Event::End(end) => match end {
                TagEnd::List(_) => {
                    self.numbered.pop();
                }
                TagEnd::BlockQuote(_) => self.quotes = self.quotes.saturating_sub(1),
                TagEnd::CodeBlock => {
                    if let Some(code) = self.code.take() {
                        code.spans(self.text, &mut self.spans, &mut self.coloured);
                    }
                }
                TagEnd::Heading(_)
                | TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image => {
                    if matches!(end, TagEnd::Heading(_)) {
                        self.level = 0;
                    }
                    self.close();
                }
                _ => {}
            },
            Event::Text(value) | Event::InlineHtml(value) => {
                self.reach(range);
                if let Some(code) = &mut self.code {
                    code.add(range);
                }
                let table = self.inside_table(range);
                let prose = self.code.is_none() && !self.properties;
                if prose && matches!(event, Event::InlineHtml(_)) && self.tag(range, value, table) {
                    return;
                }
                // The backslash before a sign that stands for itself.
                let start = range.start;
                if prose
                    && matches!(event, Event::Text(_))
                    && start > 0
                    && self.prose != start
                    && self.text.as_bytes()[start - 1] == b'\\'
                    && self.text.as_bytes()[start].is_ascii_punctuation()
                {
                    self.hide(start - 1, start);
                }
                self.prose = range.end;
                let raw = &self.text[range.clone()];
                if prose && !table && raw.starts_with('&') && raw.ends_with(';') && **value != *raw
                {
                    self.entities.push(super::Entity {
                        start: range.start,
                        end: range.end,
                        text: value.to_string(),
                    });
                }
                if prose && matches!(event, Event::Text(_)) && value.contains("==") {
                    self.marks(range, value, table);
                } else if table && (self.picture.is_none() || !super::picture_size(value)) {
                    self.write(value);
                }
            }
            Event::InlineMath(tex) | Event::DisplayMath(tex) => {
                self.reach(range);
                let display = matches!(event, Event::DisplayMath(_));
                // Two prices in one sentence are no formula: "$5 or $6".
                let price =
                    !display && self.text[range.end..].starts_with(|c: char| c.is_ascii_digit());
                let formula = !price && !tex.trim().is_empty();
                if self.inside_table(range) {
                    if formula {
                        // Without a picture of it, a formula looks like code.
                        self.look.extend(["code", "math"]);
                        self.write(tex.trim());
                        self.look.truncate(self.look.len() - 2);
                    } else {
                        self.write(&self.text[range.clone()].to_owned());
                    }
                    return;
                }
                if formula {
                    let before = &self.text[self.line_start(range.start)..range.start];
                    let after = self.text[range.end..].split('\n').next().unwrap_or("");
                    self.math.push(Formula {
                        start: range.start,
                        end: range.end,
                        display,
                        alone: before.bytes().all(|b| b" \t>".contains(&b))
                            && after.trim().is_empty(),
                        heading: self.level,
                        tex: tex.to_string(),
                    });
                }
            }
            Event::Code(value) => {
                self.reach(range);
                let raw = &self.text[range.clone()];
                let ticks = raw.len() - raw.trim_start_matches('`').len();
                if raw.len() > ticks * 2 {
                    self.hide(range.start, range.start + ticks);
                    self.hide(range.end - ticks, range.end);
                }
                if self.inside_table(range) {
                    self.look.push("code");
                    self.write(value);
                    self.look.pop();
                }
            }
            Event::FootnoteReference(name) => {
                self.reach(range);
                self.span("footnote", range.start, range.end);
                if range.len() > 3 {
                    self.hide(range.start, range.start + 2);
                    self.hide(range.end - 1, range.end);
                }
                if self.inside_table(range) {
                    self.write(name);
                }
            }
            Event::TaskListMarker(_) => {
                // The box takes the place of the bullet.
                if self.spans.last().is_some_and(|s| s.kind == "bullet") {
                    self.spans.pop();
                    let line = self.line_start(range.start);
                    let before = &self.text[line..range.start];
                    let bullet = before.trim_end().len() - 1;
                    self.hide(line + bullet, range.start);
                }
            }
            Event::Rule => self.span("rule", range.start, self.trimmed_end(range)),
            Event::SoftBreak | Event::HardBreak => {
                for frame in &mut self.frames {
                    if let Some(content) = &mut frame.content {
                        content.end = content.end.max(range.end);
                    }
                }
            }
            _ => {}
        }
    }

    fn inside_table(&self, range: &Range<usize>) -> bool {
        self.tables.last().is_some_and(|t| range.start < t.end)
    }

    pub fn finish(mut self, doc: &mut Document) {
        for cell in self.tables.iter_mut().flat_map(|t| &mut t.rows).flatten() {
            // An empty cell has the range of the delimiter in front of it.
            let first = doc.links.partition_point(|link| link.start < cell.start);
            cell.target = doc
                .links
                .get(first)
                .filter(|link| link.end <= cell.end)
                .map(|link| link.target.clone());
            for piece in &mut cell.pieces {
                let Some(at) = piece.link else { continue };
                let place = doc.links.binary_search_by_key(&at, |link| link.start);
                piece.target = place.ok().map(|n| doc.links[n].target.clone());
                let place = doc.web.binary_search_by_key(&at, |web| web.start);
                piece.web = place.ok().map(|n| doc.web[n].address.clone());
            }
            // Spaces around the content are no part of it.
            if let Some(first) = cell.pieces.first_mut() {
                first.text = first.text.trim_start().to_owned();
            }
            if let Some(last) = cell.pieces.last_mut() {
                last.text.truncate(last.text.trim_end().len());
            }
            let plain = |piece: &super::Piece| {
                piece.look.is_empty() && piece.target.is_none() && piece.web.is_none()
            };
            if cell.pieces.iter().all(plain) {
                cell.pieces.clear();
            }
        }
        doc.spans.append(&mut self.spans);
        doc.spans.sort_by_key(|span| span.start);
        self.hidden.sort_by_key(|range| (range.start, range.end));
        // Marks may touch or repeat. A client removes each piece of the source once.
        for range in self.hidden {
            match doc.hidden.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => doc.hidden.push(range),
            }
        }
        doc.tables = self.tables;
        doc.math = self.math;
        doc.folds = self.folds;
        doc.entities = self.entities;
        super::comments::apart(self.text, doc);
    }
}
