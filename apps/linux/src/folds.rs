//! Callouts that fold. The arrow at the end of a title shows and hides the lines below it. That
//! is kept while the note is open and never written.
use super::*;
use gtk::{graphene, gsk};

/// A callout that can be folded. Offsets are those of the source.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Fold {
    /// Where the line of the title begins.
    pub title: i32,
    /// The lines below the title, with the break of the last one.
    pub start: i32,
    pub end: i32,
    /// The last place of the caret that is still inside.
    pub last: i32,
    pub closed: bool,
    /// What finds it again after a change of the text: its title, and how many before it have the
    /// same one.
    pub key: (String, usize),
}

impl Fold {
    pub fn touches(&self, from: i32, to: i32) -> bool {
        self.title <= to && self.last >= from
    }
}

#[derive(Default)]
pub struct Folds {
    /// What the person chose, where that is not what the note says.
    chosen: RefCell<std::collections::HashMap<(String, usize), bool>>,
    /// The title that the Tab key went to in the reading view.
    at: Cell<Option<i32>>,
}

/// The side of the square that the arrow has.
pub(crate) const SIDE: f32 = 22.;

impl Ui {
    pub fn forget_folds(&self) {
        self.folding.chosen.borrow_mut().clear();
        self.folding.at.set(None);
    }

    fn is_closed(&self, fold: &Fold, reading: bool) -> bool {
        let chosen = self.folding.chosen.borrow().get(&fold.key).copied();
        let (from, to) = self.chosen();
        // Hidden text is not found, so all of it shows in the editor while someone searches.
        let open = !reading && (fold.touches(from, to) || self.find.area.is_visible());
        chosen.unwrap_or(fold.closed) && !open
    }

    /// The folds that are closed now, so that nothing else is drawn in them.
    pub(crate) fn closed(&self, folds: &[Fold], reading: bool) -> Vec<(i32, i32)> {
        let shut = folds.iter().filter(|fold| self.is_closed(fold, reading));
        shut.map(|fold| (fold.start, fold.end)).collect()
    }

    /// Hides the lines of closed callouts, and in the reading view those that hold a comment.
    pub(crate) fn show_folds(&self, reading: bool) {
        let view = self.display.borrow();
        if view.generation() != self.generation.get() || (view.folds.is_empty() && !reading) {
            return;
        }
        let page: gtk::TextView = if reading {
            self.reader.clone()
        } else {
            self.edit.clone().upcast()
        };
        let buffer = page.buffer();
        let mut gone = self.closed(&view.folds, reading);
        if !reading && self.mode.get() != Mode::Live {
            gone.clear();
        }
        if !reading {
            let same = |fold: &Fold| {
                let at = buffer.iter_at_offset(fold.start);
                let tag = buffer.tag_table().lookup("gone");
                let hidden = tag.is_some_and(|tag| at.has_tag(&tag));
                hidden == gone.iter().any(|(a, b)| *a <= fold.start && fold.end <= *b)
            };
            if view.folds.iter().all(same) {
                return;
            }
        }
        buffer.remove_tag_by_name("gone", &buffer.start_iter(), &buffer.end_iter());
        let lines = if reading { &view.empty[..] } else { &[] };
        for (start, end) in gone.iter().chain(lines) {
            let (from, to) = (buffer.iter_at_offset(*start), buffer.iter_at_offset(*end));
            buffer.apply_tag_by_name("gone", &from, &to);
        }
        if reading {
            // A table or a card does not go with its line.
            for fold in &view.folds {
                let mut at = buffer.iter_at_offset(fold.start);
                while at.offset() < fold.end {
                    let hidden = gone.iter().any(|(a, b)| (*a..*b).contains(&at.offset()));
                    for widget in at.child_anchor().iter().flat_map(|a| a.widgets()) {
                        widget.set_visible(!hidden);
                    }
                    if !at.forward_char() {
                        break;
                    }
                }
            }
        }
    }

    /// Where a place of the last parse is now. Whoever types does so at the caret.
    pub(crate) fn moved(&self, place: i32) -> i32 {
        let view = self.display.borrow();
        if view.generation() == self.generation.get() {
            return place;
        }
        let text = self.text();
        let more = text.char_count() - view.length();
        if place > text.cursor_position() - more.max(0) {
            place + more
        } else {
            place
        }
    }

    /// The titles that have an arrow, with whether they are closed.
    fn titles(&self, reading: bool) -> Vec<(Fold, bool)> {
        let view = self.display.borrow();
        let gone = self.closed(&view.folds, reading);
        let seen = |fold: &&Fold| {
            !gone
                .iter()
                .any(|(a, b)| *a <= fold.title && fold.title < *b)
        };
        let folds = view.folds.iter().filter(seen);
        folds
            .map(|fold| (fold.clone(), gone.contains(&(fold.start, fold.end))))
            .collect()
    }

    fn arrow_at(&self, page: &gtk::TextView, fold: &Fold) -> graphene::Rect {
        let (y, height) = page.line_yrange(&page.buffer().iter_at_offset(fold.title));
        let right = page.visible_rect().width() - page.right_margin();
        graphene::Rect::new(
            right as f32 - SIDE - 6.,
            y as f32 + (height as f32 - SIDE) / 2.,
            SIDE,
            SIDE,
        )
    }

    pub(crate) fn paint_folds(&self, page: &gtk::TextView, snapshot: &gtk::Snapshot) {
        let reading = page == &self.reader;
        if self.display.borrow().folds.is_empty() || !reading && self.mode.get() != Mode::Live {
            return;
        }
        let palette = self.palette.get();
        let seen = page.visible_rect();
        let buffer = page.buffer();
        for (mut fold, closed) in self.titles(reading) {
            if !reading {
                fold.title = self.moved(fold.title);
            }
            let (y, height) = page.line_yrange(&buffer.iter_at_offset(fold.title));
            if y + height < seen.y() || y > seen.y() + seen.height() {
                continue;
            }
            let area = self.arrow_at(page, &fold);
            if reading && self.folding.at.get() == Some(fold.title) && page.has_focus() {
                snapshot.append_border(
                    &gsk::RoundedRect::from_rect(area, 6.),
                    &[2.; 4],
                    &[look::color(palette.jade); 4],
                );
            }
            let (x, y) = (area.x() + SIDE / 2., area.y() + SIDE / 2.);
            let context = snapshot.append_cairo(&area);
            let ink = look::color(palette.muted);
            context.set_source_rgb(ink.red().into(), ink.green().into(), ink.blue().into());
            context.set_line_width(1.8);
            context.set_line_cap(gtk::cairo::LineCap::Round);
            context.set_line_join(gtk::cairo::LineJoin::Round);
            let (long, short) = (4.5, 2.25);
            let turn = |along: f32, across: f32| {
                let (a, b) = if closed {
                    (across, along)
                } else {
                    (along, across)
                };
                (f64::from(x + a), f64::from(y + b))
            };
            for (index, (a, b)) in [(-long, -short), (0., short), (long, -short)]
                .into_iter()
                .enumerate()
            {
                let (x, y) = turn(a, b);
                if index == 0 {
                    context.move_to(x, y);
                } else {
                    context.line_to(x, y);
                }
            }
            let _ = context.stroke();
        }
    }

    /// The callout whose title is under a point of a view. In the editor only the arrow counts.
    pub(crate) fn fold_at(&self, page: &gtk::TextView, x: i32, y: i32) -> Option<Fold> {
        let reading = page == &self.reader;
        let view = self.display.borrow();
        if view.generation() != self.generation.get()
            || view.folds.is_empty()
            || !reading && self.mode.get() != Mode::Live
        {
            return None;
        }
        let (x, y) = page.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let titles = self.titles(reading).into_iter().map(|(fold, _)| fold);
        titles.into_iter().find(|fold| {
            let (top, height) = page.line_yrange(&page.buffer().iter_at_offset(fold.title));
            let arrow = self.arrow_at(page, fold);
            y >= top && y < top + height && (reading || x as f32 >= arrow.x() - 4.)
        })
    }

    pub(crate) fn turn_fold(&self, reading: bool, fold: &Fold) {
        let closed = self.is_closed(fold, reading);
        // Whoever folds what the caret is in goes on below it.
        let (from, to) = self.chosen();
        if !reading && !closed && fold.touches(from, to) {
            let text = self.text();
            let below = fold.last < fold.end;
            let place = if below { fold.end } else { fold.title - 1 };
            if place < 0 {
                return;
            }
            text.place_cursor(&text.iter_at_offset(place));
        }
        let key = fold.key.clone();
        self.folding.chosen.borrow_mut().insert(key, !closed);
        let place = self.line_below(reading, fold.title);
        let below = place.map_or(0., |(below, ..)| below.max(0.));
        self.fold_again();
        self.hold(reading, fold.title, crate::scroll::Aim::Below(below));
    }

    fn fold_again(&self) {
        let mode = self.mode.get();
        if mode != Mode::Read {
            self.show_folds(false);
        }
        if mode.shows_reader() {
            self.show_folds(true);
        }
        self.forget_visible();
        self.schedule_styles();
        self.reader.queue_draw();
        self.edit.queue_draw();
    }

    /// Opens what hides a place that someone wants to see.
    pub(crate) fn unfold(&self, place: i32) {
        let reading = self.mode.get().shows_reader();
        let mut changed = false;
        for fold in &self.display.borrow().folds {
            if fold.start <= place && place < fold.end && self.is_closed(fold, reading) {
                let key = fold.key.clone();
                self.folding.chosen.borrow_mut().insert(key, false);
                changed = true;
            }
        }
        if changed {
            self.fold_again();
        }
    }

    /// Tab goes from title to title in the reading view, and Enter or Space folds.
    pub(crate) fn wire_folds(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            let held = state & gtk::accelerator_get_default_mod_mask();
            let back = key == gdk::Key::ISO_Left_Tab;
            let shift = back && held == gdk::ModifierType::SHIFT_MASK;
            if !ui.reader.has_focus() || !held.is_empty() && !shift {
                return glib::Propagation::Proceed;
            }
            let titles = ui.titles(true);
            let at = ui.folding.at.get();
            match key {
                gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                    let mut places = titles.iter().map(|(fold, _)| fold);
                    let next = if back {
                        at.and_then(|at| places.rfind(|fold| fold.title < at))
                    } else {
                        places.find(|fold| at.is_none_or(|at| fold.title > at))
                    };
                    ui.folding.at.set(next.map(|fold| fold.title));
                    ui.reader.queue_draw();
                    let Some(fold) = next else {
                        return glib::Propagation::Proceed;
                    };
                    ui.hold(true, fold.title, crate::scroll::Aim::Show(0.25));
                    notice::announce(&ui.reader, &fold.key.0, false);
                }
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                    let found = titles.iter().find(|(fold, _)| at == Some(fold.title));
                    let Some((fold, _)) = found else {
                        return glib::Propagation::Proceed;
                    };
                    ui.turn_fold(true, fold);
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.reader.add_controller(keys);
        let ui = self.clone();
        self.reader.connect_has_focus_notify(move |reader| {
            if !reader.has_focus() {
                ui.folding.at.set(None);
            }
            reader.queue_draw();
        });
    }
}
