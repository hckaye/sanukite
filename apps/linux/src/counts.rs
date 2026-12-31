//! The words and characters of a note, or of what is selected in it.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Letter,
    Kanji,
    Hiragana,
    Katakana,
}

fn kind(c: char) -> Option<Kind> {
    match c {
        '\u{3041}'..='\u{309f}' => Some(Kind::Hiragana),
        '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' => {
            Some(Kind::Katakana)
        }
        '々' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}' => {
            Some(Kind::Kanji)
        }
        c if c.is_alphanumeric() => Some(Kind::Letter),
        _ => None,
    }
}

/// Words and characters. Japanese has no spaces, and a Linux desktop has no dictionary that
/// everyone has installed, so a word ends there where the kind of writing changes.
fn count(text: &str) -> (usize, usize) {
    let (mut words, mut characters) = (0, 0);
    let mut last = None;
    let mut joined = None;
    for c in text.chars() {
        if c != '\n' && c != '\r' {
            characters += 1;
        }
        let now = kind(c);
        // The apostrophe of "don't" and the point of "3.5" stand inside a word.
        if now.is_none() && matches!(c, '\'' | '’' | '.' | '_') && last == Some(Kind::Letter) {
            joined = last.take();
            continue;
        }
        if now.is_some() && now != last && (now != joined || now != Some(Kind::Letter)) {
            words += 1;
        }
        joined = None;
        last = now;
    }
    (words, characters)
}

impl Ui {
    /// Counts once the writing or the selecting rests, away from the window.
    pub fn count_soon(&self) {
        let ticket = self.count_ticket.get().wrapping_add(1);
        self.count_ticket.set(ticket);
        if !self.stats.is_visible() {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(250), move || {
            if ui.count_ticket.get() != ticket {
                return;
            }
            ui.spawn(move |ui| async move {
                let text = ui.text();
                let selected = text.selection_bounds();
                let part = selected.map(|(from, to)| text.text(&from, &to, true));
                let whole = part.is_none().then(|| ui.snapshot());
                let counted = gio::spawn_blocking(move || match (&part, &whole) {
                    (Some(part), _) => count(part),
                    (_, Some(whole)) => count(whole),
                    _ => (0, 0),
                })
                .await;
                let Ok((words, characters)) = counted else {
                    return Ok(());
                };
                if ui.count_ticket.get() == ticket {
                    ui.stats.set_label(&if selected.is_some() {
                        tr!(
                            "Selection · Words: {0} · Characters: {1}",
                            words,
                            characters
                        )
                    } else {
                        tr!("Words: {0} · Characters: {1}", words, characters)
                    });
                }
                Ok(())
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::count;

    #[test]
    fn words_and_characters_are_counted_without_marks_and_line_breaks() {
        assert_eq!(count(""), (0, 0));
        assert_eq!(count("one, two\nthree 😀"), (3, 15));
        assert_eq!(count("# a"), (1, 3));
        assert_eq!(count("don't stop at 3.5"), (4, 17));
        assert_eq!(count("He left. She stayed."), (4, 20));
        assert_eq!(count("砂浜に残る小さな足跡"), (7, 10));
        assert_eq!(count("カメラとLinux"), (3, 9));
    }
}
