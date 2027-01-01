//! What a tab offers beside opening and closing it: a menu, a fixed place and another order.
use super::*;

/// How far the pointer moves before a press on a tab becomes a drag.
const DRAG: f64 = 8.0;
/// How far the strip fades at an edge behind which there are more tabs.
const FADE: f64 = 40.0;

impl Ui {
    /// The tabs in their order, those with a fixed place first.
    pub fn sort_tabs(config: &mut editor::Session) {
        let pinned = &config.pinned;
        config.tabs.sort_by_key(|path| !pinned.contains(path));
    }

    /// Scrolls the strip to the open tab once the tabs have their places.
    pub fn show_active_tab(&self) {
        let strip = self.strip.clone();
        // The strip learns its new width only some frames after the tabs changed.
        let frames = Cell::new(0);
        self.tabs.add_tick_callback(move |tabs, _| {
            let mut child = tabs.first_child();
            while let Some(tab) = child {
                if tab.has_css_class("active")
                    && let Some(area) = tab.compute_bounds(tabs)
                {
                    let (from, to) = (f64::from(area.x()), f64::from(area.x() + area.width()));
                    // The edges fade where there are more tabs, and this one is not below that.
                    let bar = strip.hadjustment();
                    let clear = ((bar.page_size() - (to - from)) / 2.).clamp(0., FADE);
                    bar.clamp_page(from - clear, to + clear);
                }
                child = tab.next_sibling();
            }
            frames.set(frames.get() + 1);
            if frames.get() < 12 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    pub fn pin_label(&self, path: &str) -> &'static str {
        if self.config.borrow().pinned.contains(path) {
            t("Unpin tab")
        } else {
            t("Pin tab")
        }
    }

    pub fn pin_tab(&self, path: &str) -> Result<()> {
        {
            let mut config = self.config.borrow_mut();
            if !config.pinned.remove(path) {
                config.pinned.insert(path.to_owned());
            }
        }
        self.update_tabs();
        self.remember()
    }

    /// Closes the tabs beside this one. Those with a fixed place stay.
    pub async fn close_others(&self, path: &str) -> Result<()> {
        let others: Vec<String> = {
            let config = self.config.borrow();
            let other = |tab: &&String| *tab != path && !config.pinned.contains(*tab);
            config.tabs.iter().filter(other).cloned().collect()
        };
        if self.page.borrow().path != path {
            self.navigate(path, "", None).await?;
        }
        for other in others {
            self.close_tab(&other, true).await?;
        }
        self.remember()
    }

    /// Moves the open tab by one place among those of its kind.
    pub fn move_tab(&self, forward: bool) -> Result<()> {
        let path = self.page.borrow().path.clone();
        {
            let mut config = self.config.borrow_mut();
            let Some(from) = config.tabs.iter().position(|tab| *tab == path) else {
                return Ok(());
            };
            let to = if forward {
                from + 1
            } else {
                from.wrapping_sub(1)
            };
            if to < config.tabs.len() {
                config.tabs.swap(from, to);
            }
        }
        self.update_tabs();
        self.remember()
    }

    pub fn tab_menu(&self, tab: &gtk::Box, path: &str) {
        let press = gtk::GestureClick::new();
        press.set_button(gdk::BUTTON_SECONDARY);
        let (ui, path) = (self.clone(), path.to_owned());
        press.connect_pressed(move |gesture, _, x, y| {
            let Some(tab) = gesture.widget() else { return };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let menu = gio::Menu::new();
            let actions = gio::SimpleActionGroup::new();
            type Run = fn(&Ui, String);
            let commands: [(&str, &str, Run); 6] = [
                ("close", t("Close"), |ui, path| {
                    ui.transition(move |ui| async move {
                        ui.close_tab(&path, true).await?;
                        ui.remember()
                    });
                }),
                ("others", t("Close other tabs"), |ui, path| {
                    ui.transition(move |ui| async move { ui.close_others(&path).await });
                }),
                ("reopen", t("Reopen closed tab"), |ui, _| {
                    ui.dispatch("reopen-tab")
                }),
                ("pin", ui.pin_label(&path), |ui, path| {
                    if let Err(error) = ui.pin_tab(&path) {
                        ui.report(&error.to_string());
                    }
                }),
                ("link", t("Copy link"), |ui, path| {
                    ui.entry_action("link", path, false)
                }),
                ("rename", t("Rename…"), |ui, path| {
                    ui.entry_action("rename", path, false)
                }),
            ];
            for part in [&commands[..3], &commands[3..4], &commands[4..]] {
                let items = gio::Menu::new();
                for &(name, label, run) in part {
                    let action = gio::SimpleAction::new(name, None);
                    let (ui, path) = (ui.clone(), path.clone());
                    action.connect_activate(move |_, _| run(&ui, path.clone()));
                    actions.add_action(&action);
                    items.append(Some(label), Some(&format!("tab.{name}")));
                }
                menu.append_section(None, &items);
            }
            let popup = gtk::PopoverMenu::from_model(Some(&menu));
            popup.insert_action_group("tab", Some(&actions));
            popup.set_has_arrow(false);
            popup.set_halign(gtk::Align::Start);
            popup.set_parent(&tab);
            popup.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            ui.lend_focus(&popup);
            popup.popup();
        });
        tab.add_controller(press);
    }

    /// Tabs change places while one is dragged over its neighbours.
    pub fn wire_tab_order(&self) {
        let drag = gtk::GestureDrag::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let held: Rc<Cell<Option<usize>>> = Default::default();
        let tabs = self.tabs.clone();
        let find = move |x: f64| {
            let mut child = tabs.first_child();
            let mut index = 0;
            while let Some(tab) = child {
                let area = tab.compute_bounds(&tabs)?;
                if x < f64::from(area.x() + area.width()) {
                    return Some((index, tab));
                }
                child = tab.next_sibling();
                index += 1;
            }
            None
        };
        let (ui, from, at) = (self.clone(), held.clone(), find.clone());
        drag.connect_drag_begin(move |_, x, _| {
            let count = ui.config.borrow().tabs.len();
            from.set(at(x).map(|(i, _)| i).filter(|i| *i < count));
        });
        let (ui, from, at) = (self.clone(), held.clone(), find);
        drag.connect_drag_update(move |gesture, dx, _| {
            let (Some(index), Some((start, _))) = (from.get(), gesture.start_point()) else {
                return;
            };
            if dx.abs() < DRAG {
                return;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let Some((target, _)) = at(start + dx) else {
                return;
            };
            let mut config = ui.config.borrow_mut();
            let kind = |i: usize| config.tabs.get(i).map(|tab| config.pinned.contains(tab));
            if target == index || kind(target).is_none() || kind(target) != kind(index) {
                return;
            }
            let moved = config.tabs.remove(index);
            config.tabs.insert(target, moved);
            drop(config);
            from.set(Some(target));
            ui.update_tabs();
        });
        let (ui, from) = (self.clone(), held);
        drag.connect_drag_end(move |_, dx, _| {
            if from.take().is_none() || dx.abs() < DRAG {
                return;
            }
            if let Err(error) = ui.remember() {
                ui.report(&error.to_string());
            }
            ui.focus_document();
        });
        self.tabs.add_controller(drag);
        // A wheel that only turns one way moves the tabs along.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let bar = self.strip.hadjustment();
        wheel.connect_scroll(move |wheel, _, turn| {
            if turn == 0. || bar.upper() <= bar.page_size() {
                return glib::Propagation::Proceed;
            }
            let step = match wheel.unit() {
                gdk::ScrollUnit::Surface => 1.,
                _ => 90.,
            };
            bar.set_value(bar.value() + turn * step);
            glib::Propagation::Stop
        });
        self.strip.add_controller(wheel);
        // A window that gets narrower keeps the open tab in sight.
        let ui = self.clone();
        self.strip
            .hadjustment()
            .connect_page_size_notify(move |_| ui.show_active_tab());
    }
}
