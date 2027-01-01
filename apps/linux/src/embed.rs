//! The text of an embedded note as Pango markup. A card has one label or one layout, so everything
//! that the reading view draws with tags and widgets is said with the looks of characters here.
use super::*;
use crate::presentation::{
    CALLOUTS, Drawing, SIGN, Signs, Way, cell_formula, cell_words, sign_rooms,
};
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
impl Ink {
    /// The ground of code and formulas, a little off the card.
    fn code(self) -> &'static str {
        if self.dark { "#2F383D" } else { "#E9E6DF" }
    }
}

/// Where a card is drawn: the page that has its fonts, and how wide a line can be.
#[derive(Clone, Copy)]
pub(crate) struct Room<'a> {
    pub view: &'a gtk::TextView,
    pub width: i32,
}
impl Room<'_> {
    fn measure(self, markup: &str) -> i32 {
        self.measure_with(markup, &vec![])
    }
    fn measure_with(self, markup: &str, signs: &Signs) -> i32 {
        let layout = self.view.create_pango_layout(None);
        show(&layout, markup, signs);
        layout.size().0
    }
    /// One space that is this wide. A space at the edge of a line would lose a half of it, so a
    /// sign without a width stands on its other side.
    fn space(self, width: i32, style: &str) -> String {
        let more = width - self.measure(&format!("<span{style}>\u{a0}</span>"));
        if more <= 0 {
            return String::new();
        }
        format!("\u{200b}<span{style} letter_spacing=\"{more}\">\u{a0}</span>\u{200b}")
    }
}

/// Gives a layout its words and the room of the formulas among them.
pub(crate) fn show(layout: &gtk::pango::Layout, markup: &str, signs: &Signs) {
    layout.set_markup(markup);
    if !signs.is_empty() {
        let looks = layout.attributes().unwrap_or_default();
        looks.splice(&sign_rooms(signs), 0, 0);
        layout.set_attributes(Some(&looks));
    }
}

/// The formulas that a card can show as pictures.
pub(crate) fn formulas(text: &str, path: &str) -> Vec<markdown::Formula> {
    let doc = markdown::layout_at(text, Some(path));
    let cells = doc.tables.iter().flat_map(|table| &table.rows).flatten();
    let pieces = cells.flat_map(|cell| &cell.pieces);
    let pieces = pieces.filter(|piece| piece.look.contains(&"math"));
    let mut all: Vec<_> = pieces.map(|piece| cell_formula(&piece.text)).collect();
    all.extend(doc.math);
    all
}

/// The places of the pictures among the words that a label or a layout shows.
pub(crate) fn places(words: &str, pages: Vec<Drawing>) -> Signs {
    let at = words.match_indices(SIGN).map(|(at, _)| at as u32);
    at.zip(pages).collect()
}

/// What a click on the link of this number opens, and the text with its looks. A label follows
/// links by itself. A layout only shows them. A formula that `drawn` has a picture of is the letter
/// that keeps its room, and the pictures come in the order of these letters.
pub(crate) fn markup(
    text: &str,
    path: &str,
    ink: Ink,
    label: bool,
    room: Option<Room>,
    drawn: &dyn Fn(&markdown::Formula) -> Option<Drawing>,
) -> (String, Vec<Way>, Vec<Drawing>) {
    // The same letter in the note itself keeps no room.
    let text = &text.replace(SIGN, "\u{fffd}");
    let mut pages = vec![];
    let mut picture = |math: &markdown::Formula| {
        let page = drawn(math)?;
        // Headings are a little smaller in a card than on a page.
        let size = match math.heading {
            1 => 1.35 / 1.5,
            2 => 1.2 / 1.24,
            _ => 1.,
        };
        let page = page.within(size, room.map(|room| f64::from(room.width) - 4.));
        pages.push(page.clone());
        Some(page)
    };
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
    for sign in &doc.entities {
        edges.extend([sign.start, sign.end]);
    }
    for math in &doc.math {
        edges.extend([math.start, math.end]);
    }
    let blocks = code_widths(text, &doc, ink, room);
    // The lines of the fences are out of sight as a whole.
    let fences: Vec<usize> = doc
        .spans
        .iter()
        .filter(|span| span.kind == "block")
        .flat_map(|span| [span.start, span.end.saturating_sub(1).max(span.start)])
        .filter_map(|at| {
            let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
            let end = start + text[start..].find('\n')?;
            let line = text[start..end].trim_start_matches([' ', '\t', '>']);
            (line.starts_with("```") || line.starts_with("~~~")).then_some(end)
        })
        .collect();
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
                out.push_str(&rows(table, ink, room, &mut picture));
            }
            continue;
        }
        if !reads
            || has("properties")
            || start < whole
            || fences.contains(&start) && raw == "\n"
            || hidden.peek().is_some_and(|h| h.start <= start)
        {
            // The line break after a mark that is alone on its line goes with it.
            fresh |= (start < whole || raw == "\n") && raw.ends_with('\n');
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
                // The ground of a space reaches from line to line.
                out.push_str(&format!(
                    "<span background=\"{bar}\">\u{2009}</span>\u{2002}"
                ));
            }
            let depth = open.iter().filter_map(|s| s.kind.strip_prefix("item"));
            let depth = depth.filter_map(|n| n.parse::<usize>().ok()).max();
            out.push_str(&"\u{2003}".repeat(depth.unwrap_or(1).saturating_sub(1)));
        }
        let link = doc.links.iter().find(|l| l.start <= start && start < l.end);
        let web = doc.web.iter().find(|w| w.start <= start && start < w.end);
        let mut words = raw.to_owned();
        // A formula without a picture is shown as its source.
        let mut formula = false;
        if has("rule") {
            words = "―".repeat(12);
        } else if has("bullet") {
            words = "•".to_owned();
        } else if has("task") {
            words = if raw == "[ ]" { "☐" } else { "☑" }.to_owned();
        } else if let Some(embed) = doc.embeds.iter().find(|e| e.start == start) {
            whole = embed.end;
            words = text[embed.name.clone()].to_owned();
        } else if let Some(math) = doc.math.iter().find(|m| m.start == start) {
            whole = math.end;
            formula = picture(math).is_none();
            words = match formula {
                true => math.tex.trim().replace('\n', " "),
                false => SIGN.to_owned(),
            };
        } else if let Some(sign) = doc.entities.iter().find(|e| e.start == start) {
            words = sign.text.clone();
        } else if has("titlecase") {
            words = words[..1].to_uppercase() + &words[1..];
        }
        let code = has("block").then(|| blocks.iter().find(|(part, _)| part.contains(&start)));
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
                "underline" => add("underline", "single"),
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
        if has("code") || has("block") || formula {
            add("face", "monospace");
            add("background", ink.code());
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
        // The ground of a block of code is as wide as its widest line.
        if let (Some(Some((_, widest))), Some(room)) = (code, room)
            && *widest > 0
        {
            let edge = format!("<span{style}>\u{a0}</span>");
            let left = widest - room.measure(&piece);
            piece = format!("{edge}{piece}{}", room.space(left, &style));
        }
        if let Some(way) = way.filter(|_| label && !words.is_empty()) {
            piece = format!("<a href=\"{}\">{piece}</a>", ways.len());
            ways.push(way);
        }
        out.push_str(&piece);
        out.push_str(rest);
    }
    (out.trim_matches('\n').to_owned(), ways, pages)
}

/// The blocks of code, each with the width that its lines get.
fn code_widths(
    text: &str,
    doc: &markdown::Document,
    ink: Ink,
    room: Option<Room>,
) -> Vec<(std::ops::Range<usize>, i32)> {
    let Some(room) = room else { return vec![] };
    let blocks = doc.spans.iter().filter(|span| span.kind == "block");
    let width = |span: &markdown::Span| {
        let lines = text[span.start..span.end].lines();
        let style = format!(" face=\"monospace\" background=\"{}\"", ink.code());
        let widest = lines
            .filter(|line| !line.trim_start().starts_with("```"))
            .map(|line| {
                let line = glib::markup_escape_text(line);
                room.measure(&format!("<span{style}>{line}</span>"))
            })
            .max();
        let space = room.measure(&format!("<span{style}>\u{a0}</span>"));
        let all = widest.unwrap_or(0) + space * 2;
        // Longer lines wrap.
        all.min(room.width * gtk::pango::SCALE - space * 2)
    };
    blocks
        .take(40)
        .map(|span| (span.start..span.end, width(span)))
        .collect()
}

fn rows(
    table: &markdown::Table,
    ink: Ink,
    room: Option<Room>,
    picture: &mut dyn FnMut(&markdown::Formula) -> Option<Drawing>,
) -> String {
    let mut draw = |tex: &str| picture(&cell_formula(tex));
    let cells: Vec<Vec<(String, Signs)>> = table
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let text = |cell| {
                let (text, signs) = cell_words(cell, Some(ink.link), ink.dark, &mut draw);
                let text = text.replace('\n', " ");
                match index {
                    0 => (format!("<b>{text}</b>"), signs),
                    _ => (text, signs),
                }
            };
            row.iter().map(text).collect()
        })
        .collect();
    let sizes: Option<Vec<Vec<i32>>> = room.filter(|_| cells.len() <= 200).map(|room| {
        let wide = |row: &Vec<(String, Signs)>| {
            let cells = row.iter();
            cells
                .map(|(cell, signs)| room.measure_with(cell, signs))
                .collect()
        };
        cells.iter().map(wide).collect()
    });
    let columns: Vec<i32> = (0..cells.iter().map(Vec::len).max().unwrap_or(0))
        .map(|x| {
            let sizes = sizes.iter().flatten().filter_map(|row| row.get(x));
            sizes.copied().max().unwrap_or(0)
        })
        .collect();
    let bar = format!("<span foreground=\"{}\">  │  </span>", ink.muted);
    let lines_up = room.zip(sizes).filter(|(room, _)| {
        let bars = room.measure(&bar) * columns.len() as i32;
        columns.iter().sum::<i32>() + bars < room.width * gtk::pango::SCALE
    });
    let line = |(index, row): (usize, &Vec<(String, Signs)>)| {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(x, (cell, _))| {
                let Some((room, sizes)) = &lines_up else {
                    return cell.clone();
                };
                let left = columns[x] - sizes[index][x];
                match table.align.get(x).copied() {
                    Some("right") => room.space(left, "") + cell,
                    Some("center") => {
                        let half = room.space(left / 2, "");
                        format!("{half}{cell}{}", room.space(left - left / 2, ""))
                    }
                    _ => cell.clone() + &room.space(left, ""),
                }
            })
            .collect();
        cells.join(&bar)
    };
    let lines: Vec<_> = cells.iter().enumerate().map(line).collect();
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
        let (markup, ..) = markup(source, "日記.md", INK, false, None, &|_| None);
        let (_, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
        text.to_string()
    }

    #[test]
    fn a_card_shows_no_marks() {
        assert_eq!(
            plain(
                "---\ntags: x\n---\n# 題 **名**\n\n- [ ] 一\n  - 二 ==大事==\n\n> 引用\n> 続き\n"
            ),
            "題 名\n\n☐ 一\n\u{2003}• 二 大事\n\n\u{2009}\u{2002}引用\n\u{2009}\u{2002}続き"
        );
        assert_eq!(plain("a &amp; <!-- b -->&lt;c&gt;\n"), "a & <c>");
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
        assert_eq!(
            plain("> [!warning] 満潮\n> 岩場\n"),
            "\u{2009}\u{2002}満潮\n\u{2009}\u{2002}岩場"
        );
        assert_eq!(
            plain("> [!tip]-\n> 靴\n"),
            "\u{2009}\u{2002}Tip\n\u{2009}\u{2002}靴"
        );
        assert_eq!(
            plain("甲\n\n```rs\na\n\nb\n```\n\n乙\n"),
            "甲\n\na\n\nb\n\n乙"
        );
        assert_eq!(plain("$x^2$ と\n\n$$\na\n$$\n"), "x^2 と\n\na");
        assert_eq!(plain("a %%b%%c\n%%d\n\ne%%\nf\n"), "a c\nf");
    }

    #[test]
    fn a_drawn_formula_is_one_letter_with_a_place() {
        let dots = glib::Bytes::from_static(&[0; 4]);
        let texture = gdk::MemoryTexture::new(1, 1, gdk::MemoryFormat::R8g8b8a8, &dots, 4);
        let drawn = |math: &markdown::Formula| {
            let whole = math.tex.len() as f64;
            (math.tex != "?").then(|| Drawing::of(texture.clone().upcast(), whole))
        };
        let source = "\u{fffc} $x^2$ と $?$\n\n| 甲 | 乙 |\n|--|--|\n| 一 | $y$ |\n\n$$\nabc\n$$\n";
        let names: Vec<_> = formulas(source, "日記.md")
            .into_iter()
            .map(|m| m.tex)
            .collect();
        assert_eq!(names.len(), 4, "{names:?}");
        let (text, _, pages) = markup(source, "日記.md", INK, false, None, &drawn);
        let (_, words, _) = gtk::pango::parse_markup(&text, '\0').unwrap();
        assert!(words.starts_with("\u{fffd} \u{fffc} と ?"), "{words}");
        let signs = places(&words, pages);
        let widths: Vec<_> = signs.iter().map(|(_, page)| page.width.round()).collect();
        assert_eq!(widths, [3., 1., 5.]);
        for (at, _) in signs {
            assert!(words[at as usize..].starts_with(SIGN));
        }
    }

    #[test]
    fn every_link_of_a_label_leads_somewhere() {
        let source = "[[次]] と https://example.com と ![[予定]]";
        let (text, ways, _) = markup(source, "日記.md", INK, true, None, &|_| None);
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
                let (markup, ..) = markup(&text, "a.md", INK, label, None, &|_| None);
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
