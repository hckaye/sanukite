//! Emphasis beside the signs of a script without spaces, as in `**締切（水）**まで`.
//! By the rules of CommonMark a run of stars ends nothing when a sign stands before it and a
//! letter after it. Where words have no spaces between them, that is the ordinary case.
use super::*;
use pulldown_cmark::CowStr;
use std::borrow::Cow;

/// The text to parse: a letter of such a script counts as a sign where it touches a run that has
/// a sign on its other side. Every place in it is the same as in the text.
pub(crate) fn readable(text: &str) -> Cow<'_, str> {
    let mut found: Option<String> = None;
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(start) = bytes[at..]
        .iter()
        .position(|b| matches!(b, b'*' | b'~'))
        .map(|n| at + n)
    {
        let sign = bytes[start];
        let end = start + bytes[start..].iter().take_while(|b| **b == sign).count();
        at = end;
        let (Some(before), Some(after)) = (
            text[..start].chars().next_back(),
            text[end..].chars().next(),
        ) else {
            continue;
        };
        let place = if spaceless(before) && mark(after) {
            start - before.len_utf8()..start
        } else if mark(before) && spaceless(after) {
            end..end + after.len_utf8()
        } else {
            continue;
        };
        let instead = if place.len() == 3 { "、" } else { "𐄀" };
        found
            .get_or_insert_with(|| text.to_owned())
            .replace_range(place, instead);
    }
    found.map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The words of an event as they stand in the text.
pub(crate) fn original<'a>(
    text: &'a str,
    read: &'a str,
    (event, range): (Event<'a>, Range<usize>),
) -> (Event<'a>, Range<usize>) {
    if std::ptr::eq(text, read) || text[range.clone()] == read[range.clone()] {
        return (event, range);
    }
    let words = |words: CowStr<'a>| match read[range.clone()].find(&*words) {
        Some(at) => text[range.start + at..][..words.len()].into(),
        None => words,
    };
    let event = match event {
        Event::Text(value) => Event::Text(words(value)),
        Event::Code(value) => Event::Code(words(value)),
        Event::Html(value) => Event::Html(words(value)),
        Event::InlineHtml(value) => Event::InlineHtml(words(value)),
        Event::InlineMath(value) => Event::InlineMath(words(value)),
        Event::DisplayMath(value) => Event::DisplayMath(words(value)),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: words(dest_url),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Image {
            link_type,
            dest_url: words(dest_url),
            title,
            id,
        }),
        other => other,
    };
    (event, range)
}

/// A letter of Chinese, Japanese or Korean.
fn spaceless(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{2fdf}' | '\u{3005}'..='\u{3007}'
        | '\u{3021}'..='\u{3029}' | '\u{3031}'..='\u{3035}' | '\u{3041}'..='\u{3096}'
        | '\u{309d}'..='\u{309f}' | '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}'
        | '\u{f900}'..='\u{faff}' | '\u{ff10}'..='\u{ff19}' | '\u{ff21}'..='\u{ff3a}'
        | '\u{ff41}'..='\u{ff5a}' | '\u{ff66}'..='\u{ffdc}' | '\u{20000}'..='\u{3ffff}')
}
fn mark(c: char) -> bool {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{P}\p{S}]$").unwrap());
    if c.is_ascii() {
        return c.is_ascii_punctuation() && !matches!(c, '*' | '~' | '\\');
    }
    MARK.is_match(c.encode_utf8(&mut [0; 4]))
}
