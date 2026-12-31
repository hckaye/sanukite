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
