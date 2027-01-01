//! The keys and commands that write Markdown. What they do is decided in the core, the same for
//! every client.
use super::*;
use sanukite::editing::{self, Lines};

/// The commands for the rows and the columns of a table, and what the core calls them.
pub(crate) const TABLE: [(&str, &str); 9] = [
    ("row-above", "rowAbove"),
    ("row-below", "rowBelow"),
    ("row-delete", "rowDelete"),
    ("column-before", "columnBefore"),
    ("column-after", "columnAfter"),
    ("column-delete", "columnDelete"),
    ("align-left", "alignLeft"),
    ("align-center", "alignCenter"),
    ("align-right", "alignRight"),
];

/// What to replace to turn the old text at a place into the new one: where, how many characters
/// go, and what comes instead.
fn differences(old: &str, new: &str, place: i32, found: &mut Vec<(i32, i32, String)>) {
    if old.matches('\n').count() == new.matches('\n').count() && old.contains('\n') {
        let mut place = place;
        for (old, new) in old.split('\n').zip(new.split('\n')) {
            differences(old, new, place, found);
            place += old.chars().count() as i32 + 1;
        }
        return;
    }
    // Text that is only put between something stays as it is.
    if let Some((before, after)) = new.split_once(old).filter(|_| !old.is_empty()) {
        for (at, text) in [(0, before), (old.chars().count() as i32, after)] {
            if !text.is_empty() {
                found.push((place + at, 0, text.to_owned()));
            }
        }
        return;
    }
    let same = |(a, b): &(char, char)| a == b;
    let (length, total) = (old.chars().count(), new.chars().count());
    let head = old.chars().zip(new.chars()).take_while(same).count();
    let room = length.min(total) - head;
    let ends = old.chars().rev().zip(new.chars().rev());
    let tail = ends.take(room).take_while(same).count();
    if head + tail < length.max(total) {
        let written = new.chars().skip(head).take(total - head - tail).collect();
        found.push((place + head as i32, (length - head - tail) as i32, written));
    }
}

/// The same for whole notes. Lines that both have stay as they are, wherever they stand.
pub(crate) fn changes(old: &str, new: &str) -> Vec<(i32, i32, String)> {
    let (old, new): (Vec<_>, Vec<_>) = (
        old.split_inclusive('\n').collect(),
        new.split_inclusive('\n').collect(),
    );
    let same = |(a, b): &(&&str, &&str)| a == b;
    let head = old.iter().zip(&new).take_while(same).count();
    let (old_rest, new_rest) = (&old[head..], &new[head..]);
    let ends = old_rest.iter().rev().zip(new_rest.iter().rev());
    let tail = ends.take_while(same).count();
    let (a, b) = (
        &old_rest[..old_rest.len() - tail],
        &new_rest[..new_rest.len() - tail],
    );
    let length = |lines: &[&str]| lines.iter().map(|l| l.chars().count() as i32).sum::<i32>();
    let mut found = vec![];
    let mut place = length(&old[..head]);
    // How many lines the rests have in common from each pair of places on. Texts that differ
    // in very many lines are replaced as a whole.
    let wide = b.len() + 1;
    let compared = a.len().saturating_mul(b.len()) <= 4_000_000;
    let mut common = vec![0u32; if compared { (a.len() + 1) * wide } else { 0 }];
    if compared {
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                common[i * wide + j] = if a[i] == b[j] {
                    common[(i + 1) * wide + j + 1] + 1
                } else {
                    common[(i + 1) * wide + j].max(common[i * wide + j + 1])
                };
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let (from, to) = (i, j);
        while (i < a.len() || j < b.len())
            && !(compared && i < a.len() && j < b.len() && a[i] == b[j])
        {
            let left = compared && i < a.len() && j < b.len();
            if i < a.len()
                && (j == b.len() || !left || common[(i + 1) * wide + j] >= common[i * wide + j + 1])
            {
                i += 1;
            } else {
                j += 1;
            }
        }
        differences(&a[from..i].concat(), &b[to..j].concat(), place, &mut found);
        place += length(&a[from..i]);
        while compared && i < a.len() && j < b.len() && a[i] == b[j] {
            place += a[i].chars().count() as i32;
            i += 1;
            j += 1;
        }
    }
    found
}

/// Where a place of the old text is after the changes: at the same words. `first` is whether a line
/// begins there.
pub(crate) fn follow(changes: &[(i32, i32, String)], place: i32, first: bool) -> i32 {
    let mut shift = 0;
    for (at, removed, written) in changes {
        let length = written.chars().count() as i32;
        if at + removed < place || *removed > 0 && at + removed == place {
            shift += length - removed;
        } else if *at < place {
            return at + shift + length.min(place - at);
        } else if *at == place && first && *removed == 0 && written.ends_with('\n') {
            // Lines that came above this one.
            shift += length;
        } else {
            break;
        }
    }
    place + shift
}

impl Ui {
    /// Runs one of them on the lines of the selection. False where the key keeps its own meaning.
    pub fn format(&self, action: &str) -> bool {
        if !self.can_edit() {
            return false;
        }
        let (start, end) = self.text().selection_bounds().unwrap_or_else(|| {
            let caret = self.text().iter_at_mark(&self.text().get_insert());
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
        // Enter and Tab depend on the list or the table that the line belongs to, so the lines
        // around it up to an empty one come along. A table changes as a whole.
        let table = TABLE.iter().any(|(id, _)| *id == action);
        let step = matches!(action, "line-up" | "line-down");
        if step {
            first.backward_line();
            if last.forward_line() && !last.ends_line() {
                last.forward_to_line_end();
            }
        }
        if table || matches!(action, "enter" | "indent" | "outdent") {
            const LIMIT: i32 = 20_000;
            let near = |far: i32| table || far < LIMIT;
            let filled = |a: &gtk::TextIter, b: &gtk::TextIter| {
                !self.text().text(a, b, true).trim().is_empty()
            };
            let mut above = first;
            while near(start.offset() - first.offset())
                && above.backward_line()
                && filled(&above, &first)
            {
                first = above;
            }
            let mut below = last;
            while near(last.offset() - stop.offset()) && below.forward_line() {
                let mut end = below;
                if !end.ends_line() {
                    end.forward_to_line_end();
                }
                if !filled(&below, &end) {
                    break;
                }
                last = end;
            }
        }
        let part = |a: &gtk::TextIter, b: &gtk::TextIter| self.text().text(a, b, true).to_string();
        let lines = Lines {
            before: part(&first, &start),
            selected: part(&start, &stop),
            after: part(&stop, &last),
        };
        let tab = self.edit.tab_width() as usize;
        let name = match action {
            "line-up" => "lineUp",
            "line-down" => "lineDown",
            _ => TABLE
                .iter()
                .find(|(id, _)| *id == action)
                .map_or(action, |(_, name)| *name),
        };
        let Some(next) = editing::edit(name, &lines, tab) else {
            return false;
        };
        // Only what differs is written, line by line and from the end. The view does not jump,
        // undo stays small, and the selection is never empty in between: on X11, GTK would drop
        // it, because the clipboard of the selection answers late.
        let base = first.offset();
        let mut end = base;
        let mut changes = vec![];
        let mut other = |old: String, new: String| {
            // Lines that change places are written as such.
            let found = self::changes(&old, &new);
            changes.extend(
                found
                    .into_iter()
                    .map(|(at, gone, new)| (base + at, gone, new)),
            );
        };
        let rows = |text: &str| text.matches('\n').count();
        let whole = |lines: &Lines| [&*lines.before, &lines.selected, &lines.after].concat();
        if step {
            other(whole(&lines), whole(&next));
        } else if rows(&lines.before) == rows(&next.before)
            && rows(&lines.after) == rows(&next.after)
        {
            for (old, new) in [
                (&lines.before, &next.before),
                (&lines.selected, &next.selected),
                (&lines.after, &next.after),
            ] {
                differences(old, new, end, &mut changes);
                end += old.chars().count() as i32;
            }
        } else {
            // The caret goes to another line.
            differences(&whole(&lines), &whole(&next), base, &mut changes);
        }
        let at = |n: i32| self.text().iter_at_offset(n);
        self.text().begin_user_action();
        for (place, removed, written) in changes.into_iter().rev() {
            self.text().delete(&mut at(place), &mut at(place + removed));
            self.text().insert(&mut at(place), &written);
        }
        let from = base + next.before.chars().count() as i32;
        let to = from + next.selected.chars().count() as i32;
        self.text().select_range(&at(to), &at(from));
        self.text().end_user_action();
        self.hold(false, 0, Aim::Caret);
        self.edit.grab_focus();
        true
    }

    /// Puts links to files or notes at the caret, one to a line. The core keeps tables, code and
    /// properties whole, so the links can land beside it.
    pub fn insert_links(&self, links: &str) {
        self.set_editable(true);
        let text = self.text();
        let (start, end) = text.selection_bounds().unwrap_or_else(|| {
            let caret = text.iter_at_mark(&text.get_insert());
            (caret, caret)
        });
        let (first, last) = text.bounds();
        let part = |a: &gtk::TextIter, b: &gtk::TextIter| text.text(a, b, true).to_string();
        let lines = Lines {
            before: part(&first, &start),
            selected: part(&start, &end),
            after: part(&end, &last),
        };
        let next = editing::insert(&lines, links);
        let whole = |lines: &Lines| [&*lines.before, &lines.selected, &lines.after].concat();
        let mut changes = vec![];
        differences(&whole(&lines), &whole(&next), 0, &mut changes);
        let at = |n: i32| text.iter_at_offset(n);
        text.begin_user_action();
        for (place, removed, written) in changes.into_iter().rev() {
            text.delete(&mut at(place), &mut at(place + removed));
            text.insert(&mut at(place), &written);
        }
        text.place_cursor(&at(next.before.chars().count() as i32));
        text.end_user_action();
        self.edit.grab_focus();
    }

    /// Backspace in front of the first letter of an indented line takes back one step.
    pub fn step_left(&self) -> bool {
        let text = self.text();
        if !self.can_edit() || text.has_selection() {
            return false;
        }
        let caret = text.iter_at_mark(&text.get_insert());
        let mut start = caret;
        start.set_line_offset(0);
        let lead = text.text(&start, &caret, true);
        if lead.len() < 2 || !lead.bytes().all(|b| b == b' ') {
            return false;
        }
        let mut end = caret;
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        let rest = text.text(&caret, &end, true);
        let marker = rest.split(' ').next().unwrap_or_default();
        if matches!(marker, "-" | "*" | "+")
            || marker.ends_with(['.', ')']) && marker[..marker.len() - 1].parse::<u32>().is_ok()
        {
            return self.format("outdent");
        }
        // The step is that of the lines above, where one of them stands further left.
        let tab = self.edit.tab_width() as usize;
        let mut step = (lead.len() - 1) / tab * tab;
        let mut above = start;
        for _ in 0..20 {
            if !above.backward_line() {
                break;
            }
            let mut end = above;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            let line = text.text(&above, &end, true);
            let spaces = line.len() - line.trim_start_matches(' ').len();
            if spaces < line.len() && spaces < lead.len() {
                step = step.max(spaces);
                break;
            }
        }
        let mut from = start;
        from.forward_chars(step as i32);
        text.begin_user_action();
        text.delete(&mut from, &mut caret.clone());
        text.end_user_action();
        self.hold(false, 0, Aim::Caret);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_from_outside_keeps_the_place_of_the_words() {
        let after = |old: &str, new: &str| {
            let found = changes(old, new);
            let mut text: Vec<char> = old.chars().collect();
            for (at, removed, written) in found.iter().rev() {
                let at = *at as usize;
                text.splice(at..at + *removed as usize, written.chars());
            }
            assert_eq!(text.into_iter().collect::<String>(), new);
            found
        };
        let old = "# 海\n\n一\n二\n三\n\n終わり";
        let new = "# 海と空\n\n一\n二\n新しい行\n三\n\n終わりです\n";
        let found = after(old, new);
        assert_eq!(found.len(), 3);
        for word in ["一", "二", "三", "終"] {
            let place = |text: &str| text[..text.find(word).unwrap()].chars().count() as i32;
            assert_eq!(follow(&found, place(old), true), place(new), "{word}");
        }
        // The caret at the end of the last word stays there.
        let end = old.chars().count() as i32;
        assert_eq!(follow(&found, end, false), new.chars().count() as i32 - 3);
        for (old, new) in [
            ("", "海"),
            ("海", ""),
            ("a\nb\nc\n", "c\na\nb\n"),
            ("a\nb", "a\nx\nb\ny"),
            ("一\n二\n三", "三\n二\n一"),
        ] {
            after(old, new);
        }
        let deleted = after("a\n海と空\nb", "a\nb");
        assert_eq!(follow(&deleted, 4, false), 2);
    }

    #[test]
    fn only_what_differs_is_written() {
        let of = |old, new| {
            let mut found = vec![];
            differences(old, new, 10, &mut found);
            found
        };
        assert!(of("海\n空", "海\n空").is_empty());
        assert_eq!(of("", "**"), [(10, 0, "**".to_owned())]);
        assert_eq!(
            of("海\n空", "- 海\n- 空"),
            [(10, 0, "- ".to_owned()), (12, 0, "- ".to_owned())]
        );
        assert_eq!(of("## 海", "# 海"), [(11, 1, String::new())]);
        assert_eq!(
            of("海", "```\n海\n```"),
            [(10, 0, "```\n".to_owned()), (11, 0, "\n```".to_owned())]
        );
    }
}
