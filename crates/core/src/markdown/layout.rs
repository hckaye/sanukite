//! What a reading view needs beyond the styles of the text: the delimiters it leaves out,
//! the markers of lists, rules, footnotes and the cells of tables.
use super::{Cell, Document, Span, Table, code::Block};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Tag, TagEnd};
use std::ops::Range;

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
    coloured: usize,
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
            coloured: 0,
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

    fn item(&mut self, start: usize, end: usize) {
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

    fn open(&mut self, tag: &Tag<'_>, range: &Range<usize>) {
        match tag {
            Tag::List(first) => self.numbered.push(first.is_some()),
            Tag::Item => self.item(range.start, self.trimmed_end(range)),
            Tag::BlockQuote(_) => {
                if self.quotes == 0 {
                    self.quote(range);
                }
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.span("block", range.start, self.trimmed_end(range));
                if let CodeBlockKind::Fenced(info) = kind {
                    self.fences(range);
                    self.code = Some(Block::new(info));
                }
            }
            Tag::MetadataBlock(_) => {
                self.span("block", range.start, self.trimmed_end(range));
                self.fences(range);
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
                    });
                }
            }
            Tag::Heading { .. }
            | Tag::Strong
            | Tag::Emphasis
            | Tag::Strikethrough
            | Tag::Link { .. }
            | Tag::Image { .. } => {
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
        if let Some(cell) = self
            .tables
            .last_mut()
            .and_then(|t| t.rows.last_mut())
            .and_then(|row| row.last_mut())
        {
            cell.text.push_str(value);
        }
    }

    pub fn event(&mut self, event: &Event<'_>, range: &Range<usize>) {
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
                | TagEnd::Image => self.close(),
                _ => {}
            },
            Event::Text(value) | Event::InlineHtml(value) => {
                self.reach(range);
                if let Some(code) = &mut self.code {
                    code.add(range);
                }
                if self.inside_table(range) {
                    self.write(value);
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
                    self.write(value);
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
    }
}
