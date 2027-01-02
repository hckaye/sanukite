//! The window of the settings. Every change takes effect at once. The groups, their order and
//! their words are the same on every client.
use super::*;

/// The files that wait for a short moment without a change before they are written.
#[derive(Default)]
struct Waiting {
    timer: Option<glib::SourceId>,
    preferences: bool,
    vault: bool,
    notes: bool,
}

struct Section {
    title: String,
    page: gtk::StackPage,
    rows: Vec<(String, gtk::Widget)>,
    groups: Vec<gtk::Box>,
    /// Shown while one of these rows is.
    sample: Option<(gtk::Box, Vec<String>)>,
}

pub(crate) struct Form {
    ui: Ui,
    pub dialog: gtk::Dialog,
    pages: gtk::Stack,
    sections: RefCell<Vec<Section>>,
    restores: RefCell<Vec<Rc<dyn Fn()>>>,
    problem: gtk::Label,
    nothing: gtk::Label,
    waiting: RefCell<Waiting>,
    /// How this vault treats daily notes and templates.
    notes: RefCell<Value>,
}

impl Form {
    fn section(&self, name: &str, title: &str) {
        let content = gtk::Box::new(Vertical, 12);
        content.add_css_class("preferences");
        let page = self.pages.add_titled(&scroll(&content), Some(name), title);
        self.sections.borrow_mut().push(Section {
            title: format!("{title} {}", sanukite::i18n::other_words(title)).to_lowercase(),
            page,
            rows: vec![],
            groups: vec![],
            sample: None,
        });
        self.group();
    }

    /// Another box of rows in the last section.
    pub fn group(&self) -> gtk::Box {
        let group = gtk::Box::new(Vertical, 8);
        group.add_css_class("group");
        let mut sections = self.sections.borrow_mut();
        let section = sections.last_mut().expect("a section comes first");
        let content = section.page.child().first_child();
        if let Some(content) = content
            .and_then(|port| port.first_child())
            .and_downcast::<gtk::Box>()
        {
            content.append(&group);
        }
        section.groups.push(group.clone());
        group
    }

    pub fn row(&self, title: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
        let mut sections = self.sections.borrow_mut();
        let section = sections.last_mut().expect("a section comes first");
        let row = row(
            section.groups.last().expect("a group comes first"),
            title,
            control,
        );
        let name = format!("{title} {}", sanukite::i18n::other_words(title)).to_lowercase();
        section.rows.push((name, row.clone().upcast()));
        row
    }

    /// Finds the last row by these words too.
    pub fn also(&self, words: &str) {
        let mut sections = self.sections.borrow_mut();
        if let Some((name, _)) = sections.last_mut().and_then(|s| s.rows.last_mut()) {
            *name = format!("{name} {}", words.to_lowercase());
        }
    }

    /// What the setting of the last row does, below its title.
    fn help(&self, words: &str) {
        let sections = self.sections.borrow();
        let rows = sections.last().and_then(|section| section.rows.last());
        let Some(row) = rows.and_then(|(_, row)| row.downcast_ref::<gtk::Box>()) else {
            return;
        };
        let (Some(title), Some(control)) = (row.first_child(), row.last_child()) else {
            return;
        };
        let label = commands::message(words);
        label.set_selectable(false);
        label.set_max_width_chars(40);
        label.add_css_class("explains");
        let lines = gtk::Box::new(Vertical, 0);
        row.remove(&title);
        lines.append(&title);
        lines.append(&label);
        row.prepend(&lines);
        describe(&control, words);
        drop(sections);
        self.also(words);
    }

    /// A row with an arrow that takes the control back to its default while it differs.
    pub fn setting<T: IsA<gtk::Widget> + Clone>(
        self: &Rc<Self>,
        title: &str,
        control: &T,
        property: &str,
        usual: impl Fn(&T) -> bool + 'static,
        restore: impl Fn(&T) + 'static,
    ) -> gtk::Box {
        let item = self.row(title, control);
        let hint = tr!("Reset {0}", title);
        let reset = named(
            gtk::Button::builder().child(&icon(Icon::Reset)).build(),
            &hint,
        );
        reset.add_css_class("flat");
        reset.set_valign(gtk::Align::Center);
        item.insert_child_after(&reset, item.first_child().as_ref());
        let arrow = reset.downgrade();
        let show = move |control: &T| {
            if let Some(arrow) = arrow.upgrade() {
                // Its place stays free, so that the controls stand below each other.
                let differs = !usual(control);
                arrow.set_opacity(f64::from(u8::from(differs)));
                arrow.set_sensitive(differs);
                arrow.set_tooltip_text(differs.then_some(hint.as_str()));
            }
        };
        show(control);
        control.connect_notify_local(Some(property), move |control, _| show(control));
        let owner = control.clone();
        let restore: Rc<dyn Fn()> = Rc::new(move || restore(&owner));
        self.restores.borrow_mut().push(restore.clone());
        let control = control.clone().upcast::<gtk::Widget>();
        reset.connect_clicked(move |_| {
            restore();
            control.grab_focus();
        });
        item
    }

    fn choice(
        self: &Rc<Self>,
        title: &str,
        labels: &[&str],
        selected: Option<usize>,
        initial: usize,
        apply: impl Fn(&Rc<Self>, usize) + 'static,
    ) {
        let list = gtk::DropDown::from_strings(labels);
        list.set_enable_search(labels.len() > 8);
        list.set_selected(selected.unwrap_or(initial) as u32);
        self.setting(
            title,
            &list,
            "selected",
            move |list| list.selected() == initial as u32,
            move |list| list.set_selected(initial as u32),
        );
        let form = Rc::downgrade(self);
        list.connect_selected_notify(move |list| {
            if let Some(form) = form.upgrade() {
                apply(&form, list.selected() as usize);
            }
        });
    }

    fn switch(
        self: &Rc<Self>,
        title: &str,
        on: bool,
        initial: bool,
        apply: impl Fn(&mut Preferences, bool) + 'static,
    ) {
        self.toggle(title, on, initial, move |form, on| {
            form.prefer(|preferences| apply(preferences, on));
        });
    }

    fn toggle(
        self: &Rc<Self>,
        title: &str,
        on: bool,
        initial: bool,
        apply: impl Fn(&Rc<Self>, bool) + 'static,
    ) {
        let switch = gtk::Switch::builder().active(on).build();
        self.setting(
            title,
            &switch,
            "active",
            move |switch| switch.is_active() == initial,
            move |switch| switch.set_active(initial),
        );
        let form = Rc::downgrade(self);
        switch.connect_active_notify(move |switch| {
            if let Some(form) = form.upgrade() {
                apply(&form, switch.is_active());
            }
        });
    }

    fn number(
        self: &Rc<Self>,
        title: &str,
        (from, to, step): (f64, f64, f64),
        value: f64,
        initial: f64,
        apply: impl Fn(&Rc<Self>, f64) + 'static,
    ) {
        let number = gtk::SpinButton::with_range(from, to, step);
        number.set_value(value);
        self.setting(
            title,
            &number,
            "value",
            move |number| (number.value() - initial).abs() < 0.01,
            move |number| number.set_value(initial),
        );
        let form = Rc::downgrade(self);
        number.connect_value_changed(move |number| {
            if let Some(form) = form.upgrade() {
                apply(&form, number.value());
            }
        });
    }

    fn font(
        self: &Rc<Self>,
        title: &'static str,
        now: &str,
        initial: &str,
        apply: impl Fn(&Rc<Self>, String) + 'static,
    ) {
        let size = self.ui.preferences.borrow().size();
        let button = gtk::FontButton::new();
        button.set_title(title);
        button.set_level(gtk::FontChooserLevel::empty());
        button.set_use_size(false);
        button.set_use_font(true);
        button.set_font_desc(&description(now, size));
        let family = |button: &gtk::FontButton| {
            let family = button.font_desc().and_then(|desc| desc.family());
            family.map(|name| name.to_string())
        };
        let (usual, default) = (initial.to_owned(), description(initial, size));
        self.setting(
            title,
            &button,
            "font-desc",
            move |button| family(button).is_none_or(|name| name == usual),
            move |button| button.set_font_desc(&default),
        );
        let form = Rc::downgrade(self);
        button.connect_font_desc_notify(move |button| {
            if let (Some(form), Some(name)) = (form.upgrade(), family(button)) {
                apply(&form, name);
            }
        });
    }

    fn link(&self, title: &str, word: &str, open: impl Fn(&Ui) + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(word);
        self.row(title, &button);
        let ui = self.ui.clone();
        button.connect_clicked(move |_| open(&ui));
        button
    }

    /// A row that only tells something.
    fn fact(&self, title: &str, value: &str) {
        self.row(title, &fact_label(value));
    }

    /// What a page is about, below its rows.
    fn explain(&self, words: &str) {
        let sections = self.sections.borrow();
        let group = sections.last().and_then(|section| section.groups.last());
        if let Some(group) = group {
            let label = commands::message(words);
            label.set_selectable(false);
            label.set_max_width_chars(40);
            label.add_css_class("explains");
            group.append(&label);
        }
    }

    /// Closes the window first.
    fn leave_for(&self, title: &str, word: &str, command: &'static str) {
        let dialog = self.dialog.downgrade();
        self.link(title, word, move |ui| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
            ui.dispatch(command);
        });
    }

    pub fn tell(&self, problem: Option<&str>) {
        self.problem.set_text(problem.unwrap_or_default());
        self.problem.set_visible(problem.is_some());
        if let Some(problem) = problem {
            notice::announce(&self.problem, problem, true);
        }
    }

    /// Changes what this device remembers for every vault.
    pub fn prefer(self: &Rc<Self>, change: impl FnOnce(&mut Preferences)) {
        change(&mut self.ui.preferences.borrow_mut());
        self.waiting.borrow_mut().preferences = true;
        self.keep_soon();
    }

    fn keep_soon(self: &Rc<Self>) {
        let form = self.clone();
        let timer = glib::timeout_add_local_once(Duration::from_millis(150), move || {
            form.waiting.borrow_mut().timer.take();
            form.keep();
        });
        if let Some(old) = self.waiting.borrow_mut().timer.replace(timer) {
            old.remove();
        }
    }

    fn keep(self: &Rc<Self>) {
        let waiting = self.waiting.take();
        if let Some(timer) = waiting.timer {
            timer.remove();
        }
        let ui = &self.ui;
        let mut result = Ok(());
        if waiting.preferences {
            ui.apply_preferences();
            result = Session::save_preferences(ui.preferences.borrow().clone());
            let ui = ui.clone();
            glib::idle_add_local_once(move || ui.refresh_formulas());
        }
        if waiting.vault {
            result = result.and(ui.remember());
        }
        if let Err(error) = result {
            self.tell(Some(&error.to_string()));
        }
        if waiting.notes {
            let (form, options) = (self.clone(), self.notes.borrow().clone());
            ui.spawn(move |ui| async move {
                if let Err(error) = ui.call("setNoteOptions", options).await {
                    form.tell(Some(&error.to_string()));
                }
                Ok(())
            });
        }
    }

    /// Shows what holds the words, in every section.
    fn narrow(&self, query: &str) {
        let query = query.trim().to_lowercase();
        let now = self.pages.visible_child();
        let (mut first, mut stays) = (None, false);
        for section in self.sections.borrow().iter() {
            let whole = section.title.contains(&query);
            let fits = |title: &String| whole || title.contains(&query);
            let mut found = false;
            for (title, row) in &section.rows {
                let shown = fits(title);
                row.set_visible(shown);
                found |= shown;
            }
            for group in &section.groups {
                let mut row = group.first_child();
                let mut some = false;
                while let Some(item) = row {
                    some |= item.get_visible();
                    row = item.next_sibling();
                }
                group.set_visible(some);
            }
            if let Some((sample, of)) = &section.sample {
                sample.set_visible(of.iter().any(|title| fits(title)));
            }
            section.page.set_visible(found);
            if found {
                let page = section.page.child();
                stays |= Some(&page) == now.as_ref();
                first.get_or_insert(page);
            }
        }
        self.pages.set_visible(first.is_some());
        self.nothing.set_visible(first.is_none());
        if let Some(first) = first.filter(|_| !stays) {
            self.pages.set_visible_child(&first);
        }
    }

    fn appearance(self: &Rc<Self>) {
        let now = self.ui.preferences.borrow().clone();
        let usual = Preferences::default();
        self.section("appearance", t("Appearance"));
        let languages = ["system", "ja", "en"];
        let chosen = languages.iter().position(|code| *code == now.language);
        let restart = gtk::Box::new(Horizontal, 16);
        let word = caption(t("The language changes at the next start."));
        word.set_hexpand(true);
        word.set_wrap(true);
        let again = gtk::Button::with_label(t("Restart now"));
        restart.append(&word);
        restart.append(&again);
        restart.set_visible(false);
        let (told, before) = (restart.clone(), now.language.clone());
        self.choice(
            t("Language"),
            &[t("System default"), "日本語", "English"],
            chosen,
            0,
            move |form, index| {
                form.prefer(|preferences| preferences.language = languages[index].into());
                told.set_visible(languages[index] != before);
            },
        );
        if let Some(group) = self.sections.borrow().last().and_then(|s| s.groups.last()) {
            group.append(&restart);
        }
        let form = Rc::downgrade(self);
        again.connect_clicked(move |_| {
            if let Some(form) = form.upgrade() {
                form.keep();
                form.ui.restart.set(true);
                form.dialog.close();
                form.ui.dispatch("close");
            }
        });
        let themes = [Theme::System, Theme::Light, Theme::Dark];
        let chosen = themes.iter().position(|theme| *theme == now.theme);
        self.choice(
            t("Theme"),
            &[t("System default"), t("Light"), t("Dark")],
            chosen,
            0,
            move |form, index| form.prefer(|now| now.theme = themes[index].clone()),
        );
        self.group();
        let prose = caption(t("Aa Bb Cc · 0123456789"));
        let mono = caption("0O iIl1  ( ) [ ] { } < >");
        let draw: Rc<dyn Fn(&Rc<Self>)> = {
            let (prose, mono) = (prose.clone(), mono.clone());
            Rc::new(move |form| {
                let now = form.ui.preferences.borrow();
                sample(&prose, &now.body, now.shown_size());
                sample(&mono, &now.code, now.shown_size());
            })
        };
        let show = draw.clone();
        self.font(t("Text font"), &now.body, &usual.body, move |form, name| {
            form.prefer(|preferences| preferences.body = name);
            show(form);
        });
        let show = draw.clone();
        self.font(t("Code font"), &now.code, &usual.code, move |form, name| {
            form.prefer(|preferences| preferences.code = name);
            show(form);
        });
        let show = draw.clone();
        let (size, initial) = (f64::from(now.size()), f64::from(usual.size));
        self.number(
            t("Font size"),
            (10.0, 48.0, 1.0),
            size,
            initial,
            move |form, value| {
                form.prefer(|preferences| preferences.size = value as i32);
                show(form);
            },
        );
        self.number(
            t("Line spacing"),
            (1.3, 2.2, 0.1),
            now.line_spacing(),
            usual.line_spacing,
            |form, value| form.prefer(|now| now.line_spacing = (value * 10.0).round() / 10.0),
        );
        draw(self);
        let preview = self.group();
        for label in [&prose, &mono] {
            label.add_css_class("sample");
            label.set_max_width_chars(24);
            preview.append(label);
        }
        if let Some(section) = self.sections.borrow_mut().last_mut() {
            section.groups.pop();
            let of = [t("Text font"), t("Code font"), t("Font size")];
            section.sample = Some((preview, of.map(str::to_lowercase).to_vec()));
        }
        self.group();
        for (title, on, initial, apply) in [
            (
                t("Limit line width"),
                now.readable,
                usual.readable,
                (|now, on| now.readable = on) as fn(&mut Preferences, bool),
            ),
            (
                t("Show character count"),
                now.show_count,
                usual.show_count,
                |now, on| now.show_count = on,
            ),
            (
                t("Show editing toolbar"),
                now.show_tools,
                usual.show_tools,
                |now, on| now.show_tools = on,
            ),
        ] {
            self.switch(title, on, initial, apply);
        }
    }

    fn editor(self: &Rc<Self>) {
        let now = self.ui.preferences.borrow().clone();
        let usual = Preferences::default();
        self.section("editor", t("Editor"));
        let views = [Mode::Live, Mode::Source, Mode::Split, Mode::Read];
        self.choice(
            t("Default view"),
            &views.map(Mode::label),
            views.iter().position(|mode| *mode == now.view()),
            0,
            move |form, index| {
                form.prefer(|now| now.default_view = views[index].action().into());
                // The open vault has it from now on. A page without text is for writing.
                let blank = form.ui.page.borrow().version.is_empty();
                if !form.ui.busy.get() && !(blank && views[index] == Mode::Read) {
                    form.ui.set_mode(views[index]);
                    form.arrange(|_| ());
                }
            },
        );
        self.switch(
            t("Continue lists on Enter"),
            now.continue_lists,
            usual.continue_lists,
            |now, on| now.continue_lists = on,
        );
        self.switch(
            t("Paste web pages as Markdown"),
            now.paste_markdown,
            usual.paste_markdown,
            |now, on| now.paste_markdown = on,
        );
        self.help(t("Headings, lists, links and tables keep their form."));
        self.switch(t("Wrap long lines"), now.wrap, usual.wrap, |now, on| {
            now.wrap = on
        });
        // Earlier versions offered every width from 2 to 8.
        let mut widths = vec![2, 4, 8];
        if !widths.contains(&now.tab_width) {
            widths.push(now.tab_width);
            widths.sort();
        }
        let labels: Vec<_> = widths.iter().map(u32::to_string).collect();
        let place = |width: u32| widths.iter().position(|w| *w == width);
        let (chosen, initial) = (place(now.tab_width), place(usual.tab_width).unwrap_or(0));
        self.choice(
            t("Indent size"),
            &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            chosen,
            initial,
            move |form, index| form.prefer(|now| now.tab_width = widths[index]),
        );
        self.switch(
            t("Spell check"),
            now.spell_check,
            usual.spell_check,
            |now, on| now.spell_check = on,
        );
        if let Some((_, row)) = self.sections.borrow().last().and_then(|s| s.rows.last()) {
            self.ui.note_dictionaries(row);
        }
        let delays = [300, 500, 1000, 2000];
        self.choice(
            t("Auto-save delay"),
            &["300 ms", "500 ms", "1 s", "2 s"],
            delays.iter().position(|delay| *delay == now.save_delay),
            0,
            move |form, index| form.prefer(|now| now.save_delay = delays[index]),
        );
        self.switch(
            t("Line numbers"),
            now.line_numbers,
            usual.line_numbers,
            |now, on| now.line_numbers = on,
        );
    }

    /// Changes what this device remembers for the open vault.
    fn arrange(self: &Rc<Self>, change: impl FnOnce(&mut Session)) {
        change(&mut self.ui.config.borrow_mut());
        self.waiting.borrow_mut().vault = true;
        self.keep_soon();
    }

    fn files(self: &Rc<Self>) {
        self.section("files", t("Files and links"));
        let config = self.ui.config.borrow().clone();
        self.choice(
            t("New note location"),
            &[t("Vault root"), t("Current folder")],
            Some(usize::from(config.new_note_in_folder)),
            0,
            |form, index| form.arrange(|vault| vault.new_note_in_folder = index == 1),
        );
        let mut folders = vec![None, Some(String::new()), Some(".".into())];
        let known = self.ui.directories.borrow();
        let others = known
            .iter()
            .filter(|path| path.as_str() != t("Attachments"));
        folders.extend(others.cloned().map(Some));
        if !folders.contains(&config.attachment_folder) {
            folders.push(config.attachment_folder.clone());
        }
        let mut names = vec![t("Attachments"), t("Vault root"), t("Same folder as note")];
        names.extend(folders.iter().skip(3).filter_map(Option::as_deref));
        let chosen = folders.iter().position(|p| *p == config.attachment_folder);
        let places = folders.clone();
        self.choice(
            t("Attachment folder"),
            &names,
            chosen,
            0,
            move |form, index| {
                form.arrange(|vault| vault.attachment_folder = places[index].clone())
            },
        );
        let orders = ["name", "nameDescending", "changed"];
        self.choice(
            t("Sort by"),
            &[
                t("Name (A to Z)"),
                t("Name (Z to A)"),
                t("Latest change first"),
            ],
            orders.iter().position(|order| *order == config.sort),
            0,
            move |form, index| {
                gio::prelude::ActionGroupExt::activate_action(
                    &form.ui.win,
                    "sort",
                    Some(&orders[index].to_variant()),
                );
            },
        );
        self.toggle(
            t("Show attachments"),
            config.show_attachments,
            false,
            |form, on| form.ui.show_attachments(on),
        );
    }

    fn daily(self: &Rc<Self>) {
        self.section("daily", t("Daily notes and templates"));
        let under = |first: &str, paths: Vec<String>| -> Vec<(String, String)> {
            std::iter::once((String::new(), first.to_owned()))
                .chain(paths.into_iter().map(|path| (path.clone(), path)))
                .collect()
        };
        let folders: Vec<String> = self.ui.directories.borrow().iter().cloned().collect();
        let notes = self.ui.filenames.borrow().clone();
        let formats = [
            "YYYY-MM-DD",
            "YYYYMMDD",
            "YYYY/MM/YYYY-MM-DD",
            "YYYY年MM月DD日",
        ];
        for (key, title, mut choices) in [
            (
                "dailyFolder",
                t("Daily notes folder"),
                under(t("Vault root"), folders.clone()),
            ),
            (
                "dateFormat",
                t("Date format"),
                formats.map(|f| (f.to_owned(), f.to_owned())).to_vec(),
            ),
            (
                "dailyTemplate",
                t("Daily note template"),
                under(t("None"), notes),
            ),
            (
                "templateFolder",
                t("Templates folder"),
                under(t("Automatic"), folders),
            ),
        ] {
            let now = self.notes.borrow()[key]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let chosen = choices.iter().position(|(value, _)| *value == now);
            let chosen = chosen.unwrap_or_else(|| {
                // It may be gone. It stays until someone chooses another one.
                choices.push((now.clone(), now));
                choices.len() - 1
            });
            let labels: Vec<_> = choices.iter().map(|(_, label)| label.as_str()).collect();
            let values: Vec<_> = choices.iter().map(|(value, _)| value.clone()).collect();
            self.choice(title, &labels, Some(chosen), 0, move |form, index| {
                form.notes.borrow_mut()[key] = json!(values[index]);
                form.waiting.borrow_mut().notes = true;
                form.keep_soon();
            });
        }
    }

    fn others(self: &Rc<Self>) {
        self.section("sync", t("Sync"));
        let state = {
            let config = self.ui.config.borrow();
            let status = self.ui.status.borrow();
            match &config.peer {
                Some(peer) => format!("{peer} · {status}"),
                None if config.os_folder => status.clone(),
                None => t("On this device").to_owned(),
            }
        };
        let linked = self.ui.config.borrow().peer.is_some();
        self.fact(t("Sync status"), &state);
        self.leave_for(
            t("Sync and conflicts"),
            if linked { t("Open") } else { t("Set up sync") },
            "sync",
        );
        self.explain(t(
            "Notes and attachments sync both ways, including deletions. Conflicting versions are kept for review.",
        ));
        self.section("ai", t("AI"));
        let (provider, address) = self.ui.assistant.state();
        self.fact(t("AI panel"), &provider);
        let parent = self.dialog.downgrade();
        let shown = Rc::new(RefCell::new(None::<gtk::Label>));
        let value = shown.clone();
        let connection = self.link(t("OpenAI-compatible API"), t("Connection…"), move |ui| {
            if let Some(parent) = parent.upgrade() {
                let value = value.clone();
                ui.spawn(move |ui| async move {
                    let result = ui.edit_connection(&parent).await;
                    if let Some(value) = &*value.borrow() {
                        value.set_text(&ui.assistant.state().1);
                    }
                    result
                });
            }
        });
        connection.set_sensitive(!self.ui.sending.get());
        if let Some(row) = connection.parent().and_downcast::<gtk::Box>() {
            let value = fact_label(&address);
            row.insert_child_after(&value, row.first_child().as_ref());
            shown.replace(Some(value));
        }
        self.explain(t(
            "The AI panel uses Codex, Claude Code or Gemini CLI on this computer, or an OpenAI-compatible API. Install one of them or enter an address.",
        ));
        self.section("keys", t("Keyboard shortcuts"));
        self.ui.list_keys(self);
        self.section("help", t("Help"));
        let pages = self.pages.clone();
        self.link(t("Keyboard shortcuts"), t("Show"), move |_| {
            pages.set_visible_child_name("keys");
        });
        self.leave_for(t("Manual"), t("Open in browser"), "help");
        self.leave_for(t("About Sanukite"), t("Show"), "about");
    }
}

fn fact_label(value: &str) -> gtk::Label {
    let label = caption(value);
    label.set_xalign(1.0);
    label.set_max_width_chars(34);
    label.set_tooltip_text((!value.is_empty()).then_some(value));
    label.add_css_class("fact");
    label
}

impl Ui {
    pub async fn preferences_dialog(&self, start: &str) -> Result<()> {
        let root = self.root();
        let options = self.call("noteOptions", json!({})).await;
        if root != self.root() || self.close.get() || self.busy.get() {
            return Ok(());
        }
        let content = gtk::Box::new(Vertical, 8);
        let filter = named(gtk::SearchEntry::new(), t("Search settings"));
        filter.set_placeholder_text(Some(t("Search settings")));
        content.append(&filter);
        let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        let sidebar = gtk::StackSidebar::builder()
            .stack(&pages)
            .hexpand(false)
            .width_request((230. * text_scale()).min(f64::from(self.win.width()) * 0.4) as i32)
            .build();
        open::pass_with_tab(&sidebar);
        let sheet = gtk::Box::new(Horizontal, 16);
        sheet.append(&sidebar);
        sheet.append(&pages);
        content.append(&sheet);
        let nothing = caption(t("No results"));
        nothing.set_vexpand(true);
        nothing.set_valign(gtk::Align::Start);
        nothing.set_visible(false);
        content.append(&nothing);
        let problem = gtk::Label::builder().wrap(true).xalign(0.0).build();
        problem.add_css_class("problem");
        problem.set_visible(false);
        content.append(&problem);
        let dialog = self.dialog(t("Settings"), &content);
        // Large text gets more room where the window of the App has it.
        let wide = (740. * side_scale()).min(f64::from(self.win.width()));
        dialog.set_default_size((wide as i32).max(740), 600);
        commands::dismiss_filter(&dialog, &filter);
        let form = Rc::new(Form {
            ui: self.clone(),
            dialog: dialog.clone(),
            pages: pages.clone(),
            sections: Default::default(),
            restores: Default::default(),
            problem,
            nothing,
            waiting: Default::default(),
            notes: Default::default(),
        });
        form.appearance();
        form.editor();
        form.files();
        match options {
            Ok(options) => {
                form.notes.replace(options);
                form.daily();
            }
            Err(error) => form.tell(Some(&error.to_string())),
        }
        form.others();
        let mut row = sidebar.first_child();
        while let Some(widget) = row {
            row = widget.first_child().or_else(|| widget.next_sibling());
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                may_break(label);
                label.set_xalign(0.0);
            }
            // Out of the row again, to the next one.
            let mut above = widget;
            while row.is_none() && above != sidebar {
                let Some(parent) = above.parent() else { break };
                row = (parent != sidebar).then(|| parent.next_sibling()).flatten();
                above = parent;
            }
        }
        let narrowed = Rc::downgrade(&form);
        filter.connect_search_changed(move |field| {
            if let Some(form) = narrowed.upgrade() {
                form.narrow(&field.text());
            }
        });
        pages.set_visible_child_name(start);
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&filter));
        dialog.add_button(t("Reset to defaults"), gtk::ResponseType::Apply);
        dialog.add_button(t("Close"), gtk::ResponseType::Close);
        while dialog.run_future().await == gtk::ResponseType::Apply {
            let question =
                commands::message(t("All settings on these pages return to their defaults."));
            let title = t("Reset the settings?");
            let answer = self.ask_in(&dialog, title, &question, t("Reset"), "");
            if answer.await == gtk::ResponseType::Accept {
                // One that was exchanged could not go back while the other one has its keys.
                self.usual_keys();
                form.prefer(|_| ());
                let restores = form.restores.borrow().clone();
                for restore in restores {
                    restore();
                }
            }
        }
        dialog.close();
        form.keep();
        Ok(())
    }
}
