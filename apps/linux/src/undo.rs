//! Undo and Redo of the tabs that are not shown. Every tab that was edited keeps the buffer it was
//! edited in, which has its steps. A tab that was only read gives its buffer to the next note.
use super::*;

pub(crate) struct Past {
    pub path: String,
    buffer: sourceview5::Buffer,
}

/// GTK keeps 200 steps for a buffer. These limit how many buffers wait, and the characters in them.
const MOST: usize = 20;
const MOST_TEXT: i32 = 4_000_000;

fn content(buffer: &sourceview5::Buffer) -> glib::GString {
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), true)
}

/// Drops those that waited longest until the rest is small enough.
fn bound(pasts: &mut Vec<Past>) {
    let mut room = MOST_TEXT;
    let kept = pasts.iter().rev().take(MOST).take_while(|past| {
        room -= past.buffer.char_count();
        room >= 0
    });
    let kept = kept.count();
    pasts.drain(..pasts.len() - kept);
}

impl Ui {
    /// The buffer of the note that is shown.
    pub fn text(&self) -> sourceview5::Buffer {
        self.buffer.borrow().clone()
    }

    /// Puts the text of a note into the editor, with the steps it had there. They do not fit a file
    /// that has another text by now.
    pub fn show_text(&self, page: &Page) {
        let shown = self.text();
        let (left, saved) = {
            let left = self.page.borrow();
            (left.path.clone(), !left.version.is_empty())
        };
        // Such as a note that was renamed.
        if left == page.path && content(&shown) == page.text {
            return;
        }
        let (kept, back) = {
            let mut pasts = self.pasts.borrow_mut();
            let config = self.config.borrow();
            let open = |path: &str| config.tabs.iter().any(|tab| tab == path);
            pasts.retain(|past| past.path != left && open(&past.path));
            let back = pasts.iter().position(|past| past.path == page.path);
            let back = back.map(|index| pasts.remove(index).buffer);
            let edited = shown.can_undo() || shown.can_redo();
            let kept = edited && saved && left != page.path && open(&left);
            if kept {
                pasts.push(Past {
                    path: left,
                    buffer: shown,
                });
                bound(&mut pasts);
            }
            (kept, back.filter(|back| content(back) == page.text))
        };
        if let Some(back) = back {
            return self.show_buffer(back);
        }
        if kept {
            self.show_buffer(self.new_buffer());
        }
        let text = self.text();
        text.set_enable_undo(false);
        text.set_text(&page.text);
        text.set_enable_undo(true);
    }

    /// The open note has another text now that was not written here, such as after a sync. Only
    /// what differs is replaced, as one step of undo. The caret, the selection and the page stay
    /// at the same words.
    pub fn renew(&self, page: Page) {
        let here = {
            let shown = self.page.borrow();
            shown.path == page.path && !shown.version.is_empty()
        };
        if !here || self.composing.get() {
            let caret = self.text().cursor_position();
            return self.load(page, caret);
        }
        let changes = crate::format::changes(self.snapshot().as_str(), &page.text);
        let text = self.text();
        let caret = text.cursor_position();
        let bound = text.iter_at_mark(&text.selection_bound()).offset();
        let follow = |place: i32| {
            let first = text.iter_at_offset(place).starts_line();
            crate::format::follow(&changes, place, first)
        };
        let (from, to) = (follow(caret), follow(bound));
        let places = [false, true].map(|reading| {
            let place = self.spot(reading)?;
            Some((follow(place.line()), place.aim()))
        });
        self.hide_suggestions();
        self.injecting.set(true);
        if let Some(timer) = self.debounce.take() {
            timer.remove();
        }
        let at = |n: i32| text.iter_at_offset(n);
        text.begin_user_action();
        for (place, removed, written) in changes.iter().rev() {
            text.delete(&mut at(*place), &mut at(place + removed));
            text.insert(&mut at(*place), written);
        }
        text.end_user_action();
        text.select_range(&at(from), &at(to));
        self.snapshot.take();
        self.generation.set(self.generation.get() + 1);
        self.dirty.set(false);
        self.injecting.set(false);
        *self.page.borrow_mut() = page;
        self.state.set_label(&self.status.borrow());
        self.forget_problem();
        self.watch_page();
        let stay = move |ui: &Ui| {
            for (reading, place) in [false, true].into_iter().zip(places) {
                if let Some((line, aim)) = place {
                    ui.hold(reading, line, aim);
                }
            }
        };
        stay(self);
        self.spawn(move |ui| async move {
            ui.render().await?;
            stay(&ui);
            ui.backlinks().await
        });
    }

    fn new_buffer(&self) -> sourceview5::Buffer {
        let buffer = sourceview5::Buffer::new(Some(&self.text().tag_table()));
        self.wire_buffer(&buffer);
        buffer
    }

    fn show_buffer(&self, buffer: sourceview5::Buffer) {
        // The theme may have changed since it was shown.
        buffer.set_style_scheme(self.text().style_scheme().as_ref());
        self.edit.set_buffer(Some(&buffer));
        self.buffer.replace(buffer);
        self.find_in_buffer();
    }

    /// What every buffer of the editor does when it changes or its caret moves.
    pub fn wire_buffer(&self, buffer: &sourceview5::Buffer) {
        buffer.set_highlight_syntax(false);
        buffer.set_implicit_trailing_newline(false);
        presentation::mark_long(buffer);
        let ui = self.clone();
        buffer.connect_changed(move |_| {
            ui.text_changed();
            ui.follow_caret();
        });
        let ui = self.clone();
        buffer.connect_cursor_position_notify(move |_| {
            // The candidates belong to one place of the caret in the editor.
            // While someone types they are renewed.
            let left = |c: &Completion| c.belongs(&ui) && !c.current(&ui);
            let moved = ui.completion.borrow().as_ref().map(left);
            if moved == Some(true) {
                ui.hide_suggestions();
            }
            ui.follow_caret();
            ui.spell_left();
            ui.update_matches();
            if ui.text().has_selection() {
                ui.count_soon();
            }
        });
        let ui = self.clone();
        buffer.connect_has_selection_notify(move |_| ui.count_soon());
        let ui = self.clone();
        buffer.connect_mark_set(move |_, _, mark| {
            if !ui.injecting.get()
                && !ui.composing.get()
                && ui.mode.get() == Mode::Live
                && matches!(mark.name().as_deref(), Some("insert" | "selection_bound"))
            {
                ui.reveal_selection();
            }
        });
    }
}
