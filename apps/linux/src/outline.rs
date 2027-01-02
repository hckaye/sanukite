//! The headings of the note. The one of the part on the screen is marked and stays in sight.
use super::*;

/// More headings than anyone looks through.
pub(crate) const MOST: usize = 500;

/// How far down the page the line lies that decides which heading is the current one. Near the
/// ends of the note it goes to the edges, so that the first and the last heading get their turn.
fn mark_line(value: f64, page: f64, upper: f64) -> f64 {
    let usual = (page * 0.3).min(value + 40.);
    // Within the last page it goes down to the edge, or all along a note that has hardly more.
    let whole = (upper - page).max(0.);
    let from = (whole - page).max(0.);
    if value > from && whole > 0. {
        usual + (page - usual) * ((value - from) / (whole - from)).min(1.)
    } else {
        usual
    }
}

impl Ui {
    fn entries(&self) -> Vec<gtk::Button> {
        let all = std::iter::successors(self.outline.first_child(), |row| row.next_sibling());
        all.filter_map(|row| row.downcast().ok()).collect()
    }

    /// The keyboard goes to the heading of the part on the screen, and the panel opens for it. From
    /// there the same key closes the panel.
    pub fn go_to_outline(&self) {
        let shown = self.summary.is_visible();
        let held = shown && self.holds_focus(&self.summary);
        if !shown {
            self.show_panel(&self.summary, true);
        }
        let entries = self.entries();
        let current = entries.iter().find(|entry| entry.has_css_class("current"));
        let place = current.or(entries.first()).cloned().map(Cast::upcast);
        // A note without headings can have links.
        let place = place.or_else(|| focus::first_control(self.summary.upcast_ref()));
        if held || shown && place.is_none() {
            self.show_panel(&self.summary, false);
        } else if let Some(place) = place {
            place.grab_focus();
        }
    }

    /// What stands in a part of the panel that has nothing to show yet.
    pub fn hint(area: &gtk::Box, words: &str) {
        let label = gtk::Label::builder()
            .label(words)
            .wrap(true)
            .xalign(0.0)
            .build();
        label.add_css_class("nothing");
        area.append(&label);
    }

    /// Most edits only move offsets. The buttons stay, and a button finds the place of its heading
    /// when it is pressed.
    pub fn show_outline(&self) {
        let view = self.display.borrow();
        let mut entries = self.entries();
        if entries.is_empty() || view.headings.is_empty() {
            clear(&self.outline);
            entries.clear();
        }
        for (index, heading) in view.headings.iter().enumerate() {
            let indent = 10 * i32::from(heading.level.saturating_sub(1));
            if let Some(entry) = entries.get(index) {
                if let Some(label) = entry.child().and_downcast::<gtk::Label>() {
                    if label.text() != heading.title {
                        label.set_text(&heading.title);
                        entry.set_tooltip_text(Some(&heading.title));
                    }
                    if label.margin_start() != indent {
                        label.set_margin_start(indent);
                    }
                }
                continue;
            }
            self.section(&self.outline, &heading.title, move |ui| {
                let place = ui.display.borrow().headings.get(index).map(|h| h.start);
                if let Some(place) = place {
                    ui.close_over();
                    ui.outline_jump(place);
                }
            });
            if let Some(entry) = self.outline.last_child().and_downcast::<gtk::Button>()
                && let Some(label) = entry.child()
            {
                label.set_margin_start(indent);
            }
        }
        for entry in entries.iter().skip(view.headings.len()) {
            self.outline.remove(entry);
        }
        if view.headings.is_empty() {
            Self::hint(&self.outline, t("The headings of this note appear here."));
        }
        drop(view);
        self.mark_soon();
    }

    /// The outline takes the room that the links below it do not need, and at least two fifths of
    /// the panel.
    pub fn size_outline(&self) {
        let (Some(rest), whole) = (self.links.parent(), self.summary.height()) else {
            return;
        };
        if whole <= 1 {
            return;
        }
        let (_, others, ..) = rest.measure(Vertical, rest.width().max(1));
        let title = self.summary.first_child().map_or(0, |title| title.height());
        let most = (whole - others - title - 16).max(whole * 2 / 5).max(120);
        if self.outline_pane.max_content_height() != most {
            self.outline_pane.set_max_content_height(most);
        }
    }

    /// After the page moved. Many moves in one moment are one.
    pub fn mark_soon(&self) {
        if self.marking.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(60), move || {
            ui.marking.set(false);
            ui.size_outline();
            ui.mark_heading();
        });
    }

    fn mark_heading(&self) {
        let reading = self.mode.get() == Mode::Read;
        let (view, pane): (gtk::TextView, _) = if reading {
            (self.reader.clone(), &self.read_pane)
        } else {
            (self.edit.clone().upcast(), &self.source_pane)
        };
        let bar = pane.vadjustment();
        if !view.is_mapped() || bar.page_size() <= 1. {
            return;
        }
        let y = bar.value() + mark_line(bar.value(), bar.page_size(), bar.upper());
        let (at, _) = view.line_at_y(y as i32);
        let at = at.offset();
        let current = {
            let headings = &self.display.borrow().headings;
            let found = headings.partition_point(|heading| heading.start <= at);
            // At the start of the note it is the first one that can be seen.
            let (end, _) = view.line_at_y((bar.value() + bar.page_size()) as i32);
            let seen = headings.first().is_some_and(|h| h.start <= end.offset());
            if found == 0 && bar.value() <= bar.lower() && seen {
                1
            } else {
                found
            }
        };
        for (index, entry) in self.entries().iter().enumerate() {
            let marked = index + 1 == current;
            if marked == entry.has_css_class("current") {
                continue;
            }
            if !marked {
                entry.remove_css_class("current");
                describe(entry, "");
                continue;
            }
            entry.add_css_class("current");
            describe(entry, t("Current section"));
            let list = self.outline.clone();
            let scroller = self.outline_pane.clone();
            if let Some(place) = entry.compute_bounds(&list) {
                let (top, height) = (f64::from(place.y()), f64::from(place.height()));
                let room = height.min(scroller.vadjustment().page_size() / 3.);
                scroller
                    .vadjustment()
                    .clamp_page(top - room, top + height + room);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_that_marks_a_heading_reaches_both_ends() {
        // At the start it lies near the top, in the middle at three tenths, at the end at the edge.
        assert_eq!(mark_line(0., 600., 6000.), 40.);
        assert_eq!(mark_line(2000., 600., 6000.), 180.);
        assert_eq!(mark_line(5400., 600., 6000.), 600.);
        // A note that fits the page has no part that is more on the screen than another.
        assert_eq!(mark_line(0., 600., 600.), 40.);
        // One and a half pages: the first heading at the start, the last one at the end.
        assert_eq!(mark_line(0., 600., 900.), 40.);
        assert_eq!(mark_line(300., 600., 900.), 600.);
    }
}
