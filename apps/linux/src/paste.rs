//! What is copied from a web page or a document goes into the note as Markdown.
use super::*;

/// A longer page is pasted as plain text.
const LONGEST: usize = 8 * 1024 * 1024;

/// The name under which another program offers a page, such as `text/html;charset=utf-8`.
pub(crate) fn page(formats: &gdk::ContentFormats) -> Option<String> {
    let kinds = formats.mime_types().into_iter().map(String::from);
    let page = |kind: &String| {
        let name = kind.split(';').next().unwrap_or_default();
        name.trim().eq_ignore_ascii_case("text/html")
    };
    // The plain name comes first where there are several.
    kinds.filter(page).min_by_key(String::len)
}

/// Some browsers write UTF-16 and say so with a mark at the start.
fn decoded(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = rest.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
        String::from_utf16_lossy(&units.collect::<Vec<_>>())
    };
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.trim_end_matches('\0').to_owned()
}

/// Whether this is the address of one page and nothing else.
fn is_address(text: &str) -> bool {
    let text = text.trim();
    !text.contains(char::is_whitespace)
        && url::Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

async fn read(clipboard: &gdk::Clipboard, kind: &str) -> Option<String> {
    let usual = glib::Priority::DEFAULT;
    let (stream, _) = clipboard.read_future(&[kind], usual).await.ok()?;
    let mut bytes = vec![];
    loop {
        let part = stream.read_bytes_future(256 * 1024, usual).await.ok()?;
        if part.is_empty() {
            return Some(decoded(&bytes));
        }
        bytes.extend_from_slice(&part);
        if bytes.len() > LONGEST {
            return None;
        }
    }
}

impl Ui {
    /// Pastes the words of the clipboard and no more. In a field of the window that is what
    /// pasting does anyway.
    pub fn paste_plain(&self) {
        // Keys that are pressed in the list of notes are not meant for the text.
        if self.in_list() {
            return;
        }
        let field = gtk::prelude::GtkWindowExt::focus(&self.win);
        let field = field.filter(|f| f.is::<gtk::Text>() || f.is::<gtk::TextView>());
        let place = field.unwrap_or_else(|| self.edit.clone().upcast());
        if place == self.edit && !self.can_edit() {
            return;
        }
        self.plain_paste.set(true);
        let _ = place.activate_action("clipboard.paste", None);
        self.plain_paste.set(false);
    }

    /// Writes the page on the clipboard at the caret as Markdown, or its plain text where that says
    /// as much or where Markdown would be no Markdown.
    pub fn paste_page(&self, kind: String) {
        let path = self.page.borrow().path.clone();
        self.spawn(move |ui| async move {
            let clipboard = ui.edit.clipboard();
            let words = clipboard.read_text_future().await.ok().flatten();
            let words = words.map(String::from).unwrap_or_default();
            let mut text = None;
            if !(ui.within_line() && is_address(&words)) {
                // What was typed just now may have begun a block of code.
                ui.render().await?;
                if !ui.in_literal()
                    && let Some(html) = read(&clipboard, &kind).await
                {
                    let asked = json!({"op":"pasteMarkdown","html":html});
                    let found = gio::spawn_blocking(move || sanukite::execute(&asked)).await;
                    let found = found.ok().and_then(Result::ok).unwrap_or_default();
                    text = found["text"].as_str().map(str::to_owned);
                }
            }
            if text.is_some() && ui.display.borrow().generation() != ui.generation.get() {
                // The note changed in the meantime.
                ui.render().await?;
                text = text.filter(|_| !ui.in_literal());
            }
            let text = text.unwrap_or(words);
            if text.is_empty() || ui.page.borrow().path != path || !ui.can_edit() {
                return Ok(());
            }
            let buffer = ui.text();
            buffer.begin_user_action();
            buffer.delete_selection(true, true);
            // GTK joins what is inserted to the word that was typed before it, and one step of
            // undo takes both away. It does not join steps that also delete something.
            let caret = buffer.cursor_position();
            buffer.insert_at_cursor(" ");
            buffer.delete(
                &mut buffer.iter_at_offset(caret),
                &mut buffer.iter_at_offset(caret + 1),
            );
            buffer.insert_at_cursor(&text);
            buffer.end_user_action();
            ui.edit.grab_focus();
            let caret = ui.text().get_insert();
            ui.edit.scroll_mark_onscreen(&caret);
            Ok(())
        });
    }

    /// Whether words of one line are selected.
    fn within_line(&self) -> bool {
        let chosen = self.text().selection_bounds();
        chosen.is_some_and(|(start, end)| start.line() == end.line())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_in_the_letters_that_it_came_in() {
        let page = "<b>海</b>";
        assert_eq!(decoded(page.as_bytes()), page);
        let mut marked = vec![0xef, 0xbb, 0xbf];
        marked.extend(page.bytes());
        marked.push(0);
        assert_eq!(decoded(&marked), page);
        for (mark, unit) in [
            ([0xff, 0xfe], u16::to_le_bytes as fn(u16) -> [u8; 2]),
            ([0xfe, 0xff], u16::to_be_bytes),
        ] {
            let units = page.encode_utf16().flat_map(unit);
            let bytes: Vec<u8> = mark.into_iter().chain(units).collect();
            assert_eq!(decoded(&bytes), page);
        }
    }

    #[test]
    fn one_address_is_told_from_words() {
        assert!(is_address(" https://example.com/a?b=c\n"));
        for text in ["https://a.example と", "海", "file:///etc", "a: b", ""] {
            assert!(!is_address(text), "{text}");
        }
    }
}
