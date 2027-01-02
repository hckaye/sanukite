//! The menu of the text. That of GTK speaks the language of the system, which can be another one
//! than that of the program, so this one has its own words.
use super::*;

impl Ui {
    pub fn wire_text_menu(&self) {
        for view in [self.edit.upcast_ref::<gtk::TextView>(), &self.reader] {
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_SECONDARY);
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            click.connect_pressed(move |click, _, x, y| {
                click.set_state(gtk::EventSequenceState::Claimed);
                ui.text_menu(Some((x as i32, y as i32)));
            });
            view.add_controller(click);
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            let held = state & gtk::accelerator_get_default_mod_mask();
            let asks = key == gdk::Key::Menu && held.is_empty()
                || key == gdk::Key::F10 && held == gdk::ModifierType::SHIFT_MASK;
            if asks {
                ui.text_menu(None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.reader.add_controller(keys);
    }

    /// Opens at a place of the view, or below the caret.
    pub fn text_menu(&self, place: Option<(i32, i32)>) {
        if self.busy.get() || self.composing.get() {
            return;
        }
        let reading = if self.mode.get() == Mode::Split {
            !self.edit.has_focus() && self.reader.has_focus()
        } else {
            self.mode.get() == Mode::Read
        };
        let (view, _) = self.page_view(reading);
        let buffer = view.buffer();
        view.grab_focus();
        let writes = !reading && self.can_edit();
        if let Some((x, y)) = place
            && writes
            && !buffer.has_selection()
        {
            // What is pasted comes where the pointer is.
            let (x, y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
            buffer.place_cursor(&attach::nearest(&view, x, y));
        }
        if writes && self.menu_waits(place) {
            return;
        }
        let chosen = buffer.has_selection();
        let menu = gio::Menu::new();
        let actions = gio::SimpleActionGroup::new();
        let section = |items: &[(&str, &str, &str, bool)]| {
            let part = gio::Menu::new();
            for &(id, label, does, on) in items {
                let action = gio::SimpleAction::new(id, None);
                action.set_enabled(on);
                let (view, does) = (view.clone(), does.to_owned());
                action.connect_activate(move |_, _| {
                    let _ = view.activate_action(&does, None);
                });
                actions.add_action(&action);
                part.append(Some(label), Some(&format!("text.{id}")));
            }
            menu.append_section(None, &part);
        };
        let copy = ("copy", t("Copy"), "clipboard.copy", chosen);
        let all = ("all", t("Select all"), "selection.select-all", true);
        if reading {
            section(&[copy, all]);
        } else {
            self.add_spelling(&menu, &actions);
            section(&[
                ("cut", t("Cut"), "clipboard.cut", chosen && writes),
                copy,
                ("paste", t("Paste"), "clipboard.paste", writes),
                (
                    "paste-plain",
                    t("Paste as plain text"),
                    "win.paste-plain",
                    writes,
                ),
                all,
            ]);
            let text = self.text();
            section(&[
                ("undo", t("Undo"), "text.undo", writes && text.can_undo()),
                ("redo", t("Redo"), "text.redo", writes && text.can_redo()),
            ]);
            let words = gio::Menu::new();
            words.append_submenu(Some(t("Formatting")), &formatting());
            if writes && self.in_table() {
                words.append_submenu(Some(t("Table")), &table());
            }
            menu.append_section(None, &words);
            let notes = gio::Menu::new();
            for (label, action) in [
                (t("Open today’s note"), "daily-note"),
                (t("Bookmarks"), "bookmarks"),
                (t("Insert template…"), "template"),
                (t("Properties"), "properties"),
                (t("Insert emoji"), "emoji"),
            ] {
                notes.append(Some(label), Some(&format!("win.{action}")));
            }
            menu.append_section(None, &notes);
        }
        let popup = gtk::PopoverMenu::from_model_full(&menu, gtk::PopoverMenuFlags::NESTED);
        popup.insert_action_group("text", Some(&actions));
        popup.set_has_arrow(false);
        popup.set_halign(gtk::Align::Start);
        order_keys(&popup);
        // A text view does not lay out the popovers that are attached to it.
        let holder = self.page_holder();
        popup.set_parent(&holder);
        let (x, y) = place.unwrap_or_else(|| {
            let at = view.iter_location(&buffer.iter_at_offset(buffer.cursor_position()));
            view.buffer_to_window_coords(gtk::TextWindowType::Widget, at.x(), at.y() + at.height())
        });
        let origin = gtk::graphene::Point::new(x as f32, y as f32);
        let point = view.compute_point(&holder, &origin).unwrap_or(origin);
        let point = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
        popup.set_pointing_to(Some(&point));
        self.lend_focus(&popup);
        popup.popup();
    }

    fn page_holder(&self) -> gtk::Widget {
        let pane: gtk::Widget = self.source_pane.clone().upcast();
        pane.ancestor(gtk::Box::static_type()).unwrap_or(pane)
    }
}

/// The rows and the columns of the table around the caret.
fn table() -> gio::Menu {
    let menu = gio::Menu::new();
    for part in format::TABLE.chunks(3) {
        let section = gio::Menu::new();
        for (id, _) in part {
            let command = commands::COMMANDS.iter().find(|(name, ..)| name == id);
            let label = command.map_or("", |(_, label, _)| t(label));
            section.append(Some(label), Some(&format!("win.{id}")));
        }
        menu.append_section(None, &section);
    }
    menu
}
