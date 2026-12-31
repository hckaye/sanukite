//! The keys and commands that write Markdown. What they do is decided in the core, the same for
//! every client.
use super::*;
use sanukite::editing::{self, Lines};

impl Ui {
    /// Runs one of them on the lines of the selection. False where the key keeps its own meaning.
    pub fn format(&self, action: &str) -> bool {
        if !self.can_edit() {
            return false;
        }
        let (start, end) = self.text.selection_bounds().unwrap_or_else(|| {
            let caret = self.text.iter_at_mark(&self.text.get_insert());
            (caret, caret)
        });
        let (mut first, mut last) = (start, end);
        first.set_line_offset(0);
        // Whole lines that are selected end before the line below them.
        if last.starts_line() && last > start {
            last.backward_char();
        }
        let stop = if last < end { last } else { end };
        if !last.ends_line() {
            last.forward_to_line_end();
        }
        let part = |a: &gtk::TextIter, b: &gtk::TextIter| self.text.text(a, b, true).to_string();
        let lines = Lines {
            before: part(&first, &start),
            selected: part(&start, &stop),
            after: part(&stop, &last),
        };
        let tab = self.edit.tab_width() as usize;
        let Some(next) = editing::edit(action, &lines, tab) else {
            return false;
        };
        let old = lines.before + &lines.selected + &lines.after;
        let new = format!("{}{}{}", next.before, next.selected, next.after);
        // Only what differs is replaced, so the view does not jump and undo stays small.
        let same = |(a, b): &(char, char)| a == b;
        let head = old.chars().zip(new.chars()).take_while(same).count();
        let room = old.chars().count().min(new.chars().count()) - head;
        let tail = old
            .chars()
            .rev()
            .zip(new.chars().rev())
            .take(room)
            .take_while(same)
            .count();
        let base = first.offset();
        let at = |n: usize| self.text.iter_at_offset(base + n as i32);
        let middle: String = {
            let count = new.chars().count();
            new.chars().skip(head).take(count - head - tail).collect()
        };
        self.text.begin_user_action();
        let mut place = at(head);
        self.text
            .delete(&mut place, &mut at(old.chars().count() - tail));
        self.text.insert(&mut place, &middle);
        let from = next.before.chars().count();
        let to = from + next.selected.chars().count();
        self.text.select_range(&at(to), &at(from));
        self.text.end_user_action();
        self.edit.scroll_mark_onscreen(&self.text.get_insert());
        self.edit.grab_focus();
        true
    }

    /// Makes the text of notes larger or smaller by some steps, or takes the default for 0.
    pub fn resize_text(&self, steps: i32) {
        let changed = {
            let mut preferences = self.preferences.borrow_mut();
            let before = preferences.size();
            preferences.resize(steps);
            preferences.size() != before
        };
        if changed {
            self.apply_preferences();
            if let Err(error) = Session::save_preferences(self.preferences.borrow().clone()) {
                self.report(&error.to_string());
            }
        }
        self.inform(&tr!("Text size: {0}", self.preferences.borrow().size()));
    }

    pub fn wire_text_size(&self) {
        for pane in [&self.source_pane, &self.read_pane] {
            let wheel = gtk::EventControllerScroll::new(
                gtk::EventControllerScrollFlags::VERTICAL
                    | gtk::EventControllerScrollFlags::DISCRETE,
            );
            wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            wheel.connect_scroll(move |wheel, _, by| {
                let held = wheel.current_event_state() & gtk::accelerator_get_default_mod_mask();
                if held != gdk::ModifierType::CONTROL_MASK {
                    return glib::Propagation::Proceed;
                }
                ui.resize_text(if by < 0.0 { 1 } else { -1 });
                glib::Propagation::Stop
            });
            pane.add_controller(wheel);
        }
    }
}
