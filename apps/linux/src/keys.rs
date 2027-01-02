//! The keys of the commands: those they came with, and those that someone gave them instead.
use super::*;
use commands::COMMANDS;
use gdk::ModifierType as Held;

fn press(event: &gtk::EventControllerKey) -> Option<gdk::KeyEvent> {
    event.current_event()?.downcast().ok()
}

const PLAIN: Held = Held::SHIFT_MASK
    .union(Held::CONTROL_MASK)
    .union(Held::ALT_MASK);

const MARKS: [(Held, &str); 3] = [
    (Held::CONTROL_MASK, "<Ctrl>"),
    (Held::ALT_MASK, "<Alt>"),
    (Held::SHIFT_MASK, "<Shift>"),
];

/// A key with those that are held. Shift does not change which key it is: the one with the 7
/// stays the 7.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Chord {
    key: gdk::Key,
    held: Held,
}

impl std::hash::Hash for Chord {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (
            glib::translate::IntoGlib::into_glib(self.key),
            self.held.bits(),
        )
            .hash(state);
    }
}
impl Eq for Chord {}

impl Chord {
    /// Reads the form that GTK takes them in, such as `<Ctrl><Shift>o`.
    fn read(text: &str) -> Option<Self> {
        let end = text.rfind('>').map_or(0, |end| end + 1);
        let (marks, key) = text.split_at(end);
        let mut held = Held::empty();
        for mark in marks.split_inclusive('>') {
            held |= MARKS.iter().find(|(_, name)| *name == mark)?.0;
        }
        let key = gdk::Key::from_name(key)?;
        Some(Self { key, held })
    }

    fn pressed(event: &gtk::EventControllerKey, key: gdk::Key, code: u32, held: Held) -> Self {
        let held = held & gtk::accelerator_get_default_mod_mask();
        let mut found = key.to_lower();
        // With Shift, a digit or a sign gives another character on every layout.
        if held.contains(Held::SHIFT_MASK)
            && let Some(widget) = event.widget()
        {
            let layout = press(event);
            let layout = layout.map_or(0, |event| event.layout() as i32);
            let places = widget.display().map_keycode(code).unwrap_or_default();
            let base = || places.iter().filter(|(place, _)| place.level() == 0);
            let own = base().find(|(place, _)| place.group() == layout);
            if let Some((_, key)) = own.or_else(|| base().next()) {
                found = *key;
            }
        }
        Self { key: found, held }
    }

    /// The form that GTK takes, and that is remembered.
    fn write(self) -> String {
        let name = self.key.name().unwrap_or_default();
        let mut text = String::new();
        for (held, mark) in MARKS {
            if self.held.contains(held) {
                text.push_str(mark);
            }
        }
        text + &name
    }

    /// The form that people read: Ctrl+Shift+O, Alt+←.
    fn show(self) -> String {
        let key = match self.key {
            gdk::Key::minus => "−".to_owned(),
            gdk::Key::Page_Up => "Page Up".to_owned(),
            gdk::Key::Page_Down => "Page Down".to_owned(),
            gdk::Key::Left => "←".to_owned(),
            gdk::Key::Right => "→".to_owned(),
            gdk::Key::Up => "↑".to_owned(),
            gdk::Key::Down => "↓".to_owned(),
            key => match key.to_unicode().filter(|c| !c.is_control()) {
                Some(letter) => letter.to_uppercase().collect(),
                None => key.name().unwrap_or_default().to_string(),
            },
        };
        let mut text = String::new();
        for (held, name) in [
            (Held::CONTROL_MASK, "Ctrl+"),
            (Held::ALT_MASK, "Alt+"),
            (Held::SHIFT_MASK, "Shift+"),
        ] {
            if self.held.contains(held) {
                text.push_str(name);
            }
        }
        text + &key
    }

    /// Whether a command can have it. The keys for writing, the clipboard, Undo and the tabs by
    /// number keep their meaning, and so do those of the desktop.
    fn free(self) -> bool {
        use gdk::Key as K;
        let ctrl = self.held.contains(Held::CONTROL_MASK);
        let alt = self.held.contains(Held::ALT_MASK);
        let shift = self.held.contains(Held::SHIFT_MASK);
        if self.held.intersects(!PLAIN) {
            return false;
        }
        let code = |key: K| -> u32 { glib::translate::IntoGlib::into_glib(key) };
        let function = (code(K::F1)..=code(K::F24)).contains(&code(self.key));
        if function {
            return !(alt && self.key == K::F4) && !(shift && self.key == K::F10);
        }
        if !ctrl && !alt || alt && self.key == K::Tab {
            return false;
        }
        let letter = self.key.to_unicode();
        if ctrl && !alt {
            let taken = match letter {
                Some('c' | 'x' | 'v' | 'y' | 'a' | '1'..='9') => !shift,
                Some('z') => true,
                _ => false,
            };
            if taken {
                return false;
            }
        }
        letter.is_some_and(|c| c.is_ascii_graphic())
            || matches!(
                self.key,
                K::Left
                    | K::Right
                    | K::Up
                    | K::Down
                    | K::Page_Up
                    | K::Page_Down
                    | K::Home
                    | K::End
                    | K::Tab
            )
    }

    /// GTK does not find these by itself: Tab moves the focus, and Shift changes a digit or a sign.
    fn early(self) -> bool {
        let sign = self.key.to_unicode().is_some_and(|c| !c.is_alphabetic());
        self.key == gdk::Key::Tab || sign && self.held.contains(Held::SHIFT_MASK)
    }
}

const NEXT: Chord = Chord {
    key: gdk::Key::g,
    held: Held::CONTROL_MASK,
};

/// The plus is on the key of the equals sign on many keyboards, and the block of digits has keys of
/// its own.
fn more(name: &str) -> &'static [&'static str] {
    match name {
        "larger" => &["<Ctrl>equal", "<Ctrl>KP_Add"],
        "smaller" => &["<Ctrl>KP_Subtract"],
        "default-size" => &["<Ctrl>KP_0"],
        _ => &[],
    }
}

fn usual(name: &str) -> Option<Chord> {
    let command = COMMANDS.iter().find(|(id, ..)| *id == name)?;
    Chord::read(command.2)
}

fn title(name: &str) -> &'static str {
    let command = COMMANDS.iter().find(|(id, ..)| *id == name);
    command.map_or("", |(_, title, _)| t(title))
}

/// The commands that have keys, with those that someone chose first: they win over a key that a
/// later version gives to another command.
fn chords(chosen: &settings::Keys) -> Vec<(&'static str, Chord)> {
    let own = |name: &str| {
        let text = chosen.get(name)?;
        let chord = Chord::read(text).filter(|chord| chord.free());
        // An empty one was taken away. One that cannot be read is as if nobody chose it.
        (text.is_empty() || chord.is_some()).then_some(chord)
    };
    let mut found: Vec<(&'static str, Chord)> = vec![];
    for early in [true, false] {
        for &(name, ..) in COMMANDS {
            let own = own(name);
            if own.is_some() == early
                && let Some(chord) = own.unwrap_or_else(|| usual(name))
                && found.iter().all(|(_, other)| *other != chord)
            {
                found.push((name, chord));
            }
        }
    }
    found
}

impl Ui {
    fn chord(&self, name: &str) -> Option<Chord> {
        let all = chords(&self.preferences.borrow().keys);
        all.into_iter()
            .find(|(id, _)| *id == name)
            .map(|(_, chord)| chord)
    }

    /// The keys of every command that has some, as people read them.
    pub fn key_names(&self) -> std::collections::HashMap<&'static str, String> {
        let all = chords(&self.preferences.borrow().keys);
        all.into_iter()
            .map(|(name, chord)| (name, chord.show()))
            .collect()
    }

    pub fn wire_keys(&self) {
        // GTK otherwise uses Ctrl+Tab to move focus between groups of controls.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |event, key, code, held| {
            if !held.intersects(Held::CONTROL_MASK | Held::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            let chord = Chord::pressed(event, key, code, held);
            if chord.held == Held::CONTROL_MASK
                && let Some(number @ 1..=9) = key.to_unicode().and_then(|c| c.to_digit(10))
            {
                ui.go_to_tab(number as usize);
                return glib::Propagation::Stop;
            }
            // In the find bar it goes to the next match, as in other programs.
            if chord == NEXT && ui.chord("graph") == Some(NEXT) && ui.find_has_focus() {
                ui.find_next(true);
                return glib::Propagation::Stop;
            }
            let Some(name) = ui.early_keys.borrow().get(&chord).copied() else {
                return glib::Propagation::Proceed;
            };
            ui.dispatch(name);
            glib::Propagation::Stop
        });
        self.win.add_controller(keys);
        self.bind_keys();
    }

    fn bind_keys(&self) {
        let Some(app) = self.win.application() else {
            return;
        };
        let all = chords(&self.preferences.borrow().keys);
        let used = |chord: Chord| all.iter().any(|(_, other)| *other == chord);
        let early = all.iter().filter(|(_, chord)| chord.early());
        self.early_keys
            .replace(early.map(|(name, chord)| (*chord, *name)).collect());
        for &(name, _, default) in COMMANDS {
            let chord = all
                .iter()
                .find(|(id, _)| *id == name)
                .map(|(_, chord)| *chord);
            let mut keys: Vec<String> = chord.map(Chord::write).into_iter().collect();
            if chord == usual(name) {
                let more = more(name)
                    .iter()
                    .filter(|keys| Chord::read(keys).is_some_and(|chord| !used(chord)));
                keys.extend(more.map(|keys| keys.to_string()));
            }
            if !keys.is_empty() || !default.is_empty() {
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                app.set_accels_for_action(&format!("win.{name}"), &keys);
            }
        }
    }

    /// The tips of the buttons name the keys of their commands, after a gap.
    pub fn tell_keys(&self) {
        let names = self.key_names();
        for (button, command) in self.tips.borrow().iter() {
            let Some(tip) = button.tooltip_text().filter(|_| button.has_tooltip()) else {
                continue;
            };
            let tip = tip.split("   ").next().unwrap_or_default();
            match names.get(command) {
                Some(keys) => button.set_tooltip_text(Some(&format!("{tip}   {keys}"))),
                None => button.set_tooltip_text(Some(tip)),
            }
        }
    }

    /// Gives a command other keys, or none. Says why it cannot have them.
    fn choose_keys(&self, name: &'static str, chord: Option<Chord>) -> Result<(), String> {
        if self.chord(name) == chord {
            return Ok(());
        }
        if chord != usual(name) && chord.is_some_and(|chord| !chord.free()) {
            return Err(t("Choose a different shortcut.").to_owned());
        }
        let all = chords(&self.preferences.borrow().keys);
        let other = all
            .iter()
            .find(|(id, other)| Some(*other) == chord && *id != name);
        if let Some((other, _)) = other {
            return Err(tr!("Already assigned to “{0}”", title(other)));
        }
        let mut preferences = self.preferences.borrow_mut();
        if chord == usual(name) {
            preferences.keys.remove(name);
        } else {
            let text = chord.map(Chord::write).unwrap_or_default();
            preferences.keys.insert(name.to_owned(), text);
        }
        drop(preferences);
        self.bind_keys();
        self.tell_keys();
        Ok(())
    }

    /// Every command has the keys again that it came with.
    pub fn usual_keys(&self) {
        self.preferences.borrow_mut().keys.clear();
        self.bind_keys();
        self.tell_keys();
    }

    fn key_caption(&self, name: &str) -> String {
        let chord = self.chord(name).map(Chord::show);
        chord.unwrap_or_else(|| t("Not assigned").to_owned())
    }

    /// Every command with a button that takes the next keys, and the keys that belong to no command.
    pub fn list_keys(&self, form: &Rc<settings::Form>) {
        // The button that waits for keys.
        let waits: Rc<RefCell<Option<gtk::Button>>> = Default::default();
        for &(name, ..) in COMMANDS {
            let title = title(name);
            let button = gtk::Button::with_label(&self.key_caption(name));
            button.add_css_class("keys");
            let speak = {
                let ui = self.clone();
                move |button: &gtk::Button| {
                    button.set_label(&ui.key_caption(name));
                    speak_as(button, &format!("{title}: {}", ui.key_caption(name)));
                }
            };
            // Why the keys were not taken, beside them until they are pressed again or left.
            let taken = gtk::Label::builder()
                .wrap(true)
                .xalign(1.)
                .max_width_chars(28)
                .visible(false)
                .build();
            taken.add_css_class("problem");
            let (ui, owner, show) = (self.clone(), Rc::downgrade(form), speak.clone());
            let why = taken.clone();
            let set = move |button: &gtk::Button, chord: Option<Chord>| {
                let result = ui.choose_keys(name, chord);
                if result.is_ok() {
                    show(button);
                }
                why.set_visible(result.is_err());
                let taken = result.is_ok();
                match result {
                    Ok(()) => {
                        if let Some(form) = owner.upgrade() {
                            form.prefer(|_| ());
                        }
                    }
                    Err(problem) => {
                        why.set_text(&problem);
                        notice::announce(&why, &problem, true);
                    }
                }
                taken
            };
            let (ui, restore) = (self.clone(), set.clone());
            let item = form.setting(
                title,
                &button,
                "label",
                move |_| !ui.preferences.borrow().keys.contains_key(name),
                move |button| {
                    restore(button, usual(name));
                },
            );
            item.insert_child_after(&taken, item.first_child().as_ref());
            speak(&button);
            form.also(&self.key_caption(name));
            button.set_tooltip_text(Some(t("Press a shortcut, or Backspace to clear")));
            let (waiting, why) = (waits.clone(), taken.clone());
            button.connect_clicked(move |button| {
                why.set_visible(false);
                waiting.replace(Some(button.clone()));
                button.set_label(t("Press a shortcut"));
                speak_as(button, t("Press a shortcut, or Backspace to clear"));
            });
            let focus = gtk::EventControllerFocus::new();
            let (waiting, show, own) = (waits.clone(), speak.clone(), button.downgrade());
            let why = taken.clone();
            focus.connect_leave(move |_| {
                why.set_visible(false);
                if let Some(button) = own.upgrade()
                    && waiting
                        .borrow_mut()
                        .take_if(|waits| *waits == button)
                        .is_some()
                {
                    show(&button);
                }
            });
            button.add_controller(focus);
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let (waiting, own) = (waits.clone(), button.downgrade());
            let shown = speak.clone();
            keys.connect_key_pressed(move |event, key, code, held| {
                let chord = Chord::pressed(event, key, code, held);
                let alone = chord.held.is_empty();
                let Some(button) = own
                    .upgrade()
                    .filter(|b| waiting.borrow().as_ref() == Some(b))
                else {
                    // The word goes first, and the page with the next one.
                    if key == gdk::Key::Escape && alone && taken.is_visible() {
                        taken.set_visible(false);
                        return glib::Propagation::Stop;
                    }
                    return glib::Propagation::Proceed;
                };
                // Those that are held come one by one, before the key itself.
                let part = press(event);
                if part.is_some_and(|event| event.is_modifier()) {
                    return glib::Propagation::Stop;
                }
                let taken = match key {
                    gdk::Key::Escape if alone => {
                        taken.set_visible(false);
                        shown(&button);
                        true
                    }
                    gdk::Key::BackSpace | gdk::Key::Delete if alone => set(&button, None),
                    _ => set(&button, Some(chord)),
                };
                // After keys that something else has, it waits for others.
                if taken {
                    waiting.take();
                }
                glib::Propagation::Stop
            });
            button.add_controller(keys);
        }
        form.group();
        for (name, keys) in [
            (t("Open a tab by its place"), "Ctrl+1 – Ctrl+8"),
            (t("Last tab"), "Ctrl+9"),
            (t("Toggle a task or follow a link"), "Ctrl+Enter"),
            (t("Indent a list item"), "Tab"),
            (t("Outdent a list item"), "Shift+Tab"),
            (t("Menu of a note or folder"), "Shift+F10"),
        ] {
            let keys = caption(keys);
            keys.add_css_class("fixed");
            form.row(name, &keys);
            form.also(&keys.text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(keys: &[(&str, &str)]) -> settings::Keys {
        let keys = keys
            .iter()
            .map(|(name, keys)| (name.to_string(), keys.to_string()));
        keys.collect()
    }
    fn of(all: &[(&str, Chord)], name: &str) -> String {
        let chord = all
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, chord)| *chord);
        chord.map(Chord::show).unwrap_or_default()
    }

    #[test]
    fn every_command_comes_with_keys_of_its_own_that_people_can_read() {
        let all = chords(&chosen(&[]));
        let with = COMMANDS.iter().filter(|(_, _, keys)| !keys.is_empty());
        assert_eq!(all.len(), with.count());
        for (name, chord) in &all {
            assert!(chord.free(), "{name}");
            assert_eq!(Chord::read(&chord.write()), Some(*chord), "{name}");
        }
        assert_eq!(of(&all, "settings"), "Ctrl+,");
        assert_eq!(of(&all, "agent"), "Ctrl+`");
        assert_eq!(of(&all, "back"), "Alt+←");
        assert_eq!(of(&all, "numbers"), "Ctrl+Shift+7");
        assert_eq!(of(&all, "heading1"), "Ctrl+Alt+1");
        assert_eq!(of(&all, "help"), "F1");
        // The same on every system.
        assert_eq!(of(&all, "graph"), "Ctrl+G");
        assert_eq!(of(&all, "details"), "Ctrl+Shift+O");
        assert_eq!(of(&all, "paste-plain"), "Ctrl+Shift+V");
    }

    #[test]
    fn chosen_keys_go_before_those_that_a_command_came_with() {
        let all = chords(&chosen(&[
            ("tags", "<Ctrl>o"),
            ("bold", ""),
            ("save", "<Ctrl>g"),
            ("italic", "<Ctrl>c"),
            ("gone", "<Ctrl>i"),
        ]));
        assert_eq!(of(&all, "tags"), "Ctrl+O");
        assert_eq!(of(&all, "open"), "");
        assert_eq!(of(&all, "bold"), "");
        // Whoever gave Ctrl+G to something else before the graph had it keeps that.
        assert_eq!(of(&all, "save"), "Ctrl+G");
        assert_eq!(of(&all, "graph"), "");
        // Copy keeps its keys, whatever the file says.
        assert_eq!(of(&all, "italic"), "Ctrl+I");
    }

    #[test]
    fn keys_for_writing_and_for_the_desktop_are_not_free() {
        let free = |keys| Chord::read(keys).is_some_and(Chord::free);
        for keys in [
            "a",
            "<Shift>a",
            "<Ctrl>c",
            "<Ctrl><Shift>z",
            "<Ctrl>5",
            "<Alt>Tab",
            "<Alt>F4",
            "<Shift>F10",
            "<Ctrl>Return",
            "Delete",
            "<Super>k",
        ] {
            assert!(!free(keys), "{keys}");
        }
        for keys in [
            "<Ctrl>j",
            "<Ctrl><Shift>5",
            "F7",
            "<Alt>1",
            "<Ctrl>Home",
            "<Ctrl>bracketleft",
        ] {
            assert!(free(keys), "{keys}");
        }
    }
}
