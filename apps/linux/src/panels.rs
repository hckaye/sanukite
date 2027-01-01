//! The two panels beside the note. Where the note would get too narrow they lie over it, and go
//! away with a choice, with Escape and with a click beside them.
use super::*;

/// The least width that the text of a note keeps beside a panel.
const TEXT: i32 = 420;
/// The width from which the bar above the note has room for its tabs and all of its buttons.
const TOOLS: i32 = 560;
const LEAST: [i32; 2] = [180, 126];

pub(crate) struct Panels {
    /// The divided areas where the panels stand beside the note.
    pub splits: [gtk::Paned; 2],
    /// What a panel lies over: the whole window, and the note with its outline.
    pub grounds: [gtk::Overlay; 2],
    scrims: [gtk::Box; 2],
    over: Cell<[bool; 2]>,
}

impl Panels {
    pub fn new(splits: [gtk::Paned; 2]) -> Self {
        let ground = |split: &gtk::Paned| gtk::Overlay::builder().child(split).build();
        let scrim = || {
            let scrim = gtk::Box::new(Vertical, 0);
            scrim.add_css_class("scrim");
            scrim
        };
        Self {
            grounds: [ground(&splits[0]), ground(&splits[1])],
            scrims: [scrim(), scrim()],
            splits,
            over: Default::default(),
        }
    }
    pub fn lies_over(&self, index: usize) -> bool {
        self.over.get()[index]
    }
}

/// Which panels lie over the note in a window of this width.
fn lying(width: i32, panels: [i32; 2], shown: bool) -> [bool; 2] {
    let rail = width - panels[0] < TEXT;
    let beside = if shown && !rail { panels[0] } else { 0 };
    [rail, width - beside - panels[1] < TEXT]
}

/// Larger text needs more room, so a width counts as less of it.
fn usual(shown: i32) -> i32 {
    (f64::from(shown) / settings::side_scale()) as i32
}

impl Ui {
    fn sides(&self) -> [&gtk::Box; 2] {
        [&self.rail, &self.summary]
    }

    pub fn wire_panels(&self) {
        for (index, panel) in self.sides().into_iter().enumerate() {
            let ui = self.clone();
            panel.connect_visible_notify(move |panel| {
                ui.arrange();
                let other = 1 - index;
                if panel.is_visible() && ui.panels.lies_over(other) {
                    // Two panels over the note would leave nothing of it.
                    ui.sides()[other].set_visible(false);
                }
                ui.panels.scrims[index].set_visible(panel.is_visible());
            });
            let click = gtk::GestureClick::new();
            let ui = self.clone();
            click.connect_pressed(move |_, _, _, _| {
                ui.close_over();
                ui.focus_document();
            });
            self.panels.scrims[index].add_controller(click);
        }
        // With Tab the keyboard comes into the list of notes at the open one.
        let focus = gtk::EventControllerFocus::new();
        let ui = self.clone();
        focus.connect_enter(move |_| {
            if ui.win.gets_focus_visible()
                && let Some(path) = ui.selected_path()
            {
                ui.focus_entry(&path);
            }
        });
        self.list.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            let plain = (state & gtk::accelerator_get_default_mod_mask()).is_empty();
            if key == gdk::Key::Escape && plain && !ui.composing.get() && ui.step_back() {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.win.add_controller(keys);
    }

    /// One step back for Escape: out of the find bar, a panel over the note, a panel beside it and
    /// then the focus mode.
    fn step_back(&self) -> bool {
        if self.find.area.is_visible() {
            self.hide_find();
            self.focus_document();
        } else if self.close_over() {
            self.focus_document();
        } else if self.beside_the_note() {
            self.focus_document();
        } else if self.focus_layout.get().is_some() {
            self.dispatch("focus");
        } else {
            return false;
        }
        true
    }

    /// Whether the keyboard is in a panel, or in the messages with the AI.
    fn beside_the_note(&self) -> bool {
        let now = gtk::prelude::GtkWindowExt::focus(&self.win);
        let areas = [&self.rail, &self.summary, &self.chat];
        now.is_some_and(|now| areas.iter().any(|area| now.is_ancestor(*area)))
    }

    /// Closes the panels that lie over the note. Those beside it stay.
    pub fn close_over(&self) -> bool {
        let mut closed = false;
        for (index, panel) in self.sides().into_iter().enumerate() {
            if self.panels.lies_over(index) && panel.is_visible() {
                self.show_panel(panel, false);
                closed = true;
            }
        }
        closed
    }

    /// Says on its button how the note is shown. In a narrow bar an icon stands for the words, so
    /// that the name of the open note has room.
    pub fn show_mode(&self) {
        let (button, mode) = (&self.mode_button, self.mode.get());
        if self.spare[0].is_visible() {
            button.set_label(mode.label());
        } else {
            button.set_child(Some(&icon(Icon::View)));
        }
        name_mode(button, mode);
    }

    fn side_widths(&self) -> [i32; 2] {
        [0, 1].map(|index| {
            let width = self.preferences.borrow().side_width(index);
            width.max(LEAST[index])
        })
    }

    /// Which panels lie over the note when the window is this wide.
    pub fn lying_at(&self, width: i32) -> [bool; 2] {
        let wide = self.side_widths().map(usual);
        lying(usual(width), wide, self.rail.is_visible())
    }

    /// Puts each panel beside the note or over it, as the width of the window asks for.
    pub fn arrange(&self) {
        let width = self.win.width();
        if width <= 0 {
            return;
        }
        let (wide, next) = (self.side_widths(), self.lying_at(width));
        let beside = if self.rail.is_visible() && !next[0] {
            wide[0]
        } else {
            0
        };
        let roomy = usual(width - beside) >= TOOLS;
        if self.spare[0].is_visible() != roomy {
            for button in &self.spare {
                button.set_visible(roomy);
            }
            self.show_mode();
            // The names on the tabs are shorter then.
            let ui = self.clone();
            glib::idle_add_local_once(move || ui.update_tabs());
        }
        let now = self.panels.over.replace(next);
        for (index, panel) in self.sides().into_iter().enumerate() {
            let (split, ground) = (&self.panels.splits[index], &self.panels.grounds[index]);
            let scrim = &self.panels.scrims[index];
            if next[index] {
                panel.set_width_request(wide[index].min(width - 48));
            }
            if next[index] == now[index] {
                continue;
            }
            let none = gtk::Widget::NONE;
            if next[index] {
                if index == 0 {
                    split.set_start_child(none);
                } else {
                    split.set_end_child(none);
                }
                panel.set_halign(if index == 0 {
                    gtk::Align::Start
                } else {
                    gtk::Align::End
                });
                panel.add_css_class("over");
                scrim.set_visible(panel.is_visible());
                ground.add_overlay(scrim);
                ground.add_overlay(panel);
            } else {
                ground.remove_overlay(panel);
                ground.remove_overlay(scrim);
                panel.remove_css_class("over");
                panel.set_halign(gtk::Align::Fill);
                panel.set_width_request(-1);
                if index == 0 {
                    split.set_start_child(Some(panel));
                } else {
                    split.set_end_child(Some(panel));
                }
            }
        }
    }

    /// The window has another width. A panel that would now cover the note goes away.
    pub fn arrange_for_width(&self) {
        let before = self.panels.over.get();
        self.arrange();
        for (index, panel) in self.sides().into_iter().enumerate() {
            if self.panels.lies_over(index) && !before[index] && panel.is_visible() {
                self.show_panel(panel, false);
            }
        }
    }

    /// The keys inside a long list of buttons: the arrows move in it, and Tab leaves it.
    pub fn one_stop(list: &gtk::Box) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let rows = |list: &gtk::Box| -> Vec<gtk::Widget> {
            let all = std::iter::successors(list.first_child(), |row| row.next_sibling());
            all.filter(|row| row.is::<gtk::Button>()).collect()
        };
        let held = list.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(list) = held.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let rows = rows(&list);
            let Some(now) = rows.iter().position(|row| row.has_focus()) else {
                return glib::Propagation::Proceed;
            };
            let state = state & gtk::accelerator_get_default_mod_mask();
            let next = match key {
                _ if !(state - gdk::ModifierType::SHIFT_MASK).is_empty() => None,
                gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                    // The others are out of the way while GTK looks for the next stop.
                    for row in rows.iter().filter(|row| !row.has_focus()) {
                        row.set_focusable(false);
                    }
                    glib::idle_add_local_once(move || {
                        rows.iter().for_each(|row| row.set_focusable(true));
                    });
                    return glib::Propagation::Proceed;
                }
                gdk::Key::Down => rows.get(now + 1),
                gdk::Key::Up => now.checked_sub(1).and_then(|before| rows.get(before)),
                gdk::Key::Home => rows.first(),
                gdk::Key::End => rows.last(),
                _ => None,
            };
            match (key, next) {
                (_, Some(row)) => _ = row.grab_focus(),
                (gdk::Key::Down | gdk::Key::Up, None) if state.is_empty() => {}
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        list.add_controller(keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_lies_over_the_note_where_the_text_would_be_too_narrow() {
        let wide = [244, 238];
        assert_eq!(lying(1220, wide, true), [false, false]);
        // The outline fits only without the list.
        assert_eq!(lying(800, wide, true), [false, true]);
        assert_eq!(lying(800, wide, false), [false, false]);
        assert_eq!(lying(640, wide, false), [true, true]);
    }
}
