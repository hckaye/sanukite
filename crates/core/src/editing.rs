//! What a key or a command does to the Markdown around the caret, the same on every client.
//!
//! A client counts text in units of its own, so no offset passes through here. It hands over the
//! lines that the selection touches in three parts, and gets the three parts that take their
//! place. The middle one is the selection. A client may hand over more lines above and below. Only
//! Enter and Tab look at those, for a list or a table that the line belongs to.
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Lines {
    /// From the start of the first line to the selection.
    pub before: String,
    pub selected: String,
    /// From the selection to the end of the last line, without its line break.
    pub after: String,
}

impl Lines {
    fn new(
        before: impl Into<String>,
        selected: impl Into<String>,
        after: impl Into<String>,
    ) -> Self {
        Self {
            before: before.into(),
            selected: selected.into(),
            after: after.into(),
        }
    }
    fn all(&self) -> String {
        format!("{}{}{}", self.before, self.selected, self.after)
    }
}

// Quote marks and indentation, then a bullet or a number, then a box.
static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([ \t]*(?:>[ \t]?)*[ \t]*)(?:(?:([-*+])|([0-9]{1,9})([.)]))(?:[ \t]+|$)(\[[xX ]\](?:[ \t]+|$))?)?")
        .unwrap()
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})(?:[ \t]+|$)").unwrap());

/// `None` leaves the key or the text to the client.
pub fn edit(action: &str, lines: &Lines, tab: usize) -> Option<Lines> {
    let first = lines.before.rfind('\n').map_or(0, |at| at + 1);
    let last = lines.after.find('\n').unwrap_or(lines.after.len());
    let (above, before) = lines.before.split_at(first);
    let (after, below) = lines.after.split_at(last);
    let touched = Lines::new(before, lines.selected.as_str(), after);
    let next = match action {
        "enter" | "indent" | "outdent" if !lines.selected.contains('\n') => {
            table::step(action, above, &touched, below)
        }
        "rowAbove" | "rowBelow" | "rowDelete" | "columnBefore" | "columnAfter" | "columnDelete"
        | "alignLeft" | "alignCenter" | "alignRight" => {
            return table::change(action, above, &touched, below);
        }
        "lineUp" | "lineDown" => return shift(action == "lineUp", above, &touched, below),
        _ => None,
    };
    if next.is_some() {
        return next;
    }
    if matches!(action, "indent" | "outdent")
        && (action == "outdent" || !too_deep(above, &touched))
        && let Some(next) = renumbered(action, above, &touched, below, tab)
    {
        return Some(next);
    }
    let next = if action == "enter" {
        enter(above, &touched)?
    } else {
        change(action, above, &touched, tab)?
    };
    Some(Lines::new(
        above.to_owned() + &next.before,
        next.selected,
        next.after
            + &if action == "enter" {
                counted(&next.before, below)
            } else {
                below.into()
            },
    ))
}

/// Links to files or notes, one to a line, that are attached, pasted or dropped at the caret. They
/// never break the block that they meet: in a row of a table they stay in its cell, and after a
/// table, a fence, the properties or an embedded note they get a line of their own.
pub fn insert(lines: &Lines, links: &str) -> Lines {
    let all = lines.all();
    let at = lines.before.len();
    let caret = lines.selected.is_empty();
    // `gap` stands between what ends there and the links.
    let below =
        |end: usize, gap: &str| Lines::new(all[..end].to_owned() + gap + links, "", &all[end..]);
    let above = |start: usize| {
        Lines::new(
            all[..start].to_owned() + links,
            "",
            "\n".to_owned() + &all[start..],
        )
    };
    if caret
        && let Some((open, close)) = properties(&all)
        && (at <= open || close.contains(&at) || at == close.end)
    {
        return below(close.end, "\n");
    }
    if let Some(place) = table::landing(lines) {
        return match place {
            table::Landing::Below(end, gap) => below(end, &gap),
            table::Landing::Cell(from, to, space) => {
                let links = links.split('\n').map(table::escaped).collect::<Vec<_>>();
                let space = if space { " " } else { "" };
                Lines::new(
                    all[..from].to_owned() + space + &links.join(" "),
                    "",
                    &all[to..],
                )
            }
        };
    }
    let start = lines.before.rfind('\n').map_or(0, |n| n + 1);
    let end = at + lines.after.find('\n').unwrap_or(lines.after.len());
    if caret {
        let line = &all[start..end];
        let text = line.trim_start_matches([' ', '\t', '>']);
        let fence = text.starts_with("~~~")
            || text.starts_with("```") && !text[3..].trim_start_matches('`').contains('`');
        let embed = text
            .trim_end()
            .strip_prefix("![[")
            .and_then(|text| text.strip_suffix("]]"))
            .is_some_and(|name| !name.contains("[["));
        let lead = &line[..line.len() - text.len()];
        if fence || embed {
            if at <= start + lead.len() {
                return if at == start || lead.trim().is_empty() {
                    above(start)
                } else {
                    Lines::new(
                        all[..at].to_owned() + links,
                        "",
                        format!("\n{lead}{}", &all[at..]),
                    )
                };
            }
            if fence || at >= start + line.trim_end().len() {
                return below(end, &format!("\n{lead}"));
            }
        }
    }
    Lines::new(lines.before.clone() + links, "", lines.after.as_str())
}

// The end of the first line of the properties and the whole last one.
fn properties(text: &str) -> Option<(usize, Range<usize>)> {
    let open = text.find('\n')?;
    if text[..open].trim_end() != "---" {
        return None;
    }
    let mut start = open + 1;
    for line in text[start..].split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            return Some((open, start..start + line.trim_end_matches('\n').len()));
        }
        start += line.len();
    }
    None
}

// Items below a new item of a numbered list count on from it.
fn counted(before: &str, below: &str) -> String {
    let new = before.rsplit('\n').next().unwrap_or("");
    let number = |line: &str| -> Option<(String, u64, Range<usize>)> {
        let found = MARKER.captures(line)?;
        let digits = found.get(3)?;
        let lead = found.get(1).map_or("", |m| m.as_str());
        Some((
            lead.to_owned(),
            digits.as_str().parse().ok()?,
            digits.range(),
        ))
    };
    let Some((lead, mut last, _)) = number(new) else {
        return below.to_owned();
    };
    let mut out = String::new();
    let mut lines = below.split_inclusive('\n');
    for line in lines.by_ref() {
        match number(line) {
            Some((around, count, digits)) if around == lead && count == last => {
                last += 1;
                out += &line[..digits.start];
                out += &format!("{last:0width$}", width = digits.len());
                out += &line[digits.end..];
            }
            _ if line.trim_matches(['\r', '\n']).is_empty()
                || line.starts_with(&lead) && line[lead.len()..].starts_with([' ', '\t']) =>
            {
                out += line;
            }
            _ => {
                out += line;
                break;
            }
        }
    }
    lines.for_each(|line| out += line);
    out
}

/// The marker of a numbered item: its indentation, its number and where the number stands.
fn numbered(line: &str) -> Option<(&str, u64, Range<usize>)> {
    let found = MARKER.captures(line)?;
    let digits = found.get(3)?;
    let lead = found.get(1).map_or("", |m| m.as_str());
    Some((lead, digits.as_str().parse().ok()?, digits.range()))
}

// A numbered item that changes its level gets the number that is next there, and the items it
// leaves close up.
fn renumbered(action: &str, above: &str, lines: &Lines, below: &str, tab: usize) -> Option<Lines> {
    if lines.selected.contains('\n') {
        return None;
    }
    let whole = lines.all();
    let (lead, old, _) = numbered(&whole)?;
    let next = indent(lines, tab.clamp(1, 8), action == "outdent")?;
    let text = next.all();
    let (level, _, digits) = numbered(&text)?;
    // The item before it on the new level.
    let mut number = 1;
    for line in above.lines().rev() {
        let around = MARKER.captures(line)?;
        let around = around.get(1).map_or("", |m| m.as_str());
        if around.len() < level.len() && !line.trim().is_empty() {
            break;
        }
        if around == level {
            number = numbered(line).map_or(1, |(_, count, _)| count + 1);
            break;
        }
    }
    let number = number.to_string();
    let shifted = |part: &str, from: usize| -> String {
        // The number stands before the caret, or the caret stands in front of the item.
        let place = digits.start.wrapping_sub(from)..digits.end.wrapping_sub(from);
        match part.get(place.clone()) {
            Some(_) if place.end <= part.len() => {
                format!("{}{number}{}", &part[..place.start], &part[place.end..])
            }
            _ => part.to_owned(),
        }
    };
    let split = next.before.len();
    let (before, after) = if digits.end <= split {
        (shifted(&next.before, 0), next.after.clone())
    } else {
        (
            next.before.clone(),
            shifted(&next.after, split + next.selected.len()),
        )
    };
    // The items after it on the level it leaves. Below an item that goes out they are its own now.
    let gone = if action == "outdent" { old } else { 1 };
    let mut out = String::new();
    let mut expected = old + 1;
    let mut open = true;
    for line in below.split_inclusive('\n') {
        match numbered(line) {
            Some((around, count, digits)) if open && around == lead && count == expected => {
                out += &line[..digits.start];
                out += &(count - gone).to_string();
                out += &line[digits.end..];
                expected += 1;
            }
            _ => {
                let inside = line.trim_matches(['\r', '\n']).is_empty()
                    || line.starts_with(lead) && line[lead.len()..].starts_with([' ', '\t']);
                open &= inside;
                out += line;
            }
        }
    }
    let out = if action == "outdent" {
        counted(&format!("{before}{}{after}", next.selected), &out)
    } else {
        out
    };
    Some(Lines::new(
        above.to_owned() + &before,
        next.selected,
        after + &out,
    ))
}

// Changes the place of whole lines with the line above or below them.
fn shift(up: bool, above: &str, lines: &Lines, below: &str) -> Option<Lines> {
    let mut own = lines.clone();
    let swap = |own: &mut Lines, other: &str| -> String {
        // Two items of one list keep the numbers of their places.
        let text = own.all();
        let (Some((a, _, mine)), Some((b, _, theirs))) = (numbered(&text), numbered(other)) else {
            return other.to_owned();
        };
        if a != b || text.contains('\n') {
            return other.to_owned();
        }
        let number = other[theirs.clone()].to_owned();
        let next = format!(
            "{}{}{}",
            &other[..theirs.start],
            &text[mine.clone()],
            &other[theirs.end..]
        );
        // The caret can stand on either side of the number.
        let mut from = 0;
        for part in [&mut own.before, &mut own.selected, &mut own.after] {
            let to = from + part.len();
            if from <= mine.start && mine.end <= to {
                part.replace_range(mine.start - from..mine.end - from, &number);
                return next;
            }
            from = to;
        }
        other.to_owned()
    };
    if up {
        let kept = above.strip_suffix('\n')?;
        let from = kept.rfind('\n').map_or(0, |at| at + 1);
        let other = swap(&mut own, &kept[from..]);
        Some(Lines::new(
            kept[..from].to_owned() + &own.before,
            own.selected,
            format!("{}\n{other}{below}", own.after),
        ))
    } else {
        let rest = below.strip_prefix('\n')?;
        let end = rest.find('\n').unwrap_or(rest.len());
        let other = swap(&mut own, &rest[..end]);
        Some(Lines::new(
            format!("{above}{other}\n{}", own.before),
            own.selected,
            own.after + &rest[end..],
        ))
    }
}

fn change(action: &str, above: &str, lines: &Lines, tab: usize) -> Option<Lines> {
    let level = |n: usize| Some(line_style(lines, Style::Heading(n)));
    match action {
        // Deeper than one level below the item above it, an item would turn into code.
        "indent" if too_deep(above, lines) => Some(lines.clone()),
        "indent" => indent(lines, tab.clamp(1, 8), false),
        "outdent" => indent(lines, tab.clamp(1, 8), true),
        "bold" => Some(wrap(lines, '*', 2)),
        "italic" => Some(wrap(lines, '*', 1)),
        "strike" => Some(wrap(lines, '~', 2)),
        "code" => Some(wrap(lines, '`', 1)),
        "heading1" => level(1),
        "heading2" => level(2),
        "heading3" => level(3),
        "text" => level(0),
        "bullets" => Some(line_style(lines, Style::Bullet)),
        "numbers" => Some(line_style(lines, Style::Number)),
        "tasks" => Some(line_style(lines, Style::Task)),
        "quote" => Some(line_style(lines, Style::Quote)),
        "codeblock" => Some(code_block(lines)),
        "rule" => Some(block_below(lines, "---\n", "", "")),
        "table" => Some(block_below(
            lines,
            "| ",
            "",
            " |  |\n| --- | --- |\n|  |  |",
        )),
        "weblink" => Some(web_link(lines)),
        _ => None,
    }
}

// Enter goes on with a list or a quote, and ends it on a line that has nothing but the marker.
fn enter(above: &str, lines: &Lines) -> Option<Lines> {
    if !lines.selected.is_empty() {
        return None;
    }
    let found = MARKER.captures(&lines.before)?;
    let whole = found.get(0)?.as_str();
    let lead = found.get(1).map_or("", |m| m.as_str());
    let item = found.get(2).is_some() || found.get(3).is_some();
    if !item && !lead.contains('>') {
        return None;
    }
    if lines.before[whole.len()..].trim().is_empty() && lines.after.trim().is_empty() {
        // An item inside another goes one level up. One inside a quote leaves the list first, and
        // the quote with the next Enter.
        if item && let Some(next) = parent(above, lead) {
            return Some(Lines::new(next, "", ""));
        }
        let kept = if item {
            lead
        } else {
            &lead[..lead.rfind('>').unwrap_or(0)]
        };
        let kept = kept.trim_end_matches([' ', '\t']);
        // Text right below an item or a quote would still belong to it, so a line stays empty.
        let previous = above.lines().next_back().unwrap_or("");
        let apart = !previous.trim_matches([' ', '\t', '>']).is_empty();
        let gap = if apart {
            format!("{kept}\n")
        } else {
            String::new()
        };
        return Some(Lines::new(gap + kept + quote_gap(kept), "", ""));
    }
    Some(Lines::new(
        format!("{}\n{}", lines.before, following(&found)),
        "",
        lines.after.trim_start_matches([' ', '\t']),
    ))
}

// The marker of the item after this one.
fn following(found: &regex::Captures) -> String {
    let part = |n: usize| found.get(n).map(|m| m.as_str());
    let mut next = part(1).unwrap_or("").to_owned();
    if let Some(bullet) = part(2) {
        next.push_str(bullet);
        next.push(' ');
    } else if let (Some(number), Some(mark)) = (part(3), part(4)) {
        let count: u64 = number.parse().unwrap_or(0) + 1;
        next.push_str(&format!("{count:0width$}{mark} ", width = number.len()));
    }
    if part(5).is_some() {
        next.push_str("[ ] ");
    }
    next
}

// The next item of the list around the one with this indentation.
fn parent(above: &str, lead: &str) -> Option<String> {
    let quoted = lead.rfind('>').map_or(0, |at| at + 1);
    let width = |lead: &str| -> usize {
        let column = |c| if c == '\t' { 4 } else { 1 };
        lead[lead.rfind('>').map_or(0, |at| at + 1)..]
            .chars()
            .map(column)
            .sum()
    };
    let marks = |lead: &str| lead.bytes().filter(|b| *b == b'>').count();
    // One space after a quote mark belongs to the mark.
    if width(lead) <= usize::from(quoted > 0) {
        return None;
    }
    for line in above.lines().rev() {
        let found = MARKER.captures(line)?;
        let around = found.get(1).map_or("", |m| m.as_str());
        if marks(around) != marks(lead) {
            return None;
        }
        let item = found.get(2).is_some() || found.get(3).is_some();
        if width(around) < width(lead) && !line[around.len()..].trim().is_empty() {
            return item.then(|| following(&found));
        }
    }
    None
}

// The space after a quote mark stays when the line ends in one.
fn quote_gap(lead: &str) -> &'static str {
    if lead.trim_end().ends_with('>') {
        " "
    } else {
        ""
    }
}

fn too_deep(above: &str, lines: &Lines) -> bool {
    let text = lines.all();
    let item = |line: &str| -> Option<usize> {
        let found = MARKER.captures(line)?;
        found.get(2).or(found.get(3))?;
        let lead = found.get(1).map_or("", |m| m.as_str());
        Some(lead.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum())
    };
    let Some(own) = text.lines().next().and_then(item) else {
        return false;
    };
    let near = above
        .lines()
        .rev()
        .take_while(|line| !line.trim_matches([' ', '\t', '>']).is_empty());
    near.into_iter().find_map(item).is_none_or(|up| own > up)
}

fn indent(lines: &Lines, tab: usize, less: bool) -> Option<Lines> {
    let item = MARKER
        .captures(&lines.before)
        .is_some_and(|m| m.get(2).is_some() || m.get(3).is_some());
    if !less && lines.selected.is_empty() && !item {
        let column = lines.before.chars().count();
        let gap = " ".repeat(tab - column % tab);
        return Some(Lines::new(
            lines.before.clone() + &gap,
            "",
            lines.after.clone(),
        ));
    }
    let next = each_line(lines, |line, _| {
        if !less {
            return (0, " ".repeat(tab));
        }
        let drop = if line.starts_with('\t') {
            1
        } else {
            line.bytes().take(tab).take_while(|b| *b == b' ').count()
        };
        (drop, String::new())
    });
    (next != *lines).then_some(next)
}

// Puts a marker around the selection or takes it away. Stars of bold and italic text touch each
// other, so their number tells which of the two is there.
fn wrap(lines: &Lines, mark: char, width: usize) -> Lines {
    let marker = String::from(mark).repeat(width);
    let present = |run: usize| {
        if mark != '*' {
            run >= width
        } else if width == 2 {
            run >= 2
        } else {
            run % 2 == 1
        }
    };
    let ends = |text: &str| text.chars().rev().take_while(|c| *c == mark).count();
    let starts = |text: &str| text.chars().take_while(|c| *c == mark).count();
    let Lines {
        before,
        selected,
        after,
    } = lines;
    if selected.is_empty() {
        // Inside a word it is about the word, and the caret keeps its place.
        let letter = |c: &char| c.is_alphanumeric() && (*c as u32) < 0x2E80;
        let left: usize = before
            .chars()
            .rev()
            .take_while(letter)
            .map(char::len_utf8)
            .sum();
        let right: usize = after.chars().take_while(letter).map(char::len_utf8).sum();
        if left > 0 && right > 0 {
            let (lead, start) = before.split_at(before.len() - left);
            let (end, tail) = after.split_at(right);
            let next = wrap(
                &Lines::new(lead, format!("{start}{end}"), tail),
                mark,
                width,
            );
            return Lines::new(next.before + start, "", end.to_owned() + &next.after);
        }
        // At the end of bold text the next text is plain again.
        let mut open = false;
        let mut runs = before.chars().peekable();
        while let Some(c) = runs.next() {
            if c == mark {
                let mut run = 1;
                while runs.next_if_eq(&mark).is_some() {
                    run += 1;
                }
                // Marks at the caret surround nothing yet.
                open ^= present(run) && runs.peek().is_some();
            }
        }
        if open && !before.ends_with([mark, ' ', '\t']) && present(starts(after)) {
            let (closing, rest) = after.split_at(width);
            return Lines::new(before.to_owned() + closing, "", rest);
        }
    }
    if present(ends(before).min(starts(after))) {
        return Lines::new(
            &before[..before.len() - width],
            selected.as_str(),
            &after[width..],
        );
    }
    let inner = starts(selected).min(ends(selected));
    if selected.len() > width * 2 && inner * 2 < selected.chars().count() && present(inner) {
        return Lines::new(
            before.as_str(),
            &selected[width..selected.len() - width],
            after.as_str(),
        );
    }
    // Markdown takes no marker beside a space for the end of bold text.
    let text = selected.trim();
    let from = selected.len() - selected.trim_start().len();
    let (lead, tail) = if text.is_empty() {
        ("", "")
    } else {
        (&selected[..from], &selected[from + text.len()..])
    };
    let text = if text.is_empty() { selected } else { text };
    Lines::new(
        format!("{before}{lead}{marker}"),
        text,
        format!("{marker}{tail}{after}"),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// Level 0 is plain text.
    Heading(usize),
    Bullet,
    Number,
    Task,
    Quote,
}

// The indentation of a line, and the marker after it with what it is.
fn marker(line: &str) -> (usize, usize, Option<Style>) {
    let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[lead..];
    if let Some(found) = HEADING.captures(rest) {
        return (lead, found[0].len(), Some(Style::Heading(found[1].len())));
    }
    if rest.starts_with('>') {
        let gap = usize::from(rest[1..].starts_with(' '));
        return (lead, 1 + gap, Some(Style::Quote));
    }
    let Some(found) = MARKER.captures(rest) else {
        return (lead, 0, None);
    };
    let style = if found.get(5).is_some() {
        Style::Task
    } else if found.get(3).is_some() {
        Style::Number
    } else if found.get(2).is_some() {
        Style::Bullet
    } else {
        return (lead, 0, None);
    };
    (lead, found[0].len(), Some(style))
}

// Gives every line of the block this style, or takes it away where all of them have it.
fn line_style(lines: &Lines, style: Style) -> Lines {
    let text = lines.all();
    let several = text.contains('\n');
    let skip = |line: &str| several && line.trim().is_empty();
    let remove = style != Style::Heading(0)
        && text
            .split('\n')
            .filter(|line| !skip(line))
            .all(|line| marker(line).2 == Some(style));
    let mut number = 0;
    each_line(lines, |line, _| {
        let (lead, width, old) = marker(line);
        if skip(line) {
            return (0, String::new());
        }
        // A quote goes around what the line already is.
        let around = style == Style::Quote && old != Some(Style::Quote);
        let dropped = if around { lead } else { lead + width };
        let indentation = &line[..lead];
        let next = match style {
            _ if remove => String::new(),
            Style::Heading(level) if level > 0 => "#".repeat(level) + " ",
            Style::Heading(_) => String::new(),
            Style::Bullet => "- ".to_owned(),
            Style::Task => "- [ ] ".to_owned(),
            Style::Quote => "> ".to_owned(),
            Style::Number => {
                number += 1;
                format!("{number}. ")
            }
        };
        (dropped, indentation.to_owned() + &next)
    })
}

// Replaces the first bytes of every line. The selection keeps its place in the text.
fn each_line(lines: &Lines, mut change: impl FnMut(&str, usize) -> (usize, String)) -> Lines {
    let text = lines.all();
    let from = lines.before.len();
    let to = from + lines.selected.len();
    let mut next = String::with_capacity(text.len() + 16);
    let (mut start, mut end) = (0, 0);
    let mut at = 0;
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            next.push('\n');
        }
        let (dropped, lead) = change(line, index);
        let base = next.len();
        let place = |offset: usize| base + lead.len() + offset.saturating_sub(at + dropped);
        let inside = at..=at + line.len();
        if inside.contains(&from) {
            start = place(from);
        }
        if inside.contains(&to) {
            end = place(to);
        }
        next.push_str(&lead);
        next.push_str(&line[dropped..]);
        at += line.len() + 1;
    }
    let end = end.max(start);
    Lines::new(&next[..start], &next[start..end], &next[end..])
}

fn code_block(lines: &Lines) -> Lines {
    let text = lines.all();
    // A fence is longer than any other in the text that it surrounds.
    let longest = text
        .split('\n')
        .map(|line| line.trim_start().bytes().take_while(|b| *b == b'`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    Lines::new(
        format!("{fence}\n{}", lines.before),
        lines.selected.as_str(),
        format!("{}\n{fence}", lines.after),
    )
}

// A block that is a paragraph of its own. It takes an empty line, or goes below the last one.
fn block_below(lines: &Lines, before: &str, selected: &str, after: &str) -> Lines {
    let text = lines.all();
    let lead = if text.trim().is_empty() {
        String::new()
    } else {
        text + "\n\n"
    };
    Lines::new(lead + before, selected, after)
}

fn web_link(lines: &Lines) -> Lines {
    let text = lines.selected.trim();
    let address = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| text.starts_with(scheme))
        && !text.contains(char::is_whitespace);
    if text.is_empty() || address {
        Lines::new(
            format!("{}[", lines.before),
            "",
            format!("]({text}){}", lines.after),
        )
    } else {
        Lines::new(
            format!("{}[{}](", lines.before, lines.selected),
            "",
            format!("){}", lines.after),
        )
    }
}

/// Tab and Enter inside a table go from cell to cell and add a row at its end.
mod table {
    use super::{LazyLock, Lines, Regex};
    use std::ops::Range;

    static DIVIDER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[ \t]*\|?([ \t]*:?-+:?[ \t]*\|?)+$").unwrap());

    // The quote marks and the indentation in front of a row.
    fn lead(line: &str) -> usize {
        line.len() - line.trim_start_matches([' ', '\t', '>']).len()
    }

    fn pipes(line: &str) -> Vec<usize> {
        let mut escaped = false;
        let mut found = vec![];
        for (at, byte) in line.bytes().enumerate() {
            if byte == b'|' && !escaped {
                found.push(at);
            }
            escaped = byte == b'\\' && !escaped;
        }
        found
    }

    fn divides(line: &str) -> bool {
        line.contains('|') && DIVIDER.is_match(&line[lead(line)..])
    }

    // What stands in each cell, without the spaces around it.
    fn cells(line: &str) -> Vec<Range<usize>> {
        let mut edges = pipes(line);
        let from = lead(line);
        if edges.first() != Some(&from) {
            edges.insert(0, from.wrapping_sub(1));
        }
        if !line.trim_end().ends_with('|') || edges.last() != Some(&(line.trim_end().len() - 1)) {
            edges.push(line.len());
        }
        let cell = |edge: &[usize]| {
            let (start, end) = (edge[0].wrapping_add(1), edge[1]);
            let text = &line[start..end];
            let content = text.trim();
            if content.is_empty() {
                let caret = start + usize::from(text.len() > 1);
                return caret..caret;
            }
            let start = start + text.len() - text.trim_start().len();
            start..start + content.len()
        };
        edges.windows(2).map(cell).collect()
    }

    /// The cells of a row as they are written, without the bars. A row with more cells than the
    /// table has columns keeps what is too much in its last one.
    fn parts(line: &str, columns: usize) -> Vec<String> {
        let mut edges = pipes(line);
        let from = lead(line);
        let end = line.trim_end().len();
        if edges.first() == Some(&from) {
            edges.remove(0);
        }
        if edges.last() == Some(&end.saturating_sub(1)) {
            edges.pop();
        }
        let mut start = from + usize::from(line[from..].starts_with('|'));
        let mut found = vec![];
        for edge in edges.into_iter().take(columns - 1) {
            found.push(line[start..edge].trim().to_owned());
            start = edge + 1;
        }
        let last = if line[..end].ends_with('|') && !line[..end].ends_with("\\|") {
            end - 1
        } else {
            end
        };
        found.push(line[start.min(last)..last].trim().to_owned());
        found
    }

    pub enum Landing {
        /// Below the table that ends here, after this gap.
        Below(usize, String),
        /// In a cell, in the place of this text, perhaps with a space before it.
        Cell(usize, usize, bool),
    }

    /// A bar in a link would end its cell.
    pub fn escaped(link: &str) -> String {
        let mut text = link.to_owned();
        for at in pipes(link).into_iter().rev() {
            text.insert(at, '\\');
        }
        text
    }

    /// Where links go that are put into a table or right below it.
    pub fn landing(lines: &Lines) -> Option<Landing> {
        let all = lines.all();
        let (from, to) = (
            lines.before.len(),
            lines.before.len() + lines.selected.len(),
        );
        if lines.selected.contains('\n') {
            return None;
        }
        let start = all[..from].rfind('\n').map_or(0, |n| n + 1);
        let end = all[to..].find('\n').map_or(all.len(), |n| to + n);
        let line = &all[start..end];
        let row = |line: &&str| !pipes(line).is_empty();
        let upper: Vec<&str> = all[..start].lines().rev().take_while(row).collect();
        let lower: Vec<&str> = all[end..].split('\n').skip(1).take_while(row).collect();
        let gap = |line: &str| {
            let lead = &line[..lead(line)];
            format!("\n{}\n{lead}", lead.trim_end())
        };
        if pipes(line).is_empty() {
            // An empty line right below a table: another one keeps the links out of it.
            let last = upper.first()?;
            let ends =
                line[lead(line)..].is_empty() && upper.iter().rev().skip(1).any(|row| divides(row));
            return ends.then(|| Landing::Below(end, format!("\n{}", &last[..lead(last)])));
        }
        let mut rows: Vec<&str> = upper.iter().rev().copied().collect();
        let mut at = rows.len();
        rows.push(line);
        rows.extend(&lower);
        let skipped = rows.iter().skip(1).position(|line| divides(line))?;
        at = at.checked_sub(skipped)?;
        let edges = pipes(line);
        let found = cells(line);
        let (first, last) = (found.first()?, found.last()?);
        let (caret, trimmed) = (from - start, line.trim_end().len());
        let after = edges.last() == Some(&(trimmed - 1)) && caret >= trimmed;
        let bottom = end + lower.iter().map(|line| line.len() + 1).sum::<usize>();
        if from == to && (at == 1 || after && lower.is_empty()) {
            return Some(Landing::Below(bottom, gap(line)));
        }
        if from == to && after {
            return Some(Landing::Cell(
                start + last.end,
                start + last.end,
                !last.is_empty(),
            ));
        }
        if from == to && edges[0] == lead(line) && caret <= edges[0] {
            return Some(Landing::Cell(
                start + first.start,
                start + first.start,
                false,
            ));
        }
        // Words that end a cell, and links after them, keep a space between them.
        let words = found.iter().find(|cell| {
            from == to
                && !cell.is_empty()
                && cell.end <= caret
                && line[cell.end..caret].trim().is_empty()
        });
        Some(match words {
            Some(words) => Landing::Cell(start + words.end, start + words.end, true),
            None => Landing::Cell(from, to, false),
        })
    }

    /// Adds, removes and aligns rows and columns around the caret.
    pub fn change(action: &str, above: &str, touched: &Lines, below: &str) -> Option<Lines> {
        let line = touched.all();
        if line.contains('\n') || pipes(&line).is_empty() {
            return None;
        }
        let row = |line: &&str| !pipes(line).is_empty();
        let upper: Vec<&str> = above.lines().rev().take_while(row).collect();
        let lower: Vec<&str> = below.split('\n').skip(1).take_while(row).collect();
        let mut rows: Vec<&str> = upper.iter().rev().copied().collect();
        let mut at = rows.len();
        rows.push(&line);
        rows.extend(&lower);
        let skipped = rows.iter().skip(1).position(|line| divides(line))?;
        rows.drain(..skipped);
        at = at.checked_sub(skipped)?;
        let head: usize = rows[..at].iter().map(|line| line.len() + 1).sum();
        let tail: usize = lower.iter().map(|line| line.len() + 1).sum();
        let edges = pipes(&line);
        let inner = usize::from(edges[0] == lead(&line));
        let caret = touched.before.len();
        let column = edges
            .iter()
            .skip(inner)
            .filter(|edge| **edge < caret)
            .count();
        let place = line[..lead(&line)].to_owned();
        let count = parts(rows[1], usize::MAX).len().max(1);
        let mut grid: Vec<Vec<String>> = rows.iter().map(|line| parts(line, count)).collect();
        for (n, row) in grid.iter_mut().enumerate() {
            row.resize(count, if n == 1 { "---".into() } else { String::new() });
        }
        let mut column = column.min(count - 1);
        match action {
            "rowAbove" | "rowBelow" => {
                // Nothing stands above the heading or between it and its line.
                let next = if action == "rowAbove" { at } else { at + 1 };
                at = next.max(2);
                grid.insert(at.min(grid.len()), vec![String::new(); count]);
                column = 0;
            }
            "rowDelete" => {
                if at < 2 {
                    return None;
                }
                grid.remove(at);
                at = at.min(grid.len() - 1);
                if at == 1 {
                    at = 0;
                }
            }
            "columnBefore" | "columnAfter" => {
                column += usize::from(action == "columnAfter");
                for (n, row) in grid.iter_mut().enumerate() {
                    row.insert(column, if n == 1 { "---".into() } else { String::new() });
                }
            }
            "columnDelete" => {
                if count == 1 {
                    return None;
                }
                for row in &mut grid {
                    row.remove(column);
                }
                column = column.min(count - 2);
            }
            _ => {
                let line = match action {
                    "alignCenter" => ":-:",
                    "alignRight" => "--:",
                    _ => "---",
                };
                grid[1][column] = line.into();
            }
        }
        if at == 1 {
            at = 0;
        }
        let write = |row: &[String]| {
            let cells: Vec<_> = row
                .iter()
                .map(|cell| {
                    if cell.is_empty() {
                        "  ".to_owned()
                    } else {
                        format!(" {cell} ")
                    }
                })
                .collect();
            format!("{place}|{}|", cells.join("|"))
        };
        let mut before = above[..above.len() - head].to_owned();
        for row in &grid[..at] {
            before += &write(row);
            before.push('\n');
        }
        let whole = write(&grid[at]);
        let cell = cells(&whole).get(column)?.clone();
        before += &whole[..cell.end];
        let mut after = whole[cell.end..].to_owned();
        for row in &grid[at + 1..] {
            after.push('\n');
            after += &write(row);
        }
        after += &below[tail..];
        Some(Lines::new(before, "", after))
    }

    pub fn step(action: &str, above: &str, touched: &Lines, below: &str) -> Option<Lines> {
        let line = touched.all();
        if pipes(&line).is_empty() {
            return None;
        }
        // The rows around this one, without the text that stands before and after the table.
        let row = |line: &&str| !pipes(line).is_empty();
        let upper: Vec<&str> = above.lines().rev().take_while(row).collect();
        let lower: Vec<&str> = below.split('\n').skip(1).take_while(row).collect();
        let mut rows: Vec<String> = upper.iter().rev().map(|line| line.to_string()).collect();
        let mut at = rows.len();
        rows.push(line);
        rows.extend(lower.iter().map(|line| line.to_string()));
        let divider = rows.iter().skip(1).position(|line| divides(line))? + 1;
        rows.drain(..divider - 1);
        let skipped = divider - 1;
        at = at.checked_sub(skipped)?;
        let head: usize = upper
            .iter()
            .rev()
            .skip(skipped)
            .map(|line| line.len() + 1)
            .sum();
        let mut before = above[..above.len() - head].to_owned();
        let tail: usize = lower.iter().map(|line| line.len() + 1).sum();

        let caret = touched.before.len() + touched.selected.len();
        let edges = pipes(&rows[at]);
        let closed = edges.last() == Some(&rows[at].trim_end().len().saturating_sub(1));
        if action == "enter"
            && (caret <= edges[0] && lead(&rows[at]) == edges[0]
                || closed && edges.last().is_some_and(|last| caret > *last))
        {
            // Before or after the row, Enter writes a line as anywhere else.
            return None;
        }
        let inner = usize::from(edges[0] == lead(&rows[at]));
        let column = edges
            .iter()
            .skip(inner)
            .filter(|edge| **edge < caret)
            .count();
        // A line with one bar alone has no cell.
        if rows.iter().any(|row| cells(row).is_empty()) {
            return None;
        }
        let count = cells(&rows[at]).len();
        let column = column.min(count - 1);
        let body = |row: usize| if row == 1 { 2 } else { row };
        let (row, column) = match action {
            "outdent" if at == 1 => (0, cells(&rows[0]).len() - 1),
            "outdent" if column > 0 => (at, column - 1),
            "outdent" if at == 0 => (0, 0),
            "outdent" => {
                let row = if at == 2 { 0 } else { at - 1 };
                (row, cells(&rows[row]).len() - 1)
            }
            "indent" if at != 1 && column + 1 < count => (at, column + 1),
            "indent" => (body(at + 1), 0),
            // Enter on a last row without text ends the table.
            _ if at > 1 && at + 1 == rows.len() && cells(&rows[at]).iter().all(Range::is_empty) => {
                let lead = rows[at][..lead(&rows[at])].trim_end().to_owned();
                let gap = if lead.is_empty() { "" } else { " " };
                rows.truncate(at);
                for line in rows {
                    before += &line;
                    before.push('\n');
                }
                let below = &below[tail..];
                return Some(Lines::new(
                    format!("{before}{lead}\n{lead}{gap}"),
                    "",
                    below,
                ));
            }
            _ if body(at + 1) == rows.len() => (rows.len(), 0),
            _ => (body(at + 1), column),
        };
        if row == rows.len() {
            let lead = &rows[1][..lead(&rows[1])];
            let columns = cells(&rows[1]).len();
            rows.push(format!("{lead}|{}", "  |".repeat(columns)));
        }
        let found = cells(&rows[row]);
        let cell = found.get(column).or(found.last())?.clone();
        for line in &rows[..row] {
            before += line;
            before.push('\n');
        }
        let line = &rows[row];
        before += &line[..cell.start];
        let mut after = line[cell.end..].to_owned();
        for line in &rows[row + 1..] {
            after.push('\n');
            after += line;
        }
        after += &below[tail..];
        Some(Lines::new(before, &line[cell], after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The bars stand around the selection, and one alone is the caret.
    fn parse(text: &str) -> Lines {
        let parts: Vec<_> = text.split('‸').collect();
        match parts[..] {
            [before, after] => Lines::new(before, "", after),
            [before, selected, after] => Lines::new(before, selected, after),
            _ => panic!("{text}"),
        }
    }
    fn show(lines: Lines) -> String {
        if lines.selected.is_empty() {
            format!("{}‸{}", lines.before, lines.after)
        } else {
            format!("{}‸{}‸{}", lines.before, lines.selected, lines.after)
        }
    }
    fn after(action: &str, text: &str) -> String {
        edit(action, &parse(text), 4).map_or("-".into(), show)
    }

    #[test]
    fn enter_goes_on_with_a_list_and_ends_an_empty_item() {
        for (from, to) in [
            ("- 牛乳‸", "- 牛乳\n- ‸"),
            ("  * a‸ b", "  * a\n  * ‸b"),
            ("9. 九‸", "9. 九\n10. ‸"),
            ("09) x‸", "09) x\n10) ‸"),
            ("- [x] 済み‸", "- [x] 済み\n- [ ] ‸"),
            ("> 引用‸", "> 引用\n> ‸"),
            ("> - a‸", "> - a\n> - ‸"),
            ("- ‸", "‸"),
            ("  - [ ] ‸", "‸"),
            ("> ‸", "‸"),
            ("> - ‸", "> ‸"),
            ("文章‸", "-"),
            ("  字下げ‸", "-"),
            ("- a‸b‸", "-"),
            // With the lines around it.
            ("- a\n- ‸\n- b", "- a\n\n‸\n- b"),
            ("- a\n\n- ‸", "- a\n\n‸"),
            ("- a\n  - b\n  - ‸", "- a\n  - b\n- ‸"),
            ("2. a\n    - [x] b\n    - [ ] ‸", "2. a\n    - [x] b\n3. ‸"),
            ("> 一\n> ‸", "> 一\n\n‸"),
            ("> - a\n> - ‸", "> - a\n>\n> ‸"),
            ("> - a\n>   - b\n>   - ‸", "> - a\n>   - b\n> - ‸"),
            ("> a\n>\n> ‸", "> a\n>\n‸"),
            ("前\n- a‸\n後", "前\n- a\n- ‸\n後"),
            ("2026年‸", "-"),
            (
                "1. a‸\n2. b\n   - c\n3. d\n前\n4. e",
                "1. a\n2. ‸\n3. b\n   - c\n4. d\n前\n4. e",
            ),
            ("1. a‸\n1. b", "1. a\n2. ‸\n1. b"),
            (
                "1. a\n    1. b\n    2. ‸\n2. c",
                "1. a\n    1. b\n2. ‸\n3. c",
            ),
        ] {
            assert_eq!(after("enter", from), to, "{from}");
        }
    }

    #[test]
    fn a_marker_goes_on_and_off_and_tells_bold_from_italic() {
        for (action, from, to) in [
            ("bold", "‸太字‸", "**‸太字‸**"),
            ("bold", "**‸太字‸**", "‸太字‸"),
            ("bold", "‸**太字**‸", "‸太字‸"),
            ("bold", "*‸a‸*", "***‸a‸***"),
            ("italic", "**‸a‸**", "***‸a‸***"),
            ("italic", "***‸a‸***", "**‸a‸**"),
            ("italic", "‸*a*‸", "‸a‸"),
            ("bold", "a‸ b ‸c", "a **‸b‸** c"),
            ("strike", "‸a‸", "~~‸a‸~~"),
            ("code", "x‸", "x`‸`"),
            ("code", "x`‸`", "x‸"),
            ("bold", "a **b‸** c", "a **b**‸ c"),
            ("italic", "*b‸*", "*b*‸"),
            ("bold", "**a** b‸**", "**a** b**‸****"),
            ("code", "`b‸`", "`b`‸"),
            ("bold", "a wo‸rd", "a **wo‸rd**"),
            ("bold", "a **wo‸rd**", "a wo‸rd"),
            ("bold", "太‸字", "太**‸**字"),
        ] {
            assert_eq!(after(action, from), to, "{action} {from}");
        }
    }

    #[test]
    fn a_line_style_replaces_the_one_before_and_goes_away_again() {
        for (action, from, to) in [
            ("heading2", "見‸出し", "## 見‸出し"),
            ("heading2", "# 見‸出し", "## 見‸出し"),
            ("heading2", "## 見‸出し", "見‸出し"),
            ("text", "### 見‸出し", "見‸出し"),
            ("bullets", "‸a\n\n  b‸", "- ‸a\n\n  - b‸"),
            ("bullets", "- ‸a\n- b‸", "‸a\nb‸"),
            ("numbers", "- ‸a\n- b‸", "1. ‸a\n2. b‸"),
            ("tasks", "- a‸", "- [ ] a‸"),
            ("tasks", "- [x] a‸", "a‸"),
            ("bullets", "- [ ] a‸", "- a‸"),
            ("quote", "- a‸", "> - a‸"),
            ("quote", "> - a‸", "- a‸"),
            ("bullets", "‸", "- ‸"),
        ] {
            assert_eq!(after(action, from), to, "{action} {from}");
        }
    }

    #[test]
    fn tab_moves_items_and_fills_up_to_a_stop_elsewhere() {
        for (action, from, to) in [
            ("indent", "- a‸", "- a‸"),
            ("indent", "- a\n- b‸", "- a\n    - b‸"),
            ("indent", "- a\n    - b‸", "- a\n    - b‸"),
            ("indent", "1. a\n文\n2. b‸", "1. a\n文\n    1. b‸"),
            (
                "indent",
                "1. a\n2. ‸b\n   - c\n3. d\n\n4. e",
                "1. a\n    1. ‸b\n   - c\n2. d\n\n3. e",
            ),
            (
                "indent",
                "1. a\n    1. b\n2. c‸\n3. d",
                "1. a\n    1. b\n    2. c‸\n2. d",
            ),
            (
                "outdent",
                "1. a\n    1. b\n    2. c‸\n2. d",
                "1. a\n    1. b\n2. c‸\n3. d",
            ),
            ("outdent", "1. a\n    1. b‸\n2. c", "1. a\n2. b‸\n3. c"),
            (
                "outdent",
                "1. a\n    1. b‸\n    2. c\n2. d",
                "1. a\n2. b‸\n    1. c\n3. d",
            ),
            ("lineUp", "a\nb‸c", "b‸c\na"),
            ("lineDown", "a‸\nb\nc", "b\na‸\nc"),
            ("lineDown", "1. a‸\n2. b\n3. c", "1. b\n2. a‸\n3. c"),
            ("lineDown", "‸1. a\n2. b", "1. b\n‸2. a"),
            ("lineUp", "1. a\n2. ‸b‸", "1. ‸b‸\n2. a"),
            ("lineUp", "0\n‸a\nb‸\nc", "‸a\nb‸\n0\nc"),
            ("lineUp", "a‸\nb", "-"),
            ("lineDown", "a\nb‸", "-"),
            ("outdent", "    - a‸", "- a‸"),
            ("outdent", "\t- a‸", "- a‸"),
            ("outdent", "- a‸", "-"),
            ("indent", "ab‸c", "ab  ‸c"),
            ("indent", "‸a\nb‸", "    ‸a\n    b‸"),
            ("indent", "x\n- a‸\ny", "x\n- a‸\ny"),
        ] {
            assert_eq!(after(action, from), to, "{action} {from}");
        }
    }

    #[test]
    fn a_table_gets_rows_and_columns() {
        let table = "前\n| a | b |\n| --- | :-: |\n| 1 | ‸2 |\n| 3 | \\| |\n後";
        let part = |text: &str| text.replace('/', "\n");
        for (action, to) in [
            (
                "rowAbove",
                "前/| a | b |/| --- | :-: |/| ‸ |  |/| 1 | 2 |/| 3 | \\| |/後",
            ),
            (
                "rowBelow",
                "前/| a | b |/| --- | :-: |/| 1 | 2 |/| ‸ |  |/| 3 | \\| |/後",
            ),
            ("rowDelete", "前/| a | b |/| --- | :-: |/| 3 | \\|‸ |/後"),
            (
                "columnBefore",
                "前/| a |  | b |/| --- | --- | :-: |/| 1 | ‸ | 2 |/| 3 |  | \\| |/後",
            ),
            (
                "columnAfter",
                "前/| a | b |  |/| --- | :-: | --- |/| 1 | 2 | ‸ |/| 3 | \\| |  |/後",
            ),
            ("columnDelete", "前/| a |/| --- |/| 1‸ |/| 3 |/後"),
            (
                "alignRight",
                "前/| a | b |/| --- | --: |/| 1 | 2‸ |/| 3 | \\| |/後",
            ),
        ] {
            assert_eq!(after(action, table), part(to), "{action}");
        }
        assert_eq!(
            after("rowAbove", "a|b‸\n-|-\n1|2"),
            "| a | b |\n| - | - |\n| ‸ |  |\n| 1 | 2 |"
        );
        assert_eq!(after("rowDelete", "| a‸ |\n|---|\n| 1 |"), "-");
        assert_eq!(after("columnDelete", "| a‸ |\n|---|\n| 1 |"), "-");
        assert_eq!(after("rowBelow", "文‸"), "-");
        // What is too much in a row is not lost.
        assert_eq!(
            after("rowBelow", "| a | b |\n|---|---|\n| 1‸ | [[海|波]] |"),
            "| a | b |\n| --- | --- |\n| 1 | [[海|波]] |\n| ‸ |  |"
        );
        assert_eq!(
            after("columnDelete", "| a‸ | b |\n|---|---|\n| 1 | 2 | 3 |"),
            "| b‸ |\n| --- |\n| 2 | 3 |"
        );
    }

    #[test]
    fn links_that_are_dropped_keep_the_block_that_they_meet() {
        let put = |text: &str, links: &str| show(insert(&parse(text), links));
        let table = "| a | b |\n|---|---|\n";
        for (text, links, expected) in [
            ("one‸ two", "![[1]]\n![[2]]", "one![[1]]\n![[2]]‸ two"),
            // In a cell.
            (
                "T| x‸ | y |",
                "![[1|60]]\n![[2]]",
                "T| x ![[1\\|60]] ![[2]]‸ | y |",
            ),
            ("T| x ‸| y |", "![[1]]", "T| x ![[1]]‸ | y |"),
            ("T| ‸ | y |", "![[1]]", "T| ![[1]]‸ | y |"),
            (
                "T| x | y |‸\n| z | |",
                "![[1]]",
                "T| x | y ![[1]]‸ |\n| z | |",
            ),
            ("T‸| x | y |", "![[1]]", "T| ![[1]]‸x | y |"),
            // Below it.
            (
                "T| x | y |‸",
                "![[1]]\n![[2]]",
                "T| x | y |\n\n![[1]]\n![[2]]‸",
            ),
            ("T| x | y |\n‸", "![[1]]", "T| x | y |\n\n![[1]]‸"),
            ("T| x | y |\n\n‸", "![[1]]", "T| x | y |\n\n![[1]]‸"),
            (
                "| a | b |\n|---|---|‸\n| x | y |\n\nend",
                "![[1]]",
                "T| x | y |\n\n![[1]]‸\n\nend",
            ),
            (
                "> | a |\n> |---|\n> | x |‸",
                "![[1]]",
                "> | a |\n> |---|\n> | x |\n>\n> ![[1]]‸",
            ),
            ("a | b‸", "![[1]]", "a | b![[1]]‸"),
            // Code, properties and embedded notes.
            ("```\nx\n```‸", "![[1]]", "```\nx\n```\n![[1]]‸"),
            ("‸```\nx\n```", "![[1]]", "![[1]]‸\n```\nx\n```"),
            ("```\nx‸\n```", "![[1]]", "```\nx![[1]]‸\n```"),
            ("---\nkey: 1\n---‸", "![[1]]", "---\nkey: 1\n---\n![[1]]‸"),
            (
                "‸---\nkey: 1\n---\n# T",
                "![[1]]",
                "---\nkey: 1\n---\n![[1]]‸\n# T",
            ),
            ("---\ncover: ‸\n---", "[[1]]", "---\ncover: [[1]]‸\n---"),
            ("![[note]]‸", "![[1]]", "![[note]]\n![[1]]‸"),
            ("‸![[note]]", "![[1]]", "![[1]]‸\n![[note]]"),
            ("see ![[note]]‸", "![[1]]", "see ![[note]]![[1]]‸"),
        ] {
            let full = |text: &str| match text.strip_prefix('T') {
                Some(rest) => table.to_owned() + rest,
                None => text.to_owned(),
            };
            assert_eq!(put(&full(text), links), full(expected), "{text}");
        }
    }

    #[test]
    fn blocks_and_links_leave_the_caret_where_writing_goes_on() {
        for (action, from, to) in [
            ("codeblock", "‸a\nb‸", "```\n‸a\nb‸\n```"),
            ("codeblock", "‸```\nb\n```‸", "````\n‸```\nb\n```‸\n````"),
            ("rule", "文‸", "文\n\n---\n‸"),
            ("rule", "‸", "---\n‸"),
            ("table", "‸", "| ‸ |  |\n| --- | --- |\n|  |  |"),
            ("weblink", "‸潮汐表‸を見る", "[潮汐表](‸)を見る"),
            (
                "weblink",
                "‸https://example.com/a‸",
                "[‸](https://example.com/a)",
            ),
        ] {
            assert_eq!(after(action, from), to, "{action} {from}");
        }
    }

    #[test]
    fn tab_and_enter_go_from_cell_to_cell() {
        let table = |rows: &str| format!("前\n| a | b |\n|---|:-:|\n{rows}");
        for (action, from, to) in [
            ("indent", "| 1‸ | 2 |\n\n後", "| 1 | ‸2‸ |\n\n後"),
            ("indent", "| 1 | ‸2‸ |\n| 3 | 4 |", "| 1 | 2 |\n| ‸3‸ | 4 |"),
            ("indent", "| 1 | 2‸ |\n\n後", "| 1 | 2 |\n| ‸ |  |\n\n後"),
            ("indent", "| a\\|b‸ |  |", "| a\\|b | ‸ |"),
            ("indent", "1‸ | 2", "1 | ‸2‸"),
            ("outdent", "| 1 | 2‸ |", "| ‸1‸ | 2 |"),
            ("outdent", "| 1 | 2 |\n| 3‸ | 4 |", "| 1 | ‸2‸ |\n| 3 | 4 |"),
            ("enter", "| 1 | 2‸ |\n| 3 | 4 |", "| 1 | 2 |\n| 3 | ‸4‸ |"),
            ("enter", "| 1 | 2‸ |", "| 1 | 2 |\n| ‸ |  |"),
            ("enter", "| 1 | 2 |\n|  | ‸ |\n\n後", "| 1 | 2 |\n\n‸\n\n後"),
            ("enter", "| 1 | 2 |‸", "-"),
            ("enter", "‸| 1 | 2 |", "-"),
        ] {
            let to = if to == "-" { to.into() } else { table(to) };
            assert_eq!(after(action, &table(from)), to, "{action} {from}");
        }
        for (action, from, to) in [
            (
                "indent",
                "| a | b‸ |\n|--|--|",
                "| a | b |\n|--|--|\n| ‸ |  |",
            ),
            ("outdent", "| a‸ | b |\n|--|--|", "| ‸a‸ | b |\n|--|--|"),
            (
                "outdent",
                "|a|b|\n|--|--|\n|c‸|d|",
                "|a|‸b‸|\n|--|--|\n|c|d|",
            ),
            (
                "indent",
                "> | a | b |\n> |--|--|\n> | c | d‸ |",
                "> | a | b |\n> |--|--|\n> | c | d |\n> | ‸ |  |",
            ),
            // No table without a line of dashes.
            ("indent", "a | b‸", "a | b   ‸"),
        ] {
            assert_eq!(after(action, from), to, "{action} {from}");
        }
    }
}
