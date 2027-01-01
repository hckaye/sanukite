//! Writes a note as a PDF that looks like the reading view. The same code runs on every client.
use crate::{
    field, fonts,
    markdown::{self, Document, Table},
    math, t,
    vault::{IMAGE_TYPES, Vault},
};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use page::{ACCENT, About, INK, MUTED, Mark, Page};
use serde_json::{Value, json};
use std::{collections::HashMap, ops::Range, rc::Rc};
use text::{Book, Line, Object, Piece, Style, Target, lines};

mod page;
mod text;

/// The ground of code and of `==marked==` words.
const CODE_GROUND: (u32, f32) = (MUTED, 0.12);
const MARKER: (u32, f32) = (0xf5c542, 0.42);
/// Bytes of one picture.
const LARGEST: usize = 40 * 1024 * 1024;
const BODY: f32 = 10.5;
const SIDE: f32 = 56.;
const TOP: f32 = 56.;
const BOTTOM: f32 = 64.;

/// What the note brings along: pictures by their target and the texts of embedded notes.
#[derive(Default)]
struct Extras {
    pub pictures: HashMap<String, Option<Vec<u8>>>,
    /// Target to the title and the text.
    pub notes: HashMap<String, (String, String)>,
}

fn tone(kind: &str) -> u32 {
    match kind {
        "code-keyword" | "callout-purple" => 0x8a2fa8,
        "code-string" | "code-added" | "callout-green" => 0x2b6a2b,
        "code-comment" | "callout-gray" => 0x5c6763,
        "code-number" | "callout-orange" => 0x8f4300,
        "code-name" | "callout-blue" => 0x1d5a9e,
        "code-removed" | "callout-red" => 0xb3261e,
        "callout-teal" => 0x0b6b5e,
        _ => INK,
    }
}
fn body() -> Style {
    Style {
        size: BODY,
        color: INK,
        bold: false,
        italic: false,
        mono: false,
        strike: false,
        underline: false,
        shade: None,
        rise: 0.,
        link: None,
    }
}

/// An area that goes on over several lines and maybe several pages.
struct Area {
    end: usize,
    color: u32,
    alpha: f32,
    bar: bool,
    left: f32,
    top: f32,
}
struct Flow {
    book: Book,
    pages: Vec<Page>,
    marks: Vec<Mark>,
    y: f32,
    size: (f32, f32),
    areas: Vec<Area>,
}
impl Flow {
    fn page(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always a page")
    }
    fn right(&self) -> f32 {
        self.size.0 - SIDE
    }
    fn limit(&self) -> f32 {
        self.size.1 - BOTTOM
    }
    fn fresh(&self) -> bool {
        self.y <= TOP + 0.1
    }
    fn paint(&mut self, area: usize, bottom: f32) {
        let right = self.right();
        let Area {
            color,
            alpha,
            bar,
            left,
            top,
            ..
        } = self.areas[area];
        let layer = area as u8;
        let page = self.page();
        page.area(
            layer,
            [left, top, right - left, bottom - top],
            color,
            alpha,
            3.,
        );
        if bar {
            page.area(layer, [left, top, 2.5, bottom - top], color, 1., 0.);
        }
    }
    fn turn(&mut self) {
        for area in 0..self.areas.len() {
            self.paint(area, self.y.min(self.limit() + 4.));
        }
        self.pages.push(Page::default());
        self.y = TOP;
        for area in &mut self.areas {
            area.top = TOP - 4.;
        }
    }
    /// Starts a new page unless this much fits on the rest of this one.
    fn need(&mut self, height: f32) {
        if self.y + height > self.limit() && !self.fresh() {
            self.turn();
        }
    }
    fn gap(&mut self, height: f32) {
        if !self.fresh() {
            self.y += height;
        }
    }
    /// Ends the areas before this place of the source. Those below `floor` belong to a note around it.
    fn close(&mut self, at: usize, floor: usize) {
        while self.areas.len() > floor && self.areas.last().is_some_and(|area| area.end <= at) {
            let bottom = self.y + 4.;
            self.paint(self.areas.len() - 1, bottom);
            self.areas.pop();
            self.y = bottom + 5.;
        }
    }
    fn open(&mut self, end: usize, left: f32, color: u32, alpha: f32, bar: bool) {
        // The head of an area does not stand alone at the foot of a page.
        self.need(BODY * 4.5);
        self.gap(5.);
        self.areas.push(Area {
            end,
            color,
            alpha,
            bar,
            left,
            top: self.y,
        });
        self.y += 4.;
    }
    fn put(&mut self, line: Line, x: f32) {
        self.need(line.height);
        let y = self.y;
        self.y += line.height;
        self.page().line(line, x, y);
    }

    fn table(&mut self, table: &Table, left: f32) {
        const PAD: f32 = 5.;
        let columns = table.align.len().max(1);
        let room = self.right() - left;
        let mut size = 9.5_f32;
        let pieces = |cell: &markdown::Cell, head: bool, size: f32| -> Vec<Piece> {
            let style = Style {
                size,
                bold: head,
                ..body()
            };
            if cell.pieces.is_empty() {
                return vec![Piece::Text(cell.text.trim().to_owned(), style)];
            }
            let piece = |piece: &markdown::Piece| {
                let has = |look| piece.look.contains(&look);
                let link = piece.target.is_some() || piece.web.is_some();
                let mut style = Style {
                    bold: head || has("strong"),
                    italic: has("italic"),
                    underline: has("underline"),
                    strike: has("strike"),
                    mono: has("code"),
                    shade: if has("code") {
                        Some(CODE_GROUND)
                    } else {
                        has("mark").then_some(MARKER)
                    },
                    color: if link { ACCENT } else { INK },
                    link: piece
                        .web
                        .as_ref()
                        .map(|web| Rc::new(Target::Web(web.clone()))),
                    ..style.clone()
                };
                if has("math")
                    && let Ok(formula) = math::set(&piece.text, false)
                {
                    // Only its source, where it cannot be drawn, looks like code.
                    style.shade = has("mark").then_some(MARKER);
                    return Piece::Object(Object::Formula(Rc::new(formula), size), style);
                }
                Piece::Text(piece.text.clone(), style)
            };
            cell.pieces.iter().map(piece).collect()
        };
        let mut wanted = vec![0_f32; columns];
        for (y, row) in table.rows.iter().enumerate() {
            for (x, cell) in row.iter().enumerate().take(columns) {
                let line = lines(
                    &mut self.book,
                    &pieces(cell, y == 0, size),
                    f32::MAX,
                    f32::MAX,
                );
                let width = line.iter().map(|l| l.width).fold(0., f32::max);
                wanted[x] = wanted[x].max(width + 2. * PAD + 0.5);
            }
        }
        // The widest columns wrap first. With many columns the text becomes smaller as well.
        let narrow = (room / columns as f32).min(46.);
        let mut limit = wanted.iter().copied().fold(0., f32::max);
        while limit > narrow && wanted.iter().map(|w| w.min(limit)).sum::<f32>() > room {
            limit -= 2.;
        }
        let mut widths: Vec<_> = wanted.iter().map(|w| w.min(limit)).collect();
        let total: f32 = widths.iter().sum();
        if total > room {
            size *= (room / total).max(0.6);
            widths.iter_mut().for_each(|w| *w *= room / total);
        }
        let total: f32 = widths.iter().sum();
        let row = |flow: &mut Self, y: usize| {
            let cells: Vec<Vec<Line>> = table.rows[y]
                .iter()
                .zip(&widths)
                .map(|(cell, width)| {
                    let text = pieces(cell, y == 0, size);
                    let room = (width - 2. * PAD).max(size);
                    lines(&mut flow.book, &text, room, room)
                })
                .collect();
            let height = |lines: &[Line]| lines.iter().map(|l| l.height).sum::<f32>();
            let tall = cells.iter().map(|c| height(c)).fold(0., f32::max) + 2. * PAD - 2.;
            (cells, tall)
        };
        const EDGE: u32 = 0xc9cfcc;
        let draw = |flow: &mut Self, cells: Vec<Vec<Line>>, tall: f32, head: bool| {
            let top = flow.y;
            let page = flow.page();
            if head {
                page.area(200, [left, top, total, tall], MUTED, 0.1, 0.);
                page.rule(left, top, total, 0.6, EDGE);
            }
            let mut x = left;
            page.rule(x, top, 0.6, tall, EDGE);
            for (n, cell) in cells.into_iter().enumerate() {
                let mut y = top + PAD - 1.;
                for line in cell {
                    let spare = widths[n] - 2. * PAD - line.width;
                    let shift = match table.align[n] {
                        "right" => spare,
                        "center" => spare / 2.,
                        _ => 0.,
                    };
                    let tall = line.height;
                    page.line(line, x + PAD + shift.max(0.), y);
                    y += tall;
                }
                x += widths[n];
                page.rule(x, top, 0.6, tall, EDGE);
            }
            page.rule(left, top + tall, total + 0.6, 0.6, EDGE);
            flow.y += tall;
        };
        self.gap(4.);
        for y in 0..table.rows.len() {
            let (mut cells, mut tall) = row(self, y);
            // The heading stays with the first row, and stands again on every page.
            let more = if y == 0 { BODY * 2.5 } else { 0. };
            if self.y + tall + more > self.limit() && !self.fresh() {
                self.turn();
                if y > 0 {
                    let (cells, tall) = row(self, 0);
                    if tall < self.limit() / 3. {
                        draw(self, cells, tall, true);
                    }
                }
            }
            // A row that is taller than a page goes on over the next ones.
            while self.y + tall > self.limit() + 0.5 {
                let room = self.limit() - self.y - 2. * PAD;
                let mut rest = vec![];
                for cell in &mut cells {
                    let mut used = 0.;
                    let fits = cell
                        .iter()
                        .take_while(|l| {
                            used += l.height;
                            used <= room
                        })
                        .count();
                    rest.push(cell.split_off(fits.max(1).min(cell.len())));
                }
                draw(self, cells, room + 2. * PAD, y == 0);
                self.turn();
                tall = rest
                    .iter()
                    .map(|c| c.iter().map(|l| l.height).sum::<f32>())
                    .fold(0., f32::max)
                    + 2. * PAD;
                cells = rest;
            }
            draw(self, cells, tall, y == 0);
        }
        self.y += 6.;
    }

    fn formula(&mut self, tex: &str, display: bool, left: f32) -> bool {
        let Ok(formula) = math::set(tex, display) else {
            return false;
        };
        let size = BODY * 1.12;
        let room = self.right() - left;
        let formula = formula.folded(room / size);
        let size = size.min(room / formula.width);
        let shift = (room - formula.width * size) / 2.;
        let piece = Piece::Object(Object::Formula(Rc::new(formula), size), body());
        self.gap(4.);
        for line in lines(&mut self.book, &[piece], f32::MAX, f32::MAX) {
            self.put(line, left + shift.max(0.));
        }
        self.y += 4.;
        true
    }

    /// Another note, with a bar at its side as in the reading view. Its own embeds stay names.
    fn card(&mut self, title: &str, text: &str, left: f32) {
        self.open(usize::MAX, left, MUTED, 0.07, true);
        let head = Style {
            bold: true,
            color: ACCENT,
            ..body()
        };
        let room = self.right() - left - 22.;
        let title = [Piece::Text(title.to_owned(), head)];
        for line in lines(&mut self.book, &title, room, room) {
            self.put(line, left + 12.);
        }
        let doc = laid_out(text, None);
        self.note(text, &doc, &Extras::default(), left + 12., false);
        self.close(usize::MAX, self.areas.len().saturating_sub(1));
    }

    /// Sets a note from this distance to the left edge on. The outer note fills the outline.
    fn note(&mut self, source: &str, doc: &Document, extras: &Extras, base: f32, outer: bool) {
        let floor = self.areas.len();
        let mut open: Vec<usize> = vec![];
        let (mut next, mut table, mut math) = (0, 0, 0);
        let mut start = 0;
        let mut empty = false;
        // How far the words of the last item at each depth stand from its marker.
        let mut hangs = [20_f32; 8];
        while start < source.len() {
            // Lines that hold nothing but a comment leave no gap.
            let after = doc.comments.partition_point(|c| c.start <= start);
            if let Some(comment) = doc.comments[..after].last()
                && comment.end > start
                && source[..comment.end].ends_with('\n')
            {
                start = comment.end;
                continue;
            }
            let stop = source[start..]
                .find('\n')
                .map_or(source.len(), |n| start + n);
            let end = start + source[start..stop].trim_end_matches('\r').len();
            open.retain(|n| doc.spans[*n].end > start);
            while doc
                .spans
                .get(next)
                .is_some_and(|s| s.start < end.max(start + 1))
            {
                if doc.spans[next].end > start {
                    open.push(next);
                }
                next += 1;
            }
            let kinds = |kind: &str| open.iter().filter(|n| doc.spans[**n].kind == kind).count();
            // The properties of a note are not part of its text.
            if start == 0
                && source.starts_with("---")
                && let Some(front) = open
                    .iter()
                    .map(|n| &doc.spans[*n])
                    .find(|s| s.kind == "block" && s.start == 0)
            {
                start = source[front.end..]
                    .find('\n')
                    .map_or(source.len(), |n| front.end + n + 1);
                continue;
            }
            self.close(start, floor);
            let depth = open
                .iter()
                .filter_map(|n| doc.spans[*n].kind.strip_prefix("item")?.parse::<u8>().ok())
                .max()
                .unwrap_or(0);
            let indent = |quotes: usize| base + f32::from(depth) * 16. + quotes as f32 * 12.;
            let quotes = kinds("quote");
            for n in &open {
                let span = &doc.spans[*n];
                let (color, alpha, bar) = match span.kind.as_str() {
                    "callout-title" => continue,
                    kind if kind.starts_with("callout-") => (tone(kind), 0.08, true),
                    "block" => (MUTED, 0.1, false),
                    _ => continue,
                };
                let before = &source[span.start..];
                let line = source[..span.start].rfind('\n').map_or(0, |n| n + 1);
                if line != start && !(span.start >= start && span.start < end) || before.is_empty()
                {
                    continue;
                }
                let inside = open
                    .iter()
                    .filter(|m| {
                        let around = &doc.spans[**m];
                        around.kind == "quote"
                            && (around.start < span.start || span.kind == "block")
                    })
                    .count();
                let left = indent(if span.kind == "block" {
                    quotes
                } else {
                    inside.min(quotes.saturating_sub(1))
                });
                self.open(span.end, left, color, alpha, bar);
            }
            let left = indent(quotes);
            while doc.tables.get(table).is_some_and(|t| t.end <= start) {
                table += 1;
            }
            if let Some(found) = doc
                .tables
                .get(table)
                .filter(|t| t.start < end.max(start + 1))
            {
                self.table(found, left);
                start = source[found.end..]
                    .find('\n')
                    .map_or(source.len(), |n| found.end + n + 1);
                empty = false;
                continue;
            }
            while doc.math.get(math).is_some_and(|m| m.end <= start) {
                math += 1;
            }
            if let Some(m) = doc.math.get(math).filter(|m| m.alone && m.start < end)
                && self.formula(&m.tex, m.display, left)
            {
                start = source[m.end..]
                    .find('\n')
                    .map_or(source.len(), |n| m.end + n + 1);
                empty = false;
                continue;
            }
            if kinds("rule") > 0 {
                self.need(16.);
                self.gap(6.);
                let (y, right) = (self.y, self.right());
                self.page().rule(left, y, right - left, 0.7, 0xb9c0bd);
                self.y += 10.;
                start = stop + 1;
                empty = false;
                continue;
            }
            let block = kinds("block") > 0;
            let room = self.right() - left - if block { 16. } else { 0. };
            let reader = Reader {
                text: source,
                doc,
                extras,
                room: (room - f32::from(depth.min(1)) * 14.).max(40.),
                tall: (self.size.1 - TOP - BOTTOM) * 0.75,
            };
            let shown = reader.line(start..end, &open);
            let words = shown.pieces.iter().any(|p| match p {
                Piece::Text(text, _) => !text.trim().is_empty(),
                Piece::Object(..) => true,
            });
            if !words && shown.cards.is_empty() {
                let fence = block && {
                    let raw = source[start..end].trim_start_matches([' ', '\t', '>']);
                    raw.starts_with("```") || raw.starts_with("~~~")
                };
                if block && !fence {
                    self.need(BODY * 1.5);
                    self.y += BODY * 1.5;
                } else if !fence && !empty {
                    self.gap(BODY * 0.75);
                    empty = true;
                }
                start = stop + 1;
                continue;
            }
            empty = false;
            if shown.heading > 0 {
                let large = shown.heading < 3;
                // A heading stays with the text under it.
                self.need(BODY * if large { 7. } else { 5.5 });
                self.gap(BODY * if large { 0.7 } else { 0.4 });
                if outer
                    && let Some(heading) = doc
                        .headings
                        .iter()
                        .find(|h| h.start >= start && h.start < end)
                {
                    self.marks.push(Mark {
                        title: heading.plain.clone(),
                        level: heading.level,
                        page: self.pages.len() - 1,
                        y: self.y,
                    });
                }
            }
            if words {
                let left = if block { left + 8. } else { left };
                // The lines of an item stand to the right of its marker.
                let marker = &shown.pieces[..shown.marker];
                let hang = if !marker.is_empty() {
                    lines(&mut self.book, marker, f32::MAX, f32::MAX)
                        .first()
                        .map_or(0., |line| line.runs.iter().map(|r| r.width).sum())
                } else if kinds("continued") > 0 {
                    hangs[usize::from(depth)] - 10.
                } else {
                    0.
                };
                if !marker.is_empty() {
                    hangs[usize::from(depth)] = hang;
                }
                let (x, first) = if marker.is_empty() {
                    (left + hang, room - hang)
                } else {
                    (left - 10., room + 10.)
                };
                let rest = if marker.is_empty() {
                    first
                } else {
                    first - hang
                };
                for (n, line) in lines(&mut self.book, &shown.pieces, first, rest.max(30.))
                    .into_iter()
                    .enumerate()
                {
                    self.put(
                        line,
                        if n > 0 && !marker.is_empty() {
                            x + hang
                        } else {
                            x
                        },
                    );
                }
                // Paragraphs that follow each other without a blank line stay lines of one paragraph.
                if shown.heading > 0 {
                    self.y += BODY * 0.25;
                }
            }
            for target in shown.cards {
                if let Some((title, text)) = extras.notes.get(&target) {
                    self.card(title, text, left);
                }
            }
            start = stop + 1;
        }
        self.close(usize::MAX, floor);
    }
}

/// A note for paper, which has no comments.
fn laid_out(text: &str, path: Option<&str>) -> Document {
    let mut doc = markdown::layout_at(text, path);
    doc.hidden.extend(doc.comments.iter().cloned());
    doc.hidden.sort_by_key(|range| (range.start, range.end));
    doc
}

/// The parts of one line of the source that are shown, without the delimiters.
struct Reader<'a> {
    text: &'a str,
    doc: &'a Document,
    extras: &'a Extras,
    room: f32,
    tall: f32,
}
struct Shown {
    pieces: Vec<Piece>,
    /// How many of them are the marker of a list item.
    marker: usize,
    heading: u8,
    cards: Vec<String>,
}
impl Reader<'_> {
    fn line(&self, line: Range<usize>, open: &[usize]) -> Shown {
        let spans: Vec<_> = open.iter().map(|n| &self.doc.spans[*n]).collect();
        let mut shown = Shown {
            pieces: vec![],
            marker: 0,
            heading: 0,
            cards: vec![],
        };
        let block = spans.iter().any(|s| s.kind == "block");
        let mut hidden = self.doc.hidden.partition_point(|h| h.end <= line.start);
        let mut math = self.doc.math.partition_point(|m| m.end <= line.start);
        let mut at = line.start;
        let mut marked = false;
        while at < line.end {
            while self.doc.hidden.get(hidden).is_some_and(|h| h.end <= at) {
                hidden += 1;
            }
            if let Some(range) = self.doc.hidden.get(hidden).filter(|h| h.start <= at) {
                at = range.end.max(at + 1);
                continue;
            }
            while self.doc.math.get(math).is_some_and(|m| m.end <= at) {
                math += 1;
            }
            let covering = |s: &&&markdown::Span| s.start <= at && at < s.end;
            let mut style = self.style(spans.iter().filter(covering).copied(), block);
            shown.heading = shown.heading.max(
                spans
                    .iter()
                    .find_map(|s| s.kind.strip_prefix("heading")?.parse().ok())
                    .unwrap_or(0),
            );
            if let Some(m) = self.doc.math.get(math).filter(|m| m.start == at)
                && let Ok(formula) = math::set(&m.tex, m.display)
            {
                let size = style.size * 1.12;
                let formula = formula.folded(self.room / size);
                let size = size.min(self.room / formula.width.max(0.1));
                shown.pieces.push(Piece::Object(
                    Object::Formula(Rc::new(formula), size),
                    style,
                ));
                at = m.end;
                continue;
            }
            // Everything that starts here is shown as a whole.
            let atom = spans.iter().find(|s| {
                s.start == at && matches!(s.kind.as_str(), "bullet" | "number" | "task" | "link")
            });
            if let Some(span) = atom {
                match span.kind.as_str() {
                    "bullet" => shown
                        .pieces
                        .push(Piece::Text("•".to_owned(), style.clone())),
                    "number" => {
                        shown.pieces.push(Piece::Text(
                            self.text[at..span.end].to_owned(),
                            style.clone(),
                        ));
                    }
                    "task" => {
                        let done = !self.text[span.start..span.end].ends_with(" ]");
                        shown
                            .pieces
                            .push(Piece::Object(Object::Box(done), style.clone()));
                    }
                    _ if self.text[at..].starts_with('!') => {
                        self.embed(at..span.end, &mut style, &mut shown);
                        at = span.end;
                        continue;
                    }
                    _ => (),
                }
                if span.kind != "link" {
                    at = span.end;
                    let space = self.text[at..line.end].starts_with(' ');
                    // A dot is narrow, so it gets more room than a number or a box.
                    let room = if span.kind == "bullet" { "  " } else { " " };
                    shown.pieces.push(Piece::Text(room.to_owned(), style));
                    at += usize::from(space);
                    (shown.marker, marked) = (shown.pieces.len(), true);
                    continue;
                }
            }
            let mut end = line.end;
            for span in &spans {
                for edge in [span.start, span.end] {
                    if edge > at {
                        end = end.min(edge);
                    }
                }
            }
            if let Some(range) = self.doc.hidden.get(hidden) {
                end = end.min(range.start.max(at + 1));
            }
            if let Some(m) = self.doc.math[math..].iter().find(|m| m.start > at) {
                end = end.min(m.start);
            }
            while !self.text.is_char_boundary(end) {
                end += 1;
            }
            let mut value = self.text[at..end].replace('\t', "    ");
            if spans.iter().any(|s| s.kind == "titlecase" && s.start == at) {
                value[..1].make_ascii_uppercase();
            }
            // The indentation of the source is not part of the line, except in code.
            let value = if shown.pieces.len() == shown.marker && !block && !marked {
                value.trim_start().to_owned()
            } else {
                value
            };
            let after = shown.pieces.len() > shown.marker;
            match shown.pieces.last_mut() {
                Some(Piece::Text(before, same)) if *same == style && after => {
                    before.push_str(&value);
                }
                _ if value.is_empty() => (),
                _ => shown.pieces.push(Piece::Text(value, style)),
            }
            at = end;
        }
        shown
    }

    fn style<'b>(&self, spans: impl Iterator<Item = &'b markdown::Span>, block: bool) -> Style {
        let mut style = body();
        let (mut quote, mut callout, mut title) = (false, None, false);
        for span in spans {
            match span.kind.as_str() {
                "strong" => style.bold = true,
                "italic" => style.italic = true,
                "underline" => style.underline = true,
                "strike" => style.strike = true,
                "code" if !block => (style.mono, style.shade) = (true, Some(CODE_GROUND)),
                "code" | "block" => style.mono = true,
                "mark" => style.shade = style.shade.or(Some(MARKER)),
                "quote" => quote = true,
                "callout-title" => title = true,
                "footnote" => {
                    (style.size, style.rise, style.color) =
                        (style.size * 0.7, style.size * 0.35, ACCENT);
                }
                "tag" => style.color = ACCENT,
                "link" => {
                    style.color = ACCENT;
                    style.link = self.target(span).map(Rc::new);
                    style.underline = style.link.is_some();
                }
                kind if kind.starts_with("code-") => style.color = tone(kind),
                kind if kind.starts_with("callout-") => callout = Some(tone(kind)),
                kind => {
                    if let Some(level) = kind.strip_prefix("heading") {
                        style.bold = true;
                        style.size = BODY
                            * match level {
                                "1" => 1.8,
                                "2" => 1.45,
                                "3" => 1.2,
                                _ => 1.08,
                            };
                    }
                }
            }
        }
        if quote && callout.is_none() && style.color == INK {
            style.color = MUTED;
            style.italic = true;
        }
        if title {
            style.bold = true;
            style.color = callout.unwrap_or(INK);
        }
        if style.mono {
            style.size *= 0.92;
        }
        style
    }

    fn target(&self, span: &markdown::Span) -> Option<Target> {
        if let Some(web) = self.doc.web.iter().find(|web| web.start == span.start) {
            let address = &web.address;
            return Some(Target::Web(address.clone()));
        }
        let link = self.doc.links.iter().find(|l| l.start == span.start)?;
        let title = link.target.strip_prefix('#')?;
        (!title.starts_with('^')).then(|| Target::Heading(title.to_owned()))
    }

    /// A picture, another note, or the name of a file that a PDF cannot hold.
    fn embed(&self, range: Range<usize>, style: &mut Style, shown: &mut Shown) {
        let raw = &self.text[range.clone()];
        let inner = raw.trim_start_matches('!');
        let label = match inner.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            Some(wiki) => wiki.rsplit('|').next().unwrap_or(wiki),
            None => inner
                .trim_start_matches('[')
                .split("](")
                .next()
                .unwrap_or(inner),
        };
        let target = self
            .doc
            .links
            .iter()
            .find(|l| l.start == range.start)
            .map(|l| &l.target);
        if let Some(target) = target {
            if let Some(picture) =
                self.extras.pictures.get(target).and_then(|bytes| {
                    picture(bytes.as_deref()?, wanted(label), self.room, self.tall)
                })
            {
                shown.pieces.push(Piece::Object(
                    Object::Picture(Rc::new(picture)),
                    style.clone(),
                ));
                return;
            }
            if self.extras.notes.contains_key(target) {
                shown.cards.push(target.clone());
                return;
            }
        }
        style.color = ACCENT;
        let embeds = &self.doc.embeds;
        let label = embeds
            .binary_search_by_key(&range.start, |embed| embed.start)
            .map_or(raw, |n| &self.text[embeds[n].name.clone()]);
        shown
            .pieces
            .push(Piece::Text(label.to_owned(), style.clone()));
    }
}

/// The width that the name of a picture asks for, as in `![[sea.png|300]]` or `![Sea|300x200](…)`.
/// A pixel of the screen is three quarters of a point.
fn wanted(label: &str) -> Option<f32> {
    let size = label.rsplit('|').next()?;
    let width = size.split_once('x').map_or(size, |(width, _)| width);
    let pixels: u16 = width.trim().parse().ok()?;
    (pixels > 0).then(|| f32::from(pixels) * 0.75)
}

/// The orientation that a camera wrote into a JPEG file, 1 when there is none.
fn turned(jpeg: &[u8]) -> u8 {
    fn read(jpeg: &[u8]) -> Option<u8> {
        let mut at = 2;
        loop {
            let head = jpeg.get(at..at + 4)?;
            let size = usize::from(u16::from_be_bytes([head[2], head[3]]));
            if head[0] != 0xff || head[1] == 0xda || size < 2 {
                return None;
            }
            let part = jpeg.get(at + 4..at + 2 + size)?;
            if head[1] == 0xe1 && part.starts_with(b"Exif\0\0") {
                let tiff = &part[6..];
                let big = tiff.starts_with(b"MM");
                let short = |at: usize| {
                    let b: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
                    Some(if big {
                        u16::from_be_bytes(b)
                    } else {
                        u16::from_le_bytes(b)
                    })
                };
                let long = |at: usize| {
                    let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
                    Some(if big {
                        u32::from_be_bytes(b)
                    } else {
                        u32::from_le_bytes(b)
                    })
                };
                let list = long(4)? as usize;
                for n in 0..usize::from(short(list)?) {
                    let entry = list + 2 + n * 12;
                    if short(entry)? == 0x112 {
                        return u8::try_from(short(entry + 8)?)
                            .ok()
                            .filter(|t| (1..=8).contains(t));
                    }
                }
                return None;
            }
            at += 2 + size;
        }
    }
    read(jpeg).unwrap_or(1)
}

/// Reads an SVG picture. It stays a drawing, so it is sharp at any size.
fn drawing(bytes: &[u8]) -> Option<usvg::Tree> {
    use usvg::{FontResolver, ImageHrefResolver, Options, Tree};
    let source = std::str::from_utf8(bytes).ok()?;
    if !source.contains("<svg") {
        return None;
    }
    let (db, usual) = crate::fonts::all();
    let find = FontResolver::default_font_selector();
    let options = Options {
        fontdb: std::sync::Arc::new(db),
        font_resolver: FontResolver {
            select_font: Box::new(move |font, db| find(font, db).or(usual)),
            select_fallback: FontResolver::default_fallback_selector(),
        },
        // A picture may hold other pictures. It never reaches a file or an address outside itself.
        image_href_resolver: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Options::default()
    };
    Tree::from_str(source, &options).ok()
}

fn picture(bytes: &[u8], wanted: Option<f32>, room: f32, tall: f32) -> Option<text::Picture> {
    use krilla::image::Image;
    if let Some(tree) = drawing(bytes) {
        let size = tree.size();
        let (w, h) = (size.width() * 0.75, size.height() * 0.75);
        let scale = (room / w)
            .min(tall / h)
            .min(wanted.map_or(1., |wanted| wanted / w));
        return Some(text::Picture {
            image: text::Image::Drawing(Box::new(tree)),
            width: w * scale,
            height: h * scale,
            turn: 1,
        });
    }
    let data = || bytes.to_vec().into();
    let (image, turn) = match bytes {
        [0x89, b'P', b'N', b'G', ..] => (Image::from_png(data(), true).ok()?, 1),
        [0xff, 0xd8, ..] => (Image::from_jpeg(data(), true).ok()?, turned(bytes)),
        [b'G', b'I', b'F', ..] => (Image::from_gif(data(), true).ok()?, 1),
        [b'R', b'I', b'F', b'F', ..] => (Image::from_webp(data(), true).ok()?, 1),
        _ => return None,
    };
    let (mut w, mut h) = image.size();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 120_000_000 {
        return None;
    }
    if turn > 4 {
        (w, h) = (h, w);
    }
    // A pixel of the screen is three quarters of a point.
    let (w, h) = (w as f32 * 0.75, h as f32 * 0.75);
    let scale = (room / w)
        .min(tall / h)
        .min(wanted.map_or(1., |wanted| wanted / w));
    Some(text::Picture {
        image: text::Image::Pixels(image),
        width: w * scale,
        height: h * scale,
        turn,
    })
}

impl Vault {
    /// The note as a PDF, together with its pictures and the notes that it embeds.
    pub(crate) fn export_pdf(&self, r: &Value) -> Result<Value> {
        // A draft has no path yet. Its links are read as those of a note at the top.
        let path = Some(field(r, "path")?)
            .filter(|path| !path.is_empty())
            .unwrap_or("-.md");
        let saved;
        let source = match r["text"].as_str() {
            Some(text) => text,
            None => {
                saved = self.note(path)?;
                field(&saved, "text")?
            }
        };
        let doc = laid_out(source, Some(path));
        let mut extras = Extras::default();
        let mut notes = vec![];
        for link in &doc.links {
            if !source[link.start..].starts_with('!') || extras.pictures.contains_key(&link.target)
            {
                continue;
            }
            let name = link.target.split(['#', '|']).next().unwrap_or_default();
            let kind = name
                .rsplit_once('.')
                .map(|(_, kind)| kind.to_ascii_lowercase());
            if kind.is_some_and(|kind| IMAGE_TYPES.contains(&kind.as_str())) {
                let bytes = self
                    .attachment(&link.target)
                    .and_then(|path| Self::read_file(&self.locate(&path, false)?, LARGEST));
                extras
                    .pictures
                    .insert(link.target.clone(), bytes.ok().flatten());
            } else {
                notes.push(link.target.clone());
            }
        }
        // Pictures that the client has read with the codecs of its system.
        for given in r["pictures"].as_array().into_iter().flatten() {
            let target = field(given, "target")?;
            if let Some(place) = extras.pictures.get_mut(target) {
                *place = Some(STANDARD.decode(field(given, "base64")?)?);
            }
        }
        for part in notes.chunks(8) {
            let request = json!({"op": "noteEmbeds", "path": path, "targets": part});
            let found = self.index_ops("noteEmbeds", &request)?;
            for note in found.as_array().into_iter().flatten() {
                let mut text = field(note, "text")?.to_owned();
                if note["truncated"] == true {
                    text.push('…');
                }
                let title = stem(field(note, "path")?).to_owned();
                extras
                    .notes
                    .insert(field(note, "target")?.to_owned(), (title, text));
            }
        }
        // A note without a file has a provisional path. Its first line will name it.
        let title = if self.locate(path, false).is_ok_and(|file| file.is_file()) {
            stem(path).to_owned()
        } else {
            crate::vault::naming::title(source).0.unwrap_or_default()
        };
        let title: String = title
            .chars()
            .map(|c| {
                if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                    ' '
                } else {
                    c
                }
            })
            .take(80)
            .collect();
        let title = Some(title.trim())
            .filter(|title| !title.is_empty())
            .unwrap_or(t("Untitled"));
        export(r, title, source, &doc, &extras)
    }
}
fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

/// Makes the PDF of a note. The client passes pictures that only the system can read.
fn export(r: &Value, title: &str, source: &str, doc: &Document, extras: &Extras) -> Result<Value> {
    fonts::add(
        r["fonts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|path| path.as_str().map(Into::into)),
    );
    let name = |key: &str| r[key].as_str().filter(|name| !name.trim().is_empty());
    let book = Book::new(name("font"), name("codeFont"));
    let size = match r["paper"].as_str() {
        Some("letter") => (612., 792.),
        _ => (595.28, 841.89),
    };
    let mut flow = Flow {
        book,
        pages: vec![Page::default()],
        marks: vec![],
        y: TOP,
        size,
        areas: vec![],
    };
    flow.note(source, doc, extras, SIDE, true);
    let count = flow.pages.len();
    for n in 0..count {
        let style = Style {
            size: 8.,
            color: MUTED,
            ..body()
        };
        let number = Piece::Text(format!("{} / {count}", n + 1), style);
        for line in lines(&mut flow.book, &[number], f32::MAX, f32::MAX) {
            let x = (size.0 - line.width) / 2.;
            flow.pages[n].line(line, x, size.1 - 38.);
        }
    }
    let about = About {
        title: title.to_owned(),
        language: if crate::i18n::use_japanese() {
            "ja"
        } else {
            "en"
        },
    };
    let pdf = page::write(flow.pages, flow.marks, &flow.book, size, about)?;
    let mut missing: Vec<_> = extras
        .pictures
        .iter()
        .filter(|(_, bytes)| {
            bytes
                .as_deref()
                .and_then(|b| picture(b, None, 100., 100.))
                .is_none()
        })
        .map(|(target, _)| target)
        .collect();
    missing.sort();
    Ok(
        json!({"pdf": STANDARD.encode(pdf), "name": format!("{title}.pdf"), "pages": count, "missing": missing, "unknown": flow.book.unknown()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_orientation_of_a_photo_is_read() {
        let mut jpeg = b"\xff\xd8\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        assert_eq!(turned(&jpeg), 6);
        jpeg.truncate(20);
        assert_eq!(turned(&jpeg), 1);
        assert_eq!(turned(b"\xff\xd8\xff\xda\0\0"), 1);
    }
}
