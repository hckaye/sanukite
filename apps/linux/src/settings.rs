use super::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize)]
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
    pub sidebar_widths: [i32; 2],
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
            sidebar_widths: [246, 220],
        }
    }
}

impl Preferences {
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

pub(crate) fn row(group: &gtk::Box, title: &str, control: &impl IsA<gtk::Widget>) {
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

impl Ui {
    pub fn apply_preferences(&self) {
        let prefs = self.preferences.borrow();
        if let Some(settings) = gtk::Settings::default() {
            match prefs.theme {
                Theme::System => settings.reset_property("gtk-application-prefer-dark-theme"),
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
            self.text.set_style_scheme(scheme.as_ref());
            self.update_source_theme();
            let accent = if dark { "#83dfc2" } else { "#126e5a" };
            for name in ["task", "ref"] {
                if let Some(tag) = self.text.tag_table().lookup(name) {
                    tag.set_foreground(Some(accent));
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
        if let Some(tag) = self.text.tag_table().lookup("code") {
            tag.set_family(Some(&prefs.code));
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
    }

    pub async fn preferences_dialog(&self) -> Result<()> {
        let content = gtk::Box::new(Vertical, 4);
        let pages = gtk::Stack::new();
        let switcher = gtk::StackSwitcher::builder()
            .stack(&pages)
            .halign(gtk::Align::Center)
            .build();
        content.append(&switcher);
        content.append(&pages);
        let appearance = gtk::Box::new(Vertical, 12);
        let editor = gtk::Box::new(Vertical, 12);
        for (name, title, page) in [
            ("appearance", t("Appearance"), &appearance),
            ("editor", t("Editor"), &editor),
        ] {
            page.add_css_class("preferences");
            pages.add_titled(page, Some(name), title);
        }
        let general = group(&appearance);
        let language = gtk::DropDown::from_strings(&[t("System default"), "English", "日本語"]);
        row(&general, t("Language (after restart)"), &language);
        let theme = gtk::DropDown::from_strings(&[t("System default"), t("Light"), t("Dark")]);
        row(&general, t("Theme"), &theme);
        let connection = gtk::Button::with_label(t("Connection…"));
        connection.set_sensitive(!self.sending.get());
        row(&general, t("OpenAI-compatible API"), &connection);
        let fonts = group(&appearance);
        let body = font_field(t("Text font"));
        let code = font_field(t("Code font"));
        let size = gtk::SpinButton::with_range(10.0, 48.0, 1.0);
        row(&fonts, t("Text font"), &body);
        row(&fonts, t("Code font"), &code);
        row(&fonts, t("Font size (px)"), &size);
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
        let tab = gtk::SpinButton::with_range(2.0, 8.0, 1.0);
        row(&layout, t("Line numbers"), &lines);
        row(&layout, t("Wrap long lines"), &wrap);
        row(&layout, t("Tab width"), &tab);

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
            button.connect_font_set(move |_| refresh());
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
            update()();
        };
        populate(&self.preferences.borrow());
        let dialog = self.dialog(t("Settings"), &content);
        let parent = dialog.downgrade();
        let ui = self.clone();
        connection.connect_clicked(move |_| {
            if let Some(parent) = parent.upgrade() {
                ui.spawn(move |ui| async move { ui.edit_connection(&parent).await });
            }
        });
        dialog.add_button(t("Reset defaults"), gtk::ResponseType::Apply);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog.add_button(t("Apply"), gtk::ResponseType::Accept);
        let accepted = loop {
            match dialog.run_future().await {
                gtk::ResponseType::Apply => populate(&Preferences::default()),
                other => break other == gtk::ResponseType::Accept,
            }
        };
        dialog.close();
        if accepted {
            let next = Preferences {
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
                sidebar_widths: self.preferences.borrow().sidebar_widths,
            };
            Session::save_preferences(next.clone())?;
            self.preferences.replace(next);
            self.apply_preferences();
        }
        Ok(())
    }
}
