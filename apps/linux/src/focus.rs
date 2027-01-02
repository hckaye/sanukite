//! Where the keyboard is after a window or a panel has closed: where it was before.
use super::*;

/// The place of the keyboard before a command ran.
pub(crate) struct Place {
    widget: Option<gtk::Widget>,
    in_list: bool,
    page: String,
    asked: u32,
}

impl Ui {
    pub fn holds_focus(&self, panel: &impl IsA<gtk::Widget>) -> bool {
        let now = gtk::prelude::GtkWindowExt::focus(&self.win);
        now.is_some_and(|now| now == *panel.upcast_ref() || now.is_ancestor(panel))
    }

    pub fn in_list(&self) -> bool {
        self.holds_focus(&self.list)
    }

    pub fn place(&self) -> Place {
        Place {
            widget: gtk::prelude::GtkWindowExt::focus(&self.win),
            in_list: self.in_list(),
            page: self.page.borrow().path.clone(),
            asked: self.asked.get(),
        }
    }

    /// A question that changed no page leads back to where it was asked, and so does a change to an
    /// entry of the list. Everything else goes on in the note.
    pub fn return_to(&self, place: Place) {
        let entry = self.changed_entry.take() && place.in_list;
        let answered = self.asked.get() != place.asked && self.page.borrow().path == place.page;
        if place.in_list && (entry || answered) {
            if let Some(path) = self.selected_path() {
                self.focus_entry(&path);
            }
        } else if let Some(widget) = place.widget.filter(|w| answered && w.is_mapped()) {
            widget.grab_focus();
        } else {
            self.focus_document();
        }
    }

    /// Takes a menu away once it has closed, and gives the keyboard back unless a command has it.
    pub fn lend_focus(&self, popup: &impl IsA<gtk::Popover>) {
        let (ui, place) = (self.clone(), Cell::new(Some(self.place())));
        // The tip of what lies below would come over the menu.
        let mut tips = vec![];
        if let Some(parent) = popup.upcast_ref::<gtk::Popover>().parent() {
            hush(&parent, &mut tips);
        }
        popup.connect_closed(move |popup| {
            for widget in tips.iter().filter_map(|tip| tip.upgrade()) {
                widget.set_has_tooltip(true);
            }
            let popup = popup.clone().upcast::<gtk::Popover>();
            let (ui, place) = (ui.clone(), place.take());
            // The chosen command runs after the menu has closed.
            glib::idle_add_local_once(move || {
                popup.unparent();
                let Some(place) = place.filter(|_| !ui.busy.get()) else {
                    return;
                };
                ui.settle(place);
            });
        });
    }

    fn settle(&self, place: Place) {
        match place.widget.filter(|widget| widget.is_mapped()) {
            _ if place.in_list => {
                if let Some(path) = self.selected_path() {
                    self.focus_entry(&path);
                }
            }
            Some(widget) => _ = widget.grab_focus(),
            None => self.focus_document(),
        }
    }

    /// The menu of a button leaves the keyboard on the button. It goes back to the text when a
    /// click opened the menu.
    pub fn lend_to_menu(&self, button: &gtk::MenuButton) {
        let Some(toggle) = button.first_child().and_downcast::<gtk::ToggleButton>() else {
            return;
        };
        let (ui, place) = (self.clone(), Cell::new(None));
        toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                place.set(Some(ui.place()));
                return;
            }
            let (ui, toggle, place) = (ui.clone(), toggle.clone(), place.take());
            glib::idle_add_local_once(move || {
                // A command that opened a field has it by now.
                let now = gtk::prelude::GtkWindowExt::focus(&ui.win);
                let left = now.is_none_or(|now| now == toggle || now.is_ancestor(&toggle));
                if let Some(place) = place.filter(|_| left && !ui.busy.get()) {
                    ui.settle(place);
                }
            });
        });
    }

    /// Puts the keyboard on a row of the list, once the list has made it.
    pub fn focus_entry(&self, path: &str) {
        self.select_path(path);
        self.show_selected();
        self.list.grab_focus();
        let (ui, path) = (self.clone(), path.to_owned());
        // Another row can be asked for before this one is made.
        let turn = self.row_turn.get() + 1;
        self.row_turn.set(turn);
        // The rows of a list that has just changed are made again within some frames.
        let frames = Cell::new(4);
        self.list.add_tick_callback(move |list, _| {
            if ui.row_turn.get() != turn {
                return glib::ControlFlow::Break;
            }
            let index = ui.paths.borrow().iter().position(|p| *p == path);
            let name = index.map(|index| format!("entry-{index}"));
            let rows = std::iter::successors(list.first_child(), |row| row.next_sibling());
            let mut rows = rows.filter(|row| {
                let content = row.first_child();
                content.map(|content| content.widget_name().to_string()) == name
            });
            // Not when someone went on elsewhere in the meantime.
            let now = gtk::prelude::GtkWindowExt::focus(&ui.win);
            if let Some(row) = rows.next().filter(|_| now.is_none() || ui.in_list())
                && now.as_ref() != Some(&row)
            {
                row.grab_focus();
            }
            frames.set(frames.get() - 1);
            if frames.get() > 0 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    /// Hides or shows a panel. The keyboard does not stay in one that is gone.
    pub fn show_panel(&self, panel: &impl IsA<gtk::Widget>, on: bool) {
        let held = !on && self.holds_focus(panel);
        panel.set_visible(on);
        if held {
            self.focus_document();
        }
    }
}

/// The first thing to work with. A text that can be selected takes the keyboard too, but nobody
/// starts there.
pub(crate) fn first_control(widget: &gtk::Widget) -> Option<gtk::Widget> {
    if widget.is::<gtk::Label>() || !widget.get_visible() || !widget.get_sensitive() {
        return None;
    }
    if widget.is_focusable() {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        if let Some(found) = first_control(&next) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

fn hush(widget: &gtk::Widget, tips: &mut Vec<glib::WeakRef<gtk::Widget>>) {
    if widget.has_tooltip() {
        widget.set_has_tooltip(false);
        tips.push(widget.downgrade());
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        hush(&next, tips);
        child = next.next_sibling();
    }
}
