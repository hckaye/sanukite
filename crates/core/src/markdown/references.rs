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
    for (event, span) in parser(text).into_offset_iter() {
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
