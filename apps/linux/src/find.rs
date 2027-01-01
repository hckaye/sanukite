use super::*;

pub(crate) struct FindBar {
    pub area: gtk::Box,
    query: gtk::Entry,
    replacement: gtk::Entry,
    replace_row: gtk::Box,
    expand: gtk::ToggleButton,
    arrow: gtk::DrawingArea,
    case: gtk::ToggleButton,
    words: gtk::ToggleButton,
    regex: gtk::ToggleButton,
    previous: gtk::Button,
    next: gtk::Button,
    replace: gtk::Button,
    all: gtk::Button,
    close: gtk::Button,
    counter: gtk::Label,
    context: RefCell<sourceview5::SearchContext>,
    /// The match that is marked, and the version of the text that it belongs to.
    marked: Cell<Option<(i32, i32, u64)>>,
    /// Where the search began, and in which version of the text. Other words are looked for from
    /// there, not from a match of the letters before.
    origin: Cell<Option<(i32, u64)>>,
}

fn toggle(label: &str, name: &str) -> gtk::ToggleButton {
    let b = named(gtk::ToggleButton::with_label(label), name);
    b.set_tooltip_text(Some(name));
    b.add_css_class("flat");
    b
}

impl FindBar {
    pub fn new(buffer: &sourceview5::Buffer) -> Self {
        let settings = sourceview5::SearchSettings::builder()
            .wrap_around(true)
            .case_sensitive(false)
            .build();
        let context = sourceview5::SearchContext::new(buffer, Some(&settings));
        let area = gtk::Box::new(Vertical, 4);
        area.add_css_class("find");
        area.set_visible(false);
        let row = gtk::Box::new(Horizontal, 3);
        let expand = toggle("", t("Replace"));
        let arrow = icon(Icon::Fold);
        expand.set_child(Some(&arrow));
        let query = named(gtk::Entry::new(), t("Find in note"));
        query.set_placeholder_text(Some(t("Find")));
        query.set_hexpand(true);
        query.set_width_chars(8);
        let counter = caption("");
        counter.add_css_class("counter");
        let case = toggle("Aa", t("Match case"));
        let words = toggle("", t("Whole words"));
        words.set_child(Some(&icon(Icon::Words)));
        let regex = toggle(".*", t("Regular expression"));
        let previous = icon_button(Icon::Up, t("Previous match   Shift+Enter"));
        let next = icon_button(Icon::Down, t("Next match   Enter"));
        let close = icon_button(Icon::Close, t("Close   Esc"));
        row.append(&expand);
        row.append(&query);
        row.append(&counter);
        row.append(&case);
        row.append(&words);
        row.append(&regex);
        row.append(&previous);
        row.append(&next);
        row.append(&close);
        area.append(&row);
        let replace_row = gtk::Box::new(Horizontal, 3);
        replace_row.set_margin_start(36);
        replace_row.set_visible(false);
        let replacement = named(gtk::Entry::new(), t("Replace with"));
        replacement.set_placeholder_text(Some(t("Replace with")));
        replacement.set_hexpand(true);
        replacement.set_width_chars(8);
        let replace = gtk::Button::with_label(t("Replace"));
        let all = gtk::Button::with_label(t("Replace all"));
        replace_row.append(&replacement);
        replace_row.append(&replace);
        replace_row.append(&all);
        area.append(&replace_row);
        Self {
            area,
            query,
            replacement,
            replace_row,
            expand,
            arrow,
            case,
            words,
            regex,
            previous,
            next,
            replace,
            all,
            close,
            counter,
            context: RefCell::new(context),
            marked: Default::default(),
            origin: Default::default(),
        }
    }

    fn context(&self) -> sourceview5::SearchContext {
        self.context.borrow().clone()
    }
}

impl Ui {
    fn count_matches(&self) {
        let ui = self.clone();
        self.find
            .context()
            .connect_occurrences_count_notify(move |_| ui.update_matches());
    }

    /// The editor shows another buffer, so that one is searched from now on.
    pub fn find_in_buffer(&self) {
        let settings = self.find.context().settings();
        let context = sourceview5::SearchContext::new(&self.text(), Some(&settings));
        self.find.context.replace(context);
        self.count_matches();
    }

    pub fn wire_find(&self) {
        let f = &self.find;
        let ui = self.clone();
        f.expand.connect_toggled(move |toggle| {
            let replace = toggle.is_active();
            show_icon(
                &ui.find.arrow,
                if replace { Icon::Unfold } else { Icon::Fold },
            );
            ui.find.replace_row.set_visible(replace);
            ui.find.query.grab_focus();
        });
        let ui = self.clone();
        f.query.connect_changed(move |_| ui.find_changed());
        let ui = self.clone();
        f.query.connect_activate(move |_| ui.find_next(true));
        for option in [&f.case, &f.words, &f.regex] {
            let ui = self.clone();
            option.connect_toggled(move |_| ui.find_changed());
        }
        for (b, forward) in [(&f.previous, false), (&f.next, true)] {
            let ui = self.clone();
            b.connect_clicked(move |_| ui.find_next(forward));
        }
        for (b, all) in [(&f.replace, false), (&f.all, true)] {
            let ui = self.clone();
            b.connect_clicked(move |_| ui.replace_match(all));
        }
        let ui = self.clone();
        f.replacement
            .connect_activate(move |_| ui.replace_match(false));
        let ui = self.clone();
        f.close.connect_clicked(move |_| {
            ui.hide_find();
            ui.focus_document();
        });
        self.count_matches();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
            if key == gdk::Key::Tab && modifiers.is_empty() && ui.find.replace_row.is_visible() {
                ui.find.replacement.grab_focus();
                ui.find.replacement.select_region(0, -1);
                return glib::Propagation::Stop;
            }
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && modifiers == gdk::ModifierType::SHIFT_MASK
            {
                ui.find_next(false);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        f.query.add_controller(keys);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
            if matches!(key, gdk::Key::ISO_Left_Tab | gdk::Key::Tab)
                && modifiers == gdk::ModifierType::SHIFT_MASK
            {
                ui.find.query.grab_focus();
                ui.find.query.select_region(0, -1);
                glib::Propagation::Stop
            } else if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && modifiers == gdk::ModifierType::CONTROL_MASK
            {
                ui.replace_match(true);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        f.replacement.add_controller(keys);
        for area in [
            f.area.upcast_ref::<gtk::Widget>(),
            self.edit.upcast_ref(),
            self.reader.upcast_ref(),
        ] {
            let keys = gtk::EventControllerKey::new();
            let ui = self.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape && ui.find.area.is_visible() && !ui.composing.get() {
                    ui.hide_find();
                    ui.focus_document();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            area.add_controller(keys);
        }
    }

    pub fn show_find(&self, replace: bool) {
        if self.busy.get() || self.composing.get() {
            return;
        }
        let read = self.mode.get() == Mode::Read;
        let buffer: gtk::TextBuffer = if read {
            self.reader.buffer()
        } else {
            self.text().upcast()
        };
        let f = &self.find;
        if let Some((start, end)) = buffer.selection_bounds()
            && start.line() == end.line()
            && end.offset() - start.offset() <= 1024
        {
            f.query.set_text(&buffer.text(&start, &end, true));
        }
        if read && replace {
            self.set_mode(self.edit_mode.get());
        }
        f.expand.set_sensitive(self.mode.get() != Mode::Read);
        f.expand.set_active(replace);
        self.hide_suggestions();
        if !f.area.is_visible() || self.text().has_selection() {
            let caret = self.text().cursor_position();
            let start = self
                .text()
                .selection_bounds()
                .map_or(caret, |b| b.0.offset());
            f.origin.set(Some((start, self.generation.get())));
        }
        f.area.set_visible(true);
        self.show_folds(false);
        self.find_changed();
        f.query.grab_focus();
        f.query.select_region(0, -1);
    }

    pub fn hide_find(&self) {
        let f = &self.find;
        if f.area.is_visible() {
            f.area.set_visible(false);
            f.context().settings().set_search_text(None);
            self.show_folds(false);
        }
    }

    fn find_changed(&self) {
        let f = &self.find;
        if !f.area.is_visible() {
            return;
        }
        let query = f.query.text();
        let settings = f.context().settings();
        settings.set_case_sensitive(f.case.is_active());
        settings.set_at_word_boundaries(f.words.is_active());
        settings.set_regex_enabled(f.regex.is_active());
        settings.set_search_text((!query.is_empty()).then_some(query.as_str()));
        let version = self.generation.get();
        let origin = f.origin.get().filter(|(_, of)| *of == version);
        if let Some((origin, _)) = origin {
            f.marked.set(None);
            self.text()
                .place_cursor(&self.text().iter_at_offset(origin));
        }
        if !query.is_empty() {
            self.select_match(true, true);
        }
        // Nothing was found: back to where it began.
        if let Some((origin, _)) = origin
            && f.marked.get().is_none()
        {
            if self.mode.get() == Mode::Read {
                let shown = self.reader.buffer();
                shown.place_cursor(&shown.iter_at_offset(origin));
            }
            self.show_spot(origin, Aim::Show(0.25));
        }
        self.update_matches();
    }

    pub fn update_matches(&self) {
        let f = &self.find;
        if !f.area.is_visible() {
            return;
        }
        let count = f.context().occurrences_count();
        let empty = f.query.text().is_empty();
        let invalid = f.regex.is_active() && !empty && f.context().regex_error().is_some();
        for b in [&f.previous, &f.next, &f.replace, &f.all] {
            b.set_sensitive(!invalid && !empty && count != 0);
        }
        if invalid {
            f.counter.set_text(t("Invalid regex"));
        } else if empty || count < 0 {
            f.counter.set_text("");
        } else if count == 0 {
            f.counter.set_text(t("No results"));
        } else {
            let pos = self
                .marked_match()
                .map_or(0, |(a, b)| f.context().occurrence_position(&a, &b));
            f.counter.set_text(&if pos > 0 {
                format!("{pos} / {count}")
            } else {
                tr!("{0} matches", count)
            });
        }
    }

    /// The marked match, or else what is selected. On X11 the text loses its selection as soon as
    /// something is selected in a field of this bar, so the bar keeps the match in mind.
    fn marked_match(&self) -> Option<(gtk::TextIter, gtk::TextIter)> {
        let text = self.text();
        text.selection_bounds().or_else(|| {
            let (start, end, version) = self.find.marked.get()?;
            let caret = text.cursor_position();
            (version == self.generation.get() && (caret == start || caret == end))
                .then(|| (text.iter_at_offset(start), text.iter_at_offset(end)))
        })
    }

    pub fn find_next(&self, forward: bool) {
        if !self.find.area.is_visible() {
            self.show_find(false);
        } else if !self.find.query.text().is_empty() {
            self.select_match(forward, false);
            // Whoever goes on from match to match starts from there.
            let marked = self.find.marked.get();
            self.find.origin.set(marked.map(|m| (m.0, m.2)));
        }
    }

    fn select_match(&self, forward: bool, include_current: bool) {
        let context = self.find.context();
        if context.regex_error().is_some() {
            return;
        }
        let at = match self.marked_match() {
            Some((_, b)) if forward && !include_current => b,
            Some((a, _)) => a,
            None => self.text().iter_at_offset(self.text().cursor_position()),
        };
        let found = if forward {
            context.forward(&at)
        } else {
            context.backward(&at)
        };
        if let Some((a, b, _)) = found {
            self.text().select_range(&b, &a);
            let place = (a.offset(), b.offset(), self.generation.get());
            self.find.marked.set(Some(place));
            self.show_spot(a.offset(), Aim::Show(0.25));
            self.show_read_selection();
        }
        self.update_matches();
    }

    fn replace_match(&self, all: bool) {
        let f = &self.find;
        if !self.can_edit() || f.query.text().is_empty() || f.context().regex_error().is_some() {
            return;
        }
        let replacement = f.replacement.text();
        let result = if all {
            f.context().replace_all(&replacement).map(|_| ())
        } else if let Some((mut a, mut b)) = self.marked_match()
            && f.context()
                .forward(&a)
                .is_some_and(|(x, y, _)| x == a && y == b)
        {
            let changed = f.context().replace(&mut a, &mut b, &replacement);
            if changed.is_ok() {
                self.text().place_cursor(&b);
            }
            changed
        } else {
            self.select_match(true, true);
            return;
        };
        // The buttons are of no use once nothing is left to replace.
        if [&f.replace, &f.all].iter().any(|b| b.has_focus()) {
            f.replacement.grab_focus_without_selecting();
        }
        if result.is_err() {
            self.report(t("Could not replace the selected text."));
        } else if !all {
            self.select_match(true, false);
        }
        self.update_matches();
    }
}
