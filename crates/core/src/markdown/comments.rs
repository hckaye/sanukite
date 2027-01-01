//! `%%comments%%`, which the writer sees and a reader does not.
use super::Document;
use std::ops::Range;

/// The comments of a note with their signs. One that begins its line may go on over blank lines,
/// any other ends with its paragraph. Signs in code, formulas and addresses are none.
fn find(text: &str, doc: &Document) -> Vec<Range<usize>> {
    let mut taken: Vec<_> = doc
        .spans
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "code" | "link"))
        .map(|s| s.start..s.end)
        .chain(doc.math.iter().map(|m| m.start..m.end))
        .collect();
    taken.sort_by_key(|range| range.start);
    let taken_ranges = taken.clone();
    let mut taken = taken.into_iter().peekable();
    let mut reach = 0;
    let mut open: Option<(usize, bool)> = None;
    let html = markup(text, &taken_ranges);
    let mut found = vec![];
    for (at, _) in text.match_indices("%%") {
        while let Some(range) = taken.next_if(|range| range.start <= at) {
            reach = reach.max(range.end);
        }
        if at < reach {
            continue;
        }
        if html.iter().any(|range: &Range<usize>| range.contains(&at)) {
            continue;
        }
        match open.take() {
            Some((start, block)) if block || super::layout::blank(&text[start..at]).is_none() => {
                found.push(start..at + 2);
            }
            _ => open = Some((at, before(text, at).trim_matches(MARKS).is_empty())),
        }
    }
    for range in html {
        if !found
            .iter()
            .any(|c| c.start < range.end && range.start < c.end)
        {
            found.push(range);
        }
    }
    found.sort_by_key(|range| range.start);
    found
}

/// The comments of HTML, `<!-- like this -->`.
fn markup(text: &str, taken: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(at) = text[from..].find("<!--").map(|n| from + n) {
        let Some(end) = text[at + 4..].find("-->").map(|n| at + 4 + n + 3) else {
            break;
        };
        if taken.iter().any(|range| range.contains(&at)) {
            from = at + 4;
        } else {
            found.push(at..end);
            from = end;
        }
    }
    found
}

const MARKS: [char; 3] = [' ', '\t', '>'];

fn before(text: &str, at: usize) -> &str {
    &text[text[..at].rfind('\n').map_or(0, |n| n + 1)..at]
}

/// What a reading view leaves out for a comment. Lines that hold nothing else go as a whole, and
/// so do the blank lines after it where there is one before it already.
fn whole(text: &str, comment: &Range<usize>) -> Range<usize> {
    let lead = before(text, comment.start);
    let line = |at: usize| text[at..].find('\n').map_or(text.len(), |n| at + n + 1);
    let next = line(comment.end);
    if !lead.trim_matches(MARKS).is_empty() || !text[comment.end..next].trim().is_empty() {
        return comment.clone();
    }
    let start = comment.start - lead.len();
    let mut end = next;
    let above = text[..start].trim_end_matches('\n').len();
    if start == 0 || start - above > 1 {
        while end < text.len() && text[end..line(end)].trim().is_empty() {
            end = line(end);
        }
    }
    start..end
}

/// Tells the comments apart and takes everything out of the answer that stands in one.
pub(super) fn apart(text: &str, doc: &mut Document) {
    if !text.contains("%%") && !text.contains("<!--") {
        return;
    }
    let found = find(text, doc);
    if found.is_empty() {
        return;
    }
    let inside = |start: usize, end: usize| {
        let after = found.partition_point(|range| range.start <= start);
        after > 0 && end <= found[after - 1].end
    };
    doc.spans.retain(|s| !inside(s.start, s.end));
    doc.hidden.retain(|range| !inside(range.start, range.end));
    doc.headings.retain(|h| !inside(h.start, h.start + 1));
    doc.links.retain(|link| !inside(link.start, link.end));
    doc.web.retain(|web| !inside(web.start, web.end));
    doc.tables.retain(|table| !inside(table.start, table.end));
    doc.math.retain(|math| !inside(math.start, math.end));
    doc.embeds.retain(|embed| !inside(embed.start, embed.end));
    doc.entities
        .retain(|entity| !inside(entity.start, entity.end));
    doc.folds.retain(|fold| !inside(fold.start, fold.end));
    for cell in doc.tables.iter_mut().flat_map(|t| &mut t.rows).flatten() {
        if found
            .iter()
            .any(|c| cell.start <= c.start && c.end <= cell.end)
        {
            without(&mut cell.text);
            cell.pieces.iter_mut().for_each(|p| without(&mut p.text));
        }
    }
    for heading in &mut doc.headings {
        without(&mut heading.plain);
        heading.plain.truncate(heading.plain.trim_end().len());
    }
    for range in &found {
        let at = doc.spans.partition_point(|s| s.start < range.start);
        doc.spans.insert(
            at,
            super::Span {
                kind: "comment".to_owned(),
                start: range.start,
                end: range.end,
            },
        );
    }
    for range in found.iter().map(|range| whole(text, range)) {
        match doc.comments.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => doc.comments.push(range),
        }
    }
}

fn without(words: &mut String) {
    for (begin, close) in [("%%", "%%"), ("<!--", "-->")] {
        while let Some(start) = words.find(begin) {
            let inner = start + begin.len();
            let Some(end) = words[inner..].find(close) else {
                break;
            };
            words.replace_range(start..inner + end + close.len(), "");
        }
    }
}
