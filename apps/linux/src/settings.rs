use super::*;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Preferences {
    language: String,
    theme: Theme,
    body: String,
    code: String,
    size: i32,
    tab_width: u32,
    line_numbers: bool,
    wrap: bool,
    readable: bool,
    pub continue_lists: bool,
    pub sidebar_widths: [i32; 2],
    /// What the desktop said last, for the first frame of the next start.
    pub desktop: look::Desktop,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme: Theme::System,
            body: "Sans".into(),
            code: "Monospace".into(),
            size: 17,
            tab_width: 4,
            line_numbers: false,
            wrap: true,
            readable: false,
            continue_lists: true,
            sidebar_widths: [246, 220],
            desktop: Default::default(),
        }
    }
}

impl Preferences {
    pub fn size(&self) -> i32 {
        self.size.clamp(10, 48)
    }
    pub fn resize(&mut self, steps: i32) {
        self.size = if steps == 0 {
            Self::default().size
        } else {
            (self.size() + steps).clamp(10, 48)
        };
    }
    pub fn families(&self) -> (String, String) {
        (self.body.clone(), self.code.clone())
    }
    pub fn set_language(&self) {
        let choice = std::env::var("SANUKITE_LANGUAGE").unwrap_or_else(|_| self.language.clone());
        if matches!(choice.as_str(), "ja" | "en") {
            sanukite::i18n::set_language(&choice);
        } else {
            let languages = glib::language_names();
            sanukite::i18n::set_language(languages.first().map_or("en", |v| v.as_str()));
        }
    }
}

fn font_field(label: &'static str) -> gtk::FontButton {
    let button = named(gtk::FontButton::new(), label);
    button.set_title(label);
    button.set_level(gtk::FontChooserLevel::empty());
    button.set_use_size(false);
    button.set_use_font(true);
    button
}

fn family(button: &gtk::FontButton, fallback: &str) -> String {
    button
        .font_desc()
        .and_then(|desc| desc.family())
        .map_or_else(|| fallback.to_string(), |value| value.to_string())
}

fn group(page: &gtk::Box) -> gtk::Box {
    let group = gtk::Box::new(Vertical, 8);
    group.add_css_class("group");
    page.append(&group);
    group
}

pub(crate) fn row(group: &gtk::Box, title: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 16);
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_mnemonic_widget(Some(control));
    speak_as(control, title);
    control.set_valign(gtk::Align::Center);
    row.append(&label);
    row.append(control);
    group.append(&row);
    row
}

fn setting<T: IsA<gtk::Widget> + Clone>(
    group: &gtk::Box,
    title: &str,
    control: &T,
    restore: impl Fn(&T) + 'static,
) {
    let item = row(group, title, control);
    let hint = tr!("Reset {0}", title);
    let reset = named(
        gtk::Button::builder().child(&icon(Icon::Reset)).build(),
        &hint,
    );
    reset.set_tooltip_text(Some(&hint));
    reset.add_css_class("flat");
    let control = control.clone();
    reset.connect_clicked(move |_| restore(&control));
    item.append(&reset);
}

fn filter_settings(group: &gtk::Box, query: &str) -> bool {
    let mut row = group.first_child();
    let mut any = false;
    while let Some(item) = row {
        let matches = query.is_empty()
            || item
                .first_child()
                .and_then(|w| w.downcast::<gtk::Label>().ok())
                .is_some_and(|l| l.text().to_lowercase().contains(query));
        item.set_visible(matches);
        any |= matches;
        row = item.next_sibling();
    }
    group.set_visible(any);
    any
}

struct NoteOption {
    key: &'static str,
    values: Vec<String>,
    control: gtk::DropDown,
}

impl NoteOption {
    fn new(
        group: &gtk::Box,
        options: &Value,
        key: &'static str,
        title: &str,
        default_label: &str,
        mut values: Vec<String>,
    ) -> Self {
        let current = options[key].as_str().unwrap_or_default();
        let index = values.iter().position(|v| v == current).unwrap_or_else(|| {
            values.push(current.to_string());
            values.len() - 1
        });
        let mut labels = values.iter().map(String::as_str).collect::<Vec<_>>();
        if labels[0].is_empty() {
            labels[0] = default_label;
        }
        let control = gtk::DropDown::from_strings(&labels);
        control.set_enable_search(labels.len() > 8);
        control.set_selected(index as u32);
        setting(group, title, &control, |w| w.set_selected(0));
        Self {
            key,
            values,
            control,
        }
    }
}

// Allow font names such as "Source Sans 3" without interpreting digits as a size.
fn description(name: &str, size: i32) -> gtk::pango::FontDescription {
    let mut desc = gtk::pango::FontDescription::new();
    desc.set_family(name);
    desc.set_absolute_size(f64::from(size * gtk::pango::SCALE));
    desc
}

fn sample(label: &gtk::Label, font: &str, size: i32) {
    let attrs = gtk::pango::AttrList::new();
    attrs.insert(gtk::pango::AttrFontDesc::new(&description(font, size)));
    label.set_attributes(Some(&attrs));
}

fn css_family(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    clean.replace('\\', "\\\\").replace('"', "\\\"")
}

impl Preferences {
    /// The letters of formulas are smaller than those of the text around them.
    pub fn formula_size(&self) -> i32 {
        (f64::from(self.size.clamp(10, 48)) * 1.12).round() as i32
    }
}
impl Ui {
    pub fn update_margins(&self) {
        let prefs = self.preferences.borrow();
        let base = if self.mode.get() == Mode::Split {
            18
        } else {
            34
        };
        let width = prefs.size.clamp(10, 48) * 38;
        // The width of the pane, since a table or a rule can hold the text itself wider.
        for (view, pane) in [
            (self.edit.upcast_ref::<gtk::TextView>(), &self.source_pane),
            (&self.reader, &self.read_pane),
        ] {
            let margin = if prefs.readable {
                ((pane.hadjustment().page_size() as i32 - width) / 2).max(base)
            } else {
                base
            };
            view.set_left_margin(margin);
            view.set_right_margin(margin);
        }
        self.size_note_previews();
    }

    pub fn apply_preferences(&self) {
        let prefs = self.preferences.borrow();
        if let Some(settings) = gtk::Settings::default() {
            let system = self.desktop.get();
            match prefs.theme {
                Theme::System => {
                    settings.reset_property("gtk-application-prefer-dark-theme");
                    if system.dark {
                        settings.set_gtk_application_prefer_dark_theme(true);
                    }
                }
                Theme::Light => settings.set_gtk_application_prefer_dark_theme(false),
                Theme::Dark => settings.set_gtk_application_prefer_dark_theme(true),
            }
            let dark = settings.is_gtk_application_prefer_dark_theme()
                || matches!(prefs.theme, Theme::System)
                    && settings
                        .gtk_theme_name()
                        .is_some_and(|name| name.to_lowercase().contains("dark"));
            let schemes = sourceview5::StyleSchemeManager::default();
            let scheme = schemes
                .scheme(if dark { "Adwaita-dark" } else { "Adwaita" })
                .or_else(|| schemes.scheme(if dark { "classic-dark" } else { "classic" }));
            self.text().set_style_scheme(scheme.as_ref());
            self.update_source_theme();
            let contrast = system.contrast
                || settings
                    .gtk_theme_name()
                    .is_some_and(|name| name.to_lowercase().contains("contrast"));
            let palette = look::Palette::choose(dark, contrast);
            self.palette.set(palette);
            self.colors.load_from_data(&palette.css());
            for name in ["task", "ref"] {
                if let Some(tag) = self.text().tag_table().lookup(name) {
                    tag.set_foreground(Some(palette.jade));
                }
            }
            for (name, on_light, on_dark) in crate::presentation::CALLOUTS {
                let color = if dark { on_dark } else { on_light };
                let table = self.text().tag_table();
                if let Some(tag) = table.lookup(&name.replace("callout", "title")) {
                    tag.set_foreground(Some(color));
                }
            }
            crate::reader::Reader::set_dark(&self.reader, dark);
            for (name, on_light, on_dark) in crate::presentation::CODE {
                if let Some(tag) = self.text().tag_table().lookup(name) {
                    tag.set_foreground(Some(if dark { on_dark } else { on_light }));
                }
            }
        }
        let size = prefs.size.clamp(10, 48);
        let body = css_family(&prefs.body);
        let code = css_family(&prefs.code);
        self.typography.load_from_data(&format!(
            ".manuscript {{ font: {size}px \"{body}\", sans-serif; }}\n\
             .source-document {{ font: {size}px \"{code}\", monospace; }}"
        ));
        for name in ["code", "listing", "box"] {
            if let Some(tag) = self.text().tag_table().lookup(name) {
                tag.set_family(Some(&prefs.code));
            }
        }
        // Lines stand 1.6 times the size of the text apart, whatever room the font asks for.
        let font = self.edit.create_pango_context();
        let metrics = font.metrics(Some(&description(&prefs.body, size)), None);
        let height = (metrics.ascent() + metrics.descent()) / gtk::pango::SCALE;
        let room = (size * 8 / 5 - height).max(2);
        for view in [self.edit.upcast_ref::<gtk::TextView>(), &self.reader] {
            view.set_pixels_above_lines(room / 2);
            view.set_pixels_inside_wrap(room);
            view.set_pixels_below_lines(room - room / 2 + 2);
        }
        // A step of a list is half as wide as the text is high.
        let space = self.edit.create_pango_layout(Some(" "));
        space.set_font_description(Some(&description(&prefs.body, size)));
        let table = self.text().tag_table();
        if let Some(tag) = table.lookup("depth") {
            tag.set_letter_spacing((size * gtk::pango::SCALE / 2 - space.size().0).max(0));
        }
        for (i, name) in presentation::HANGS.iter().enumerate() {
            if let Some(tag) = table.lookup(name) {
                tag.set_indent(-(i as i32 + 1) * size / 2);
            }
        }
        self.edit.set_tab_width(prefs.tab_width.clamp(2, 8));
        self.edit.set_show_line_numbers(prefs.line_numbers);
        self.edit.set_wrap_mode(if prefs.wrap {
            gtk::WrapMode::WordChar
        } else {
            gtk::WrapMode::None
        });
        self.source_pane.set_hscrollbar_policy(if prefs.wrap {
            gtk::PolicyType::Never
        } else {
            gtk::PolicyType::Automatic
        });
        self.update_margins();
    }

    pub async fn preferences_dialog(&self) -> Result<()> {
        let root = self.root();
        let options = self.call("noteOptions", json!({})).await;
        if root != self.root() || self.close.get() || self.busy.get() {
            return Ok(());
        }
        let content = gtk::Box::new(Vertical, 4);
        let filter = named(gtk::SearchEntry::new(), t("Search settings"));
        filter.set_placeholder_text(Some(t("Search settings")));
        filter.set_margin_bottom(8);
        content.append(&filter);
        let pages = gtk::Stack::new();
        let switcher = gtk::StackSwitcher::builder()
            .stack(&pages)
            .halign(gtk::Align::Center)
            .build();
        content.append(&switcher);
        content.append(&pages);
        let no_results = caption(t("No matches"));
        no_results.set_visible(false);
        content.append(&no_results);
        let warning = gtk::Label::new(None);
        warning.set_wrap(true);
        warning.add_css_class("error");
        warning.set_visible(false);
        content.append(&warning);
        let appearance = gtk::Box::new(Vertical, 12);
        let editor = gtk::Box::new(Vertical, 12);
        let daily = gtk::Box::new(Vertical, 12);
        let about = gtk::Box::new(Vertical, 12);
        for (name, title, page) in [
            ("appearance", t("Appearance"), &appearance),
            ("editor", t("Editor"), &editor),
            ("daily", t("Daily notes and templates"), &daily),
            ("about", t("Help"), &about),
        ] {
            page.add_css_class("preferences");
            pages.add_titled(page, Some(name), title);
        }
        let general = group(&appearance);
        let language = gtk::DropDown::from_strings(&[t("System default"), "English", "日本語"]);
        setting(&general, t("Language (after restart)"), &language, |w| {
            w.set_selected(0)
        });
        let theme = gtk::DropDown::from_strings(&[t("System default"), t("Light"), t("Dark")]);
        setting(&general, t("Theme"), &theme, |w| w.set_selected(0));
        let connection = gtk::Button::with_label(t("Connection…"));
        connection.set_sensitive(!self.sending.get());
        row(&general, t("OpenAI-compatible API"), &connection);
        let help = group(&about);
        let mut pages_to_open = vec![];
        for (title, word, name) in [
            (t("Keyboard shortcuts"), t("Show"), "shortcuts"),
            (t("Manual"), t("Open in browser"), "help"),
            (t("About Sanukite"), t("Show"), "about"),
        ] {
            let open = gtk::Button::with_label(word);
            row(&help, title, &open);
            pages_to_open.push((open, name));
        }
        let fonts = group(&appearance);
        let body = font_field(t("Text font"));
        let code = font_field(t("Code font"));
        let size = gtk::SpinButton::with_range(10.0, 48.0, 1.0);
        let defaults = Preferences::default();
        setting(&fonts, t("Text font"), &body, move |w| {
            w.set_font_desc(&description(&defaults.body, defaults.size))
        });
        setting(&fonts, t("Code font"), &code, move |w| {
            w.set_font_desc(&description(&defaults.code, defaults.size))
        });
        setting(&fonts, t("Font size"), &size, move |w| {
            w.set_value(f64::from(defaults.size))
        });
        let preview = group(&appearance);
        let prose = caption(t("Aa Bb Cc · 0123456789"));
        let mono = caption("0O iIl1  ( ) [ ] { } < >");
        for label in [&prose, &mono] {
            label.add_css_class("sample");
            label.set_max_width_chars(24);
            preview.append(label);
        }
        let layout = group(&editor);
        let lines = gtk::Switch::new();
        let wrap = gtk::Switch::new();
        let readable = gtk::Switch::new();
        let tab = gtk::SpinButton::with_range(2.0, 8.0, 1.0);
        setting(&layout, t("Line numbers"), &lines, move |w| {
            w.set_active(defaults.line_numbers)
        });
        setting(&layout, t("Wrap long lines"), &wrap, move |w| {
            w.set_active(defaults.wrap)
        });
        let lists = gtk::Switch::new();
        setting(&layout, t("Continue lists on Enter"), &lists, move |w| {
            w.set_active(defaults.continue_lists)
        });
        setting(&layout, t("Limit line width"), &readable, move |w| {
            w.set_active(defaults.readable)
        });
        setting(&layout, t("Tab width"), &tab, move |w| {
            w.set_value(f64::from(defaults.tab_width))
        });
        let files = group(&editor);
        let current = self.config.borrow().attachment_folder.clone();
        let mut folders = vec![None, Some(String::new()), Some(".".into())];
        folders.extend(
            self.directories
                .borrow()
                .iter()
                .filter(|p| p.as_str() != t("Attachments"))
                .cloned()
                .map(Some),
        );
        if !folders.contains(&current) {
            folders.push(current.clone());
        }
        let mut names = vec![t("Attachments"), t("Vault root"), t("Same folder as note")];
        names.extend(folders.iter().skip(3).filter_map(Option::as_deref));
        let folder = gtk::DropDown::from_strings(&names);
        folder.set_enable_search(true);
        setting(&files, t("Attachment folder"), &folder, |w| {
            w.set_selected(0)
        });

        let notes = group(&daily);
        let fields = match &options {
            Ok(values) => {
                let folders: Vec<_> = std::iter::once(String::new())
                    .chain(self.directories.borrow().iter().cloned())
                    .collect();
                let templates = std::iter::once(String::new())
                    .chain(self.filenames.borrow().iter().cloned())
                    .collect();
                let formats = [
                    "YYYY-MM-DD",
                    "YYYYMMDD",
                    "YYYY/MM/YYYY-MM-DD",
                    "YYYY年MM月DD日",
                ]
                .map(String::from)
                .to_vec();
                vec![
                    NoteOption::new(
                        &notes,
                        values,
                        "dailyFolder",
                        t("Daily note folder"),
                        t("Vault root"),
                        folders.clone(),
                    ),
                    NoteOption::new(&notes, values, "dateFormat", t("Date format"), "", formats),
                    NoteOption::new(
                        &notes,
                        values,
                        "dailyTemplate",
                        t("Daily note template"),
                        t("None selected"),
                        templates,
                    ),
                    NoteOption::new(
                        &notes,
                        values,
                        "templateFolder",
                        t("Template folder"),
                        t("Default"),
                        folders,
                    ),
                ]
            }
            Err(e) => {
                warning.set_text(&e.to_string());
                warning.set_visible(true);
                Vec::new()
            }
        };
        let first = pages.page(&appearance);
        let second = pages.page(&editor);
        let third = pages.page(&daily);
        let fourth = pages.page(&about);
        third.set_visible(!fields.is_empty());
        filter.connect_search_changed(move |field| {
            let query = field.text().trim().to_lowercase();
            let typography = filter_settings(&fonts, &query);
            preview.set_visible(typography);
            let look = filter_settings(&general, &query) || typography;
            let edit = filter_settings(&layout, &query) | filter_settings(&files, &query);
            let templates = filter_settings(&notes, &query);
            first.set_visible(look);
            second.set_visible(edit);
            third.set_visible(templates);
            let helps = filter_settings(&help, &query);
            fourth.set_visible(helps);
            no_results.set_visible(!look && !edit && !templates && !helps);
        });

        let update = || {
            let (body, code, size) = (body.downgrade(), code.downgrade(), size.downgrade());
            let (prose, mono) = (prose.clone(), mono.clone());
            move || {
                if let (Some(body), Some(code), Some(size)) =
                    (body.upgrade(), code.upgrade(), size.upgrade())
                {
                    sample(&prose, &family(&body, "Sans"), size.value_as_int());
                    sample(&mono, &family(&code, "Monospace"), size.value_as_int());
                }
            }
        };
        for button in [&body, &code] {
            let refresh = update();
            button.connect_notify_local(Some("font-desc"), move |_, _| refresh());
        }
        let refresh = update();
        size.connect_value_changed(move |_| refresh());
        let populate = |prefs: &Preferences| {
            language.set_selected(match prefs.language.as_str() {
                "en" => 1,
                "ja" => 2,
                _ => 0,
            });
            theme.set_selected(match prefs.theme {
                Theme::Light => 1,
                Theme::Dark => 2,
                Theme::System => 0,
            });
            body.set_font_desc(&description(&prefs.body, prefs.size.clamp(10, 48)));
            code.set_font_desc(&description(&prefs.code, prefs.size.clamp(10, 48)));
            size.set_value(f64::from(prefs.size));
            tab.set_value(f64::from(prefs.tab_width));
            lines.set_active(prefs.line_numbers);
            wrap.set_active(prefs.wrap);
            readable.set_active(prefs.readable);
            lists.set_active(prefs.continue_lists);
            update()();
        };
        populate(&self.preferences.borrow());
        folder.set_selected(folders.iter().position(|p| p == &current).unwrap_or(0) as u32);
        let dialog = self.dialog(t("Settings"), &content);
        commands::dismiss_filter(&dialog, &filter);
        let parent = dialog.downgrade();
        let ui = self.clone();
        connection.connect_clicked(move |_| {
            if let Some(parent) = parent.upgrade() {
                ui.spawn(move |ui| async move { ui.edit_connection(&parent).await });
            }
        });
        // Every change takes effect at once, a short moment after the last one.
        let fields = Rc::new(fields);
        let collect = {
            let (language, theme) = (language.clone(), theme.clone());
            let (body, code, size) = (body.clone(), code.clone(), size.clone());
            let (tab, lines, wrap) = (tab.clone(), lines.clone(), wrap.clone());
            let (readable, lists) = (readable.clone(), lists.clone());
            move |now: &Preferences| Preferences {
                desktop: now.desktop,
                language: match language.selected() {
                    1 => "en",
                    2 => "ja",
                    _ => "system",
                }
                .into(),
                theme: match theme.selected() {
                    1 => Theme::Light,
                    2 => Theme::Dark,
                    _ => Theme::System,
                },
                body: family(&body, "Sans"),
                code: family(&code, "Monospace"),
                size: size.value_as_int(),
                tab_width: tab.value_as_int() as u32,
                line_numbers: lines.is_active(),
                wrap: wrap.is_active(),
                readable: readable.is_active(),
                continue_lists: lists.is_active(),
                sidebar_widths: now.sidebar_widths,
            }
        };
        let kept = Rc::new(RefCell::new(options.ok()));
        let apply: Rc<dyn Fn(&Ui)> = {
            let (fields, folder, warning) = (fields.clone(), folder.clone(), warning.clone());
            Rc::new(move |ui| {
                let next = collect(&ui.preferences.borrow());
                if next != *ui.preferences.borrow() {
                    if let Err(error) = Session::save_preferences(next.clone()) {
                        warning.set_text(&error.to_string());
                        warning.set_visible(true);
                    }
                    ui.preferences.replace(next);
                    ui.apply_preferences();
                    let ui = ui.clone();
                    glib::idle_add_local_once(move || ui.refresh_formulas());
                }
                let place = folders.get(folder.selected() as usize).cloned().flatten();
                if ui.config.borrow().attachment_folder != place {
                    ui.config.borrow_mut().attachment_folder = place;
                    if let Err(error) = ui.remember() {
                        ui.report(&error.to_string());
                    }
                }
                let mut next = json!({});
                for field in fields.iter() {
                    next[field.key] = json!(field.values[field.control.selected() as usize]);
                }
                if kept.borrow().as_ref().is_none_or(|kept| *kept == next) {
                    return;
                }
                kept.replace(Some(next.clone()));
                let warning = warning.clone();
                ui.spawn(move |ui| async move {
                    let result = ui.call("setNoteOptions", next).await;
                    warning.set_visible(result.is_err());
                    if let Err(error) = result {
                        warning.set_text(&error.to_string());
                    }
                    Ok(())
                });
            })
        };
        let waiting: Rc<RefCell<Option<glib::SourceId>>> = Default::default();
        let watch = |control: &gtk::Widget, property: &str| {
            let (ui, apply, waiting) = (self.clone(), apply.clone(), waiting.clone());
            control.connect_notify_local(Some(property), move |_, _| {
                if let Some(timer) = waiting.take() {
                    timer.remove();
                }
                let (ui, apply, done) = (ui.clone(), apply.clone(), waiting.clone());
                waiting.replace(Some(glib::timeout_add_local_once(
                    Duration::from_millis(150),
                    move || {
                        done.take();
                        apply(&ui);
                    },
                )));
            });
        };
        for list in [&language, &theme, &folder]
            .into_iter()
            .chain(fields.iter().map(|field| &field.control))
        {
            watch(list.upcast_ref(), "selected");
        }
        for font in [&body, &code] {
            watch(font.upcast_ref(), "font-desc");
        }
        for number in [&size, &tab] {
            watch(number.upcast_ref(), "value");
        }
        for switch in [&lines, &wrap, &readable, &lists] {
            watch(switch.upcast_ref(), "active");
        }
        for (open, name) in pages_to_open {
            let (ui, dialog) = (self.clone(), dialog.downgrade());
            open.connect_clicked(move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
                ui.dispatch(name);
            });
        }
        dialog.add_button(t("Reset to defaults"), gtk::ResponseType::Apply);
        dialog.add_button(t("Close"), gtk::ResponseType::Close);
        while dialog.run_future().await == gtk::ResponseType::Apply {
            let question =
                commands::message(t("All settings on these pages return to their defaults."));
            let title = t("Reset the settings?");
            let answer = self.ask_in(&dialog, title, &question, t("Reset"), "");
            if answer.await == gtk::ResponseType::Accept {
                populate(&Preferences::default());
                folder.set_selected(0);
                for field in fields.iter() {
                    field.control.set_selected(0);
                }
            }
        }
        dialog.close();
        if let Some(timer) = waiting.take() {
            timer.remove();
            apply(self);
        }
        Ok(())
    }
}
