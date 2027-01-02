use super::*;

mod page;
pub(crate) use page::Form;

/// The keys that someone chose, by the name of the command. Empty ones were taken away.
pub(crate) type Keys = std::collections::BTreeMap<String, String>;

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
    line_spacing: f64,
    default_view: String,
    /// How long nobody types before the note is saved, in milliseconds.
    pub save_delay: u64,
    pub show_count: bool,
    pub show_tools: bool,
    line_numbers: bool,
    wrap: bool,
    readable: bool,
    pub continue_lists: bool,
    pub paste_markdown: bool,
    spell_check: bool,
    pub sidebar_widths: [i32; 2],
    pub keys: Keys,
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
            line_spacing: 1.5,
            default_view: "live".into(),
            save_delay: 300,
            show_count: true,
            show_tools: true,
            line_numbers: false,
            wrap: true,
            readable: false,
            continue_lists: true,
            paste_markdown: true,
            spell_check: false,
            sidebar_widths: [246, 220],
            keys: Keys::new(),
            desktop: Default::default(),
        }
    }
}

impl Preferences {
    /// The size of the text that someone chose.
    pub fn size(&self) -> i32 {
        self.size.clamp(10, 48)
    }
    /// The same on the screen, where the system can make all text larger.
    pub fn shown_size(&self) -> i32 {
        (f64::from(self.size()) * text_scale()).round() as i32
    }
    /// How wide a sidebar is on the screen. Larger text of the system gets more room.
    pub fn side_width(&self, index: usize) -> i32 {
        (f64::from(self.sidebar_widths[index].max(0)) * side_scale()).round() as i32
    }
    pub fn keep_side_width(&mut self, index: usize, shown: i32) {
        self.sidebar_widths[index] = (f64::from(shown) / side_scale()).round() as i32;
    }
    fn line_spacing(&self) -> f64 {
        self.line_spacing.clamp(1.3, 2.2)
    }
    /// The view of a vault that has none of its own yet.
    pub fn view(&self) -> Mode {
        Mode::for_action(&self.default_view).unwrap_or(Mode::Live)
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

/// How much larger the system shows text than usual.
pub(crate) fn text_scale() -> f64 {
    let dots = gtk::Settings::default().map_or(-1, |settings| settings.gtk_xft_dpi());
    if dots <= 0 {
        return 1.;
    }
    (f64::from(dots) / 1024. / 96.).clamp(0.5, 4.)
}

// More than this would leave too little of a small screen to the note.
pub(crate) fn side_scale() -> f64 {
    text_scale().clamp(1., 1.5)
}

/// Large text on a small screen takes another line rather than push the controls out of it.
fn may_break(label: &gtk::Label) {
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_width_chars(8);
}

pub(crate) fn row(group: &gtk::Box, title: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 16);
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    may_break(&label);
    label.set_mnemonic_widget(Some(control));
    speak_as(control, title);
    control.set_valign(gtk::Align::Center);
    row.append(&label);
    row.append(control);
    group.append(&row);
    row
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
        (f64::from(self.shown_size()) * 1.12).round() as i32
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
        let width = prefs.shown_size() * 38;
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
        drop(prefs);
        self.redraw_live();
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
            self.color_matches();
            self.show_spelling(prefs.spell_check);
            for name in ["task", "ref", "name"] {
                if let Some(tag) = self.text().tag_table().lookup(name) {
                    tag.set_foreground(Some(palette.jade));
                }
            }
            for name in ["missing", "property", "comment"] {
                if let Some(tag) = self.text().tag_table().lookup(name) {
                    tag.set_foreground(Some(palette.muted));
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
        let size = prefs.shown_size();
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
        // At the usual spacing of 1.5, lines stand 1.6 times the size of the text apart, whatever
        // room the font asks for. The other clients count from the same number.
        let font = self.edit.create_pango_context();
        let metrics = font.metrics(Some(&description(&prefs.body, size)), None);
        let height = (metrics.ascent() + metrics.descent()) / gtk::pango::SCALE;
        let apart = f64::from(size) * 1.6 * prefs.line_spacing() / 1.5;
        let room = (apart as i32 - height).max(2);
        for view in [self.edit.upcast_ref::<gtk::TextView>(), &self.reader] {
            view.set_pixels_above_lines(room / 2);
            view.set_pixels_inside_wrap(room);
            view.set_pixels_below_lines(room - room / 2 + 2);
        }
        // A step of a list is half as wide as the text is high, and a level has three of them,
        // however many spaces or tabs the source has.
        let space = self.edit.create_pango_layout(Some(" "));
        space.set_font_description(Some(&description(&prefs.body, size)));
        let table = self.text().tag_table();
        let level = size * 3 / 2;
        let mut stops = gtk::pango::TabArray::new(9, true);
        for i in 0..9 {
            stops.set_tab(i, gtk::pango::TabAlign::Left, (i + 1) * level);
        }
        for (i, name) in presentation::DEPTHS.iter().enumerate() {
            if let Some(tag) = table.lookup(name) {
                // Pango leaves out half of the spacing at the edge of a line.
                let spaces = i as i32 + 1;
                let more = level * gtk::pango::SCALE / spaces - space.size().0;
                tag.set_letter_spacing(more);
                // A tab goes to its stop.
                let lost = if spaces == 1 { 0 } else { more.max(0) / 2 };
                tag.set_left_margin(lost / gtk::pango::SCALE);
                tag.set_tabs(Some(&stops));
            }
        }
        for name in &presentation::ITEMS[1..] {
            if let Some(tag) = table.lookup(name) {
                tag.set_left_margin(level);
            }
        }
        for (i, name) in presentation::INSETS.iter().enumerate() {
            if let Some(tag) = table.lookup(name) {
                tag.set_left_margin(i as i32 * level + 14);
            }
        }
        for (i, name) in presentation::HANGS.iter().enumerate() {
            if let Some(tag) = table.lookup(name) {
                tag.set_indent(-(i as i32 + 1) * size / 2);
            }
        }
        self.edit.set_tab_width(prefs.tab_width.clamp(2, 8));
        self.edit.set_show_line_numbers(prefs.line_numbers);
        self.show_tools();
        self.stats.set_visible(prefs.show_count);
        self.count_soon();
        // Without the count, the state of the note still stands at the other edge.
        self.state.set_hexpand(!prefs.show_count);
        if let Some(tag) = table.lookup("long") {
            tag.set_wrap_mode(if prefs.wrap {
                gtk::WrapMode::Char
            } else {
                gtk::WrapMode::None
            });
        }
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
}
