use super::*;
use std::ops::Range;

pub(crate) fn mention(text: &str, names: &Regex) -> Option<Range<usize>> {
    let mut skip = 0;
    for (event, span) in parser(text).into_offset_iter() {
        if span.start < skip {
            continue;
        }
        match event {
            Event::Start(
                Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_) | Tag::MetadataBlock(_),
            ) => skip = span.end,
            Event::Text(_) => {
                for hit in names.find_iter(&text[span.clone()]) {
                    let start = span.start + hit.start();
                    let end = span.start + hit.end();
                    // Keep runs of Latin letters and digits intact, but allow
                    // Japanese titles to appear next to particles without spaces.
                    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
                    let bytes = text.as_bytes();
                    if start > 0 && word(bytes[start - 1]) && word(bytes[start])
                        || end < text.len() && word(bytes[end - 1]) && word(bytes[end])
                    {
                        continue;
                    }
                    return Some(start..end);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn excerpt<'a>(text: &'a str, fragment: &str) -> Option<&'a str> {
    if fragment.is_empty() {
        let mut body = text;
        if let Some((Event::Start(Tag::MetadataBlock(_)), span)) =
            parser(text).into_offset_iter().next()
        {
            body = &text[span.end..];
        }
        return Some(body.trim());
    }
    if let Some(id) = fragment.strip_prefix('^') {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return None;
        }
        let mut previous = None;
        for (event, span) in parser(text).into_offset_iter() {
            if let Event::Start(Tag::Paragraph | Tag::Item) = event {
                let block = text[span].trim();
                if block == fragment {
                    return previous;
                }
                if let Some(content) = block.strip_suffix(fragment)
                    && content.ends_with(char::is_whitespace)
                {
                    return Some(content.trim_end());
                }
                previous = Some(block);
            }
        }
        return None;
    }
    let needle = key(fragment);
    let mut section = None;
    for (event, span) in parser(text).into_offset_iter() {
        if let Event::Start(Tag::Heading { level, .. }) = event {
            if let Some((start, parent)) = section {
                if level <= parent {
                    return Some(text[start..span.start].trim());
                }
            } else if key(heading_title(&text[span.clone()])) == needle {
                section = Some((span.start, level));
            }
        }
    }
    section.map(|(start, _)| text[start..].trim())
}

/// What a search found, as a reader sees it: the words before it, the words themselves and those
/// after it. Without a place in the text it is the beginning of the note.
pub(crate) fn found(text: &str, place: Option<Range<usize>>) -> [String; 3] {
    const LEAD: usize = 24;
    const TAIL: usize = 110;
    let place = place.filter(|p| text.is_char_boundary(p.start) && text.is_char_boundary(p.end));
    let whole = place.is_none();
    let place = place.unwrap_or_else(|| {
        let start =
            excerpt(text, "").map_or(0, |body| body.as_ptr() as usize - text.as_ptr() as usize);
        start..start
    });
    let back = |at: usize, count| {
        text[..at]
            .char_indices()
            .rev()
            .nth(count)
            .map_or(0, |(n, _)| n)
    };
    let on = |at: usize, count| {
        let next = text[at..].char_indices().nth(count);
        next.map_or(text.len(), |(n, _)| at + n)
    };
    // Markdown is read from the start of a line, unless that is far away.
    let line = text[..place.start].rfind('\n').map_or(0, |n| n + 1);
    let from = line.max(back(place.start, 400));
    let window = &text[from..on(place.end, 400)];
    let mut parts = [String::new(), String::new(), String::new()];
    let mut say = |value: &str, span: Range<usize>| {
        let (a, b) = (from + span.start, from + span.end);
        if value.len() != b - a {
            // An escaped character is written in another way than it is read.
            parts[usize::from(a >= place.end) * 2].push_str(value);
            return;
        }
        for (part, start, end) in [
            (0, a, b.min(place.start)),
            (1, a.max(place.start), b.min(place.end)),
            (2, a.max(place.end), b),
        ] {
            if start < end {
                parts[part].push_str(&value[start - a..end - a]);
            }
        }
    };
    let read = emphasis::readable(window);
    for event in parser(&read).into_offset_iter() {
        let (event, span) = emphasis::original(window, &read, event);
        match event {
            Event::Text(value) => say(&value, span),
            Event::Code(value) => {
                let ticks = window[span.clone()]
                    .bytes()
                    .take_while(|b| *b == b'`')
                    .count();
                let inner = span.start + ticks..span.end - ticks;
                say(&value, inner);
            }
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::TableCell) => {
                say(" ", span.end - 1..span.end)
            }
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            ) if from + span.end <= place.start => say(" ", span.end - 1..span.end),
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            ) => say(" ", span.end..span.end + 1),
            Event::Start(Tag::List(_)) => say(" ", span.start..span.start + 1),
            _ => {}
        }
    }
    // A row in the middle of a table keeps its bars.
    let bars = |word: &&str| !word.contains('|') || word.contains(|c| !"|-:".contains(c));
    let tidy = |s: &str| {
        s.split_whitespace()
            .filter(bars)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let [before, name, after] = parts;
    let (mut lead, name, mut tail) = (tidy(&before), tidy(&name), tidy(&after));
    let joins = |s: &str, end: bool| {
        let space = if end {
            s.ends_with(' ')
        } else {
            s.starts_with(' ')
        };
        if space { " " } else { "" }
    };
    if let Some((at, _)) = lead.char_indices().rev().nth(LEAD) {
        lead = format!("…{}", lead[at..].trim_start());
    } else if from > 0 && from != line {
        lead = format!("…{lead}");
    }
    if let Some((at, _)) = tail.char_indices().nth(TAIL) {
        tail = format!("{}…", tail[..at].trim_end());
    }
    if !lead.is_empty() && !whole {
        lead += joins(&before, true);
    }
    if !tail.is_empty() && !name.is_empty() {
        tail = joins(&after, false).to_owned() + &tail;
    }
    [lead, name, tail]
}

/// A link in the running text of a note, inside the sentence that holds it.
pub(crate) struct Mention {
    pub link: Range<usize>,
    /// The sentence without Markdown, split around the words of the link.
    pub lead: String,
    pub name: String,
    pub tail: String,
}

// The text of one paragraph, heading, list item or table row as a reader sees it.
#[derive(Default)]
struct Passage {
    text: String,
    // Source range, and where the words of the link are in the text.
    links: Vec<(Range<usize>, Range<usize>)>,
}

impl Passage {
    fn flush(&mut self, out: &mut Vec<Mention>) {
        for (link, shown) in std::mem::take(&mut self.links) {
            out.push(quote(&self.text, link, shown));
        }
        self.text.clear();
    }
    fn gap(&mut self, value: &str) {
        if !self.text.is_empty() && !self.text.ends_with(char::is_whitespace) {
            self.text.push_str(value);
        }
    }
}

/// Every link whose target passes, in document order.
pub(crate) fn linked(text: &str, origin: &str, wanted: impl Fn(&str) -> bool) -> Vec<Mention> {
    let mut out = vec![];
    let links: std::collections::HashMap<_, _> = parse_at(text, Some(origin))
        .links
        .into_iter()
        .filter(|link| wanted(&link.target))
        .map(|link| (link.start, link))
        .collect();
    if links.is_empty() {
        return out;
    }
    let mut passage = Passage::default();
    let mut open: Vec<(usize, Option<Range<usize>>)> = vec![];
    let mut literal = false;
    let read = emphasis::readable(text);
    for event in parser(&read).into_offset_iter() {
        let (event, span) = emphasis::original(text, &read, event);
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                let link = links.get(&span.start).map(|link| link.start..link.end);
                open.push((passage.text.len(), link));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((at, Some(link))) = open.pop() {
                    if passage.text[at..].trim().is_empty() {
                        // An image or a link without words is known by its target.
                        let target = &links[&link.start].target;
                        let file = target.rsplit('/').next().unwrap_or(target);
                        passage.text.truncate(at);
                        passage.text.push_str(file);
                    }
                    passage.links.push((link, at..passage.text.len()));
                }
            }
            Event::Start(Tag::MetadataBlock(_) | Tag::CodeBlock(_)) => literal = true,
            Event::End(TagEnd::MetadataBlock(_) | TagEnd::CodeBlock) => {
                literal = false;
                passage.text.clear();
            }
            Event::Text(value) | Event::Code(value) if !literal => passage.text.push_str(&value),
            Event::SoftBreak | Event::HardBreak => passage.text.push('\n'),
            Event::End(TagEnd::TableCell) => passage.gap("  "),
            Event::Start(
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::List(_)
                | Tag::Item
                | Tag::BlockQuote(_)
                | Tag::TableHead
                | Tag::TableRow
                | Tag::FootnoteDefinition(_),
            )
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::FootnoteDefinition,
            ) => passage.flush(&mut out),
            _ => {}
        }
    }
    passage.flush(&mut out);
    out
}

// Where the sentence around these words begins and ends.
fn sentence(text: &str, words: &Range<usize>) -> Range<usize> {
    // A line is a statement of its own. Only a long line of a Latin text goes on, because an
    // editor wrapped it.
    let breaks = |at: usize| {
        let line = text[..at].rsplit('\n').next().unwrap_or("");
        line.chars().count() < 40
            || !line.ends_with(|c: char| c.is_ascii_alphanumeric() || c == ',')
    };
    let closing = |c: char| "」』）】〉》”’\"')]".contains(c);
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = match c {
            '\n' => breaks(at),
            '。' | '！' | '？' => true,
            '.' | '!' | '?' => chars.peek().is_none_or(|(_, next)| next.is_whitespace()),
            _ => false,
        };
        if !ends || (words.start..words.end).contains(&at) {
            continue;
        }
        let mut end = at + if c == '\n' { 0 } else { c.len_utf8() };
        while let Some((_, next)) = chars.next_if(|(_, next)| c != '\n' && closing(*next)) {
            end += next.len_utf8();
        }
        if end >= words.end {
            return start..end;
        }
        if at < words.start {
            start = chars.peek().map_or(text.len(), |(at, _)| *at);
        }
    }
    start..text.len()
}

fn quote(text: &str, link: Range<usize>, words: Range<usize>) -> Mention {
    const LEAD: usize = 60;
    const TAIL: usize = 100;
    let around = sentence(text, &words);
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (before, after) = (
        &text[around.start..words.start],
        &text[words.end..around.end],
    );
    let mut lead = tidy(before);
    if before.ends_with(char::is_whitespace) && !lead.is_empty() {
        lead.push(' ');
    }
    if let Some((at, _)) = lead.char_indices().rev().nth(LEAD) {
        lead = format!("…{}", lead[at..].trim_start());
    }
    let mut tail = tidy(after);
    if after.starts_with(char::is_whitespace) && !tail.is_empty() {
        tail.insert(0, ' ');
    }
    if let Some((at, _)) = tail.char_indices().nth(TAIL) {
        tail.truncate(at);
        tail.push('…');
    }
    let mut name = tidy(&text[words]);
    if let Some((at, _)) = name.char_indices().nth(TAIL) {
        name.truncate(at);
        name.push('…');
    }
    Mention {
        link,
        lead,
        name,
        tail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_reads_like_the_note_and_marks_what_was_found() {
        let shown = |text: &str, word: &str| {
            let at = text.find(word).map(|n| n..n + word.len());
            let [lead, name, tail] = found(text, at.filter(|p| !p.is_empty()));
            format!("{lead}<{name}>{tail}")
        };
        for (text, word, result) in [
            (
                "# 企画\n\n[[海辺|浜]]の続きを、**大潮**に行う。\n\n- 集合\n- [ ] 持ち物",
                "大潮",
                "浜の続きを、<大潮>に行う。 集合 持ち物",
            ),
            ("**潮だまり** 岩のくぼみ", "潮", "<潮>だまり 岩のくぼみ"),
            ("a `code x` b", "code", "a <code> x b"),
            ("See the big tide here", "big", "See the <big> tide here"),
            ("---\ntags: [海]\n---\n# 題\n\n本文", "", "<>題 本文"),
            (
                "[潮汐表](https://example.com/tide)を見る",
                "example",
                "潮汐表<>を見る",
            ),
            (
                "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほ潮",
                "潮",
                "…かきくけこさしすせそたちつてとなにぬねのはひふへほ<潮>",
            ),
            ("| 名 | 数 |\n|--|--|\n| カニ | 3 |", "カニ", "<カニ> 3"),
            ("", "", "<>"),
        ] {
            assert_eq!(shown(text, word), result, "{text}");
        }
    }

    fn quotes(text: &str) -> Vec<String> {
        linked(text, "出典.md", |target| target_key(target) == "宿")
            .into_iter()
            .map(|m| format!("{}<{}>{}", m.lead, m.name, m.tail))
            .collect()
    }

    #[test]
    fn a_link_is_quoted_with_its_own_sentence_and_without_markdown() {
        assert_eq!(
            quotes("朝は**市場**へ行く。夜は[[宿|海辺の宿]]に「早く。」戻る。あとは寝る。"),
            ["夜は<海辺の宿>に「早く。」"]
        );
        assert_eq!(quotes("# [[宿]]の~~候補~~比較"), ["<宿>の候補比較"]);
        assert_eq!(
            quotes("- [ ] 予約する\n- [x] [[宿]] に`電話`する\n  - [[宿#朝食]]は別"),
            [
                "<宿> に電話する",
                "<宿 > 朝食>は別".replace(" > ", "#").as_str()
            ]
        );
        assert_eq!(quotes("Shopping\n[[宿]]の鍵\n帰る"), ["<宿>の鍵"]);
        assert_eq!(
            quotes("Ask them before you leave, please. The room at\n[[宿]] costs $1.50 more. Bye."),
            ["The room at <宿> costs $1.50 more."]
        );
        assert_eq!(
            quotes("| 日 | 場所 |\n|---|---|\n| 1日 | [[宿]] |"),
            ["1日 <宿>"]
        );
        assert_eq!(quotes("![[宿]]"), ["<宿>"]);
        assert_eq!(
            quotes("---\na: '[[宿]]'\n---\n`[[宿]]`\n\n    [[宿]]"),
            [""; 0]
        );
    }

    #[test]
    fn long_sentences_keep_the_words_next_to_the_link() {
        let long = "前".repeat(200) + "[[宿]]" + &"後".repeat(200);
        let found = linked(&long, "a.md", |_| true);
        assert_eq!(found[0].lead.chars().count(), 62);
        assert!(found[0].lead.starts_with('…') && found[0].tail.ends_with('…'));
        assert_eq!(found[0].tail.chars().count(), 101);
        assert_eq!(&long[found[0].link.clone()], "[[宿]]");
    }
}
