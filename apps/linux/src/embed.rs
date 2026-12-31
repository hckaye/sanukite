//! The text of an embedded note as Pango markup. A card has one label or one layout, so everything
//! that the reading view draws with tags and widgets is said with the looks of characters here.
use super::*;
use crate::presentation::{CALLOUTS, Way, cell_markup};
use sanukite::markdown;

/// The ground of `==words==`: 42 % on a light page and 30 % on a dark one.
pub(crate) fn marker(dark: bool) -> &'static str {
    if dark { "#f5c5424d" } else { "#f5c5426b" }
}

/// The colours of the page that a card stands on.
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    pub link: &'static str,
    pub muted: &'static str,
    pub dark: bool,
}

/// What a click on the link of this number opens, and the text with its looks. A label follows
/// links by itself. A layout only shows them.
pub(crate) fn markup(text: &str, path: &str, ink: Ink, label: bool) -> (String, Vec<Way>) {
    let doc = markdown::layout_at(text, Some(path));
    let mut ways = vec![];
    let mut out = String::new();
    // Every place where something begins or ends.
    let mut edges = vec![0, text.len()];
    let shown = |kind: &str| !kind.starts_with("code-") && kind != "tag";
    for span in doc.spans.iter().filter(|s| shown(&s.kind)) {
        edges.extend([span.start, span.end]);
    }
    let mut unread: Vec<_> = doc.hidden.iter().chain(&doc.comments).collect();
    unread.sort_by_key(|part| (part.start, part.end));
    for part in &unread {
        edges.extend([part.start, part.end]);
    }
    for table in &doc.tables {
        edges.extend([table.start, table.end]);
    }
    for link in &doc.links {
        edges.extend([link.start, link.end]);
    }
    edges.extend(text.match_indices('\n').map(|(at, _)| at + 1));
    edges.sort_unstable();
    edges.dedup();

    let mut hidden = unread.into_iter().peekable();
    let mut table = doc.tables.iter().peekable();
    let mut open: Vec<&markdown::Span> = vec![];
    let mut spans = doc.spans.iter().filter(|s| shown(&s.kind)).peekable();
    let mut fresh = true;
    // A picture or a note inside this one is one word of it.
    let mut whole = 0;
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        open.retain(|span| span.end > start);
        while let Some(span) = spans.next_if(|s| s.start <= start) {
            open.push(span);
        }
        while hidden.next_if(|h| h.end <= start).is_some() {}
        let reads = !doc
            .comments
            .iter()
            .any(|c| c.start <= start && start < c.end);
        while table.next_if(|t| t.end <= start).is_some() {}
        let has = |kind: &str| open.iter().any(|s| s.kind == kind);
        let raw = &text[start..end];
        if let Some(table) = table.peek().filter(|t| t.start <= start) {
            if start == table.start {
                out.push_str(&rows(table, ink));
            }
            continue;
        }
        if !reads
            || has("properties")
            || start < whole
            || hidden.peek().is_some_and(|h| h.start <= start)
        {
            // The line break after a mark that is alone on its line goes with it.
            fresh |= start < whole && raw.ends_with('\n');
            continue;
        }
        let quotes = open.iter().filter(|s| s.kind == "quote").count();
        let tone = open.iter().rev().find_map(|s| {
            let tone = CALLOUTS.iter().find(|(tag, ..)| *tag == s.kind)?;
            Some(if ink.dark { tone.2 } else { tone.1 })
        });
        if std::mem::take(&mut fresh) {
            let bar = tone.unwrap_or(ink.link);
            for _ in 0..quotes {
                out.push_str(&format!("<span foreground=\"{bar}\">▎</span> "));
            }
            let depth = open.iter().filter_map(|s| s.kind.strip_prefix("item"));
            let depth = depth.filter_map(|n| n.parse::<usize>().ok()).max();
            out.push_str(&"\u{2003}".repeat(depth.unwrap_or(1).saturating_sub(1)));
        }
        let link = doc.links.iter().find(|l| l.start <= start && start < l.end);
        let web = doc.web.iter().find(|w| w.start <= start && start < w.end);
        let mut words = raw.to_owned();
        if has("rule") {
            words = "―".repeat(12);
        } else if has("bullet") {
            words = "•".to_owned();
        } else if has("task") {
            words = if raw == "[ ]" { "☐" } else { "☑" }.to_owned();
        } else if let Some(link) = link.filter(|l| text[l.start..].starts_with('!')) {
            whole = link.end;
            words = named(&text[link.start..link.end]).to_owned();
        } else if has("titlecase") {
            words = words[..1].to_uppercase() + &words[1..];
        }
        fresh = raw.ends_with('\n');
        let mut style = String::new();
        let mut add = |name: &str, value: &str| {
            if !style.contains(&format!(" {name}=")) {
                style.push_str(&format!(" {name}=\"{value}\""));
            }
        };
        for span in &open {
            match span.kind.as_str() {
                "heading1" => add("size", "135%"),
                "heading2" => add("size", "120%"),
                "heading3" => add("size", "110%"),
                "italic" => add("style", "italic"),
                "strike" => add("strikethrough", "true"),
                "mark" => add("background", marker(ink.dark)),
                "footnote" => add("rise", "4pt"),
                _ => {}
            }
        }
        if open.iter().any(|s| {
            s.kind == "strong" || s.kind == "callout-title" || s.kind.starts_with("heading")
        }) {
            add("weight", "bold");
        }
        if has("code") || has("block") {
            add("face", "monospace");
        }
        let way = link.map(|l| Way::Note(l.target.clone()));
        let way = way.or_else(|| web.map(|w| Way::Web(w.address.clone())));
        if way.is_some() {
            add("foreground", ink.link);
            add("underline", "single");
        } else if let Some(tone) = tone.filter(|_| has("callout-title")) {
            add("foreground", tone);
        } else if has("bullet") || quotes > 0 && tone.is_none() {
            add("foreground", ink.muted);
        }
        // The size is that of the characters without the break, or else the next line has it too.
        let (words, rest) = match words.strip_suffix('\n') {
            Some(words) => (words, "\n"),
            None => (words.as_str(), ""),
        };
        let mut piece = glib::markup_escape_text(words).to_string();
        if !style.is_empty() && !words.is_empty() {
            piece = format!("<span{style}>{piece}</span>");
        }
        if let Some(way) = way.filter(|_| label && !words.is_empty()) {
            piece = format!("<a href=\"{}\">{piece}</a>", ways.len());
            ways.push(way);
        }
        out.push_str(&piece);
        out.push_str(rest);
    }
    (out.trim_matches('\n').to_owned(), ways)
}

/// The name of a picture or a note that stands for it: what the person called it, or its file.
fn named(raw: &str) -> &str {
    let words = raw.trim_start_matches('!');
    match words
        .strip_prefix("[[")
        .and_then(|words| words.strip_suffix("]]"))
    {
        Some(words) => words.split('|').next().unwrap_or(words),
        None => match words.trim_start_matches('[').split_once("](") {
            Some(("", target)) => target.trim_end_matches(')'),
            Some((name, _)) => name,
            None => words,
        },
    }
}

fn rows(table: &markdown::Table, ink: Ink) -> String {
    let line = |(index, row): (usize, &Vec<markdown::Cell>)| {
        let cells: Vec<_> = row
            .iter()
            .map(|cell| cell_markup(cell, Some(ink.link), ink.dark))
            .collect();
        let bar = format!("<span foreground=\"{}\">  │  </span>", ink.muted);
        let line = cells.join(&bar);
        if index == 0 {
            format!("<b>{line}</b>")
        } else {
            line
        }
    };
    let lines: Vec<_> = table.rows.iter().enumerate().map(line).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Ink = Ink {
        link: "#057253",
        muted: "#665E5C",
        dark: false,
    };
    /// The text as it is read, without its looks.
    fn plain(source: &str) -> String {
        let (markup, _) = markup(source, "日記.md", INK, false);
        let (_, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
        text.to_string()
    }

    #[test]
    fn a_card_shows_no_marks() {
        assert_eq!(
            plain(
                "---\ntags: x\n---\n# 題 **名**\n\n- [ ] 一\n  - 二 ==大事==\n\n> 引用\n> 続き\n"
            ),
            "題 名\n\n☐ 一\n\u{2003}• 二 大事\n\n▎ 引用\n▎ 続き"
        );
        assert_eq!(
            plain(
                "[[資料#今週|先]] と <b> & `a*b*`\n\n| 甲 | 乙 |\n|--|--|\n| **一** | 二 |\n\n---\n"
            ),
            format!(
                "先 と <b> & a*b*\n\n甲  │  乙\n一  │  二\n\n{}",
                "―".repeat(12)
            )
        );
        assert_eq!(
            plain("![[予定]] ![[海.png|200]] ![絵](a.png)"),
            "予定 海.png 絵"
        );
        assert_eq!(plain("> [!warning] 満潮\n> 岩場\n"), "▎ 満潮\n▎ 岩場");
        assert_eq!(plain("> [!tip]-\n> 靴\n"), "▎ Tip\n▎ 靴");
        assert_eq!(plain("a %%b%%c\n%%d\n\ne%%\nf\n"), "a c\nf");
    }

    #[test]
    fn every_link_of_a_label_leads_somewhere() {
        let source = "[[次]] と https://example.com と ![[予定]]";
        let (text, ways) = markup(source, "日記.md", INK, true);
        assert_eq!(ways.len(), 3);
        assert!(ways[0] == Way::Note("次".into()) && ways[2] == Way::Note("予定".into()));
        assert!(ways[1] == Way::Web("https://example.com".into()));
        assert_eq!(text.matches("<a href=").count(), 3);
    }

    #[test]
    fn any_text_makes_valid_markup() {
        let parts = [
            "**",
            "*",
            "- ",
            "> ",
            "\n",
            "[[",
            "]]",
            "a & b",
            "<i>",
            "`",
            "| x | y |\n|--|--|\n",
            "==",
            "![[",
            "# ",
            "[ ] ",
            "日本",
            "~~",
            "[a](b.md)",
            "---\n",
            "1. ",
            "[^1]",
            "$x$",
            "%%",
            "[!a]-",
        ];
        let mut seed = 11u64;
        for _ in 0..4000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                text.push_str(parts[(seed % parts.len() as u64) as usize]);
            }
            for label in [false, true] {
                let (markup, _) = markup(&text, "a.md", INK, label);
                // A plain layout knows no links, so they are taken out before the check.
                let markup = regex_free(&markup);
                assert!(
                    gtk::pango::parse_markup(&markup, '\0').is_ok(),
                    "{text:?}\n{markup}"
                );
            }
        }
    }
    fn regex_free(markup: &str) -> String {
        let mut out = String::new();
        for (index, part) in markup.split("<a href=\"").enumerate() {
            out.push_str(if index == 0 {
                part
            } else {
                part.split_once("\">").map_or(part, |(_, rest)| rest)
            });
        }
        out.replace("</a>", "")
    }
}
