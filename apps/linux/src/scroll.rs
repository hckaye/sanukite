//! Keeps a line where it belongs on the page. GTK knows how high lines are only after it has laid
//! them out, and the styles of a line come once it can be seen. So the place of a line is looked up
//! again with every frame until it stays, instead of being computed once.
use super::*;
use std::time::{Duration, Instant};

/// A line of the note and how far below the edge of the page it stands.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Spot {
    line: i32,
    below: f64,
}

impl Spot {
    pub fn line(&self) -> i32 {
        self.line
    }
    pub fn aim(&self) -> Aim {
        Aim::Below(self.below)
    }
}

#[derive(Clone, Copy)]
pub enum Aim {
    /// A part of the height of the page.
    At(f64),
    /// Where it is when it can be seen well, or else a part of the height of the page.
    Show(f64),
    /// This far below the edge.
    Below(f64),
    /// This part of the paragraph is above the edge.
    Past(f64),
    /// Wherever the caret is, with a little room around it.
    Caret,
}

#[derive(Clone, Copy)]
struct Hold {
    line: i32,
    aim: Aim,
    /// The line with the caret stays in sight, whatever the aim is.
    caret: bool,
    frames: u32,
    still: u32,
}

/// One for the editor and one for the reading view.
#[derive(Default)]
pub struct Holds {
    held: [std::cell::Cell<Option<Hold>>; 2],
    runs: [std::cell::Cell<bool>; 2],
    key: std::cell::Cell<Option<Instant>>,
    /// The side of the split view that someone moves: the reading view, or the source.
    leads: std::cell::Cell<bool>,
    /// Someone writes, and did not scroll or click since.
    writes: std::cell::Cell<bool>,
}

// Half a second without a change is enough, and four are the most.
const STILL: u32 = 30;
const FRAMES: u32 = 240;

impl Ui {
    pub(crate) fn page_view(&self, reading: bool) -> (gtk::TextView, &gtk::ScrolledWindow) {
        if reading {
            (self.reader.clone(), &self.read_pane)
        } else {
            (self.edit.clone().upcast(), &self.source_pane)
        }
    }

    pub fn wire_scroll(&self) {
        for reading in [false, true] {
            let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            wheel.connect_scroll(move |_, _, _| {
                ui.scrolling.writes.set(false);
                ui.scrolling.leads.set(reading);
                ui.release(reading);
                glib::Propagation::Proceed
            });
            let (view, pane) = self.page_view(reading);
            pane.add_controller(wheel);
            // The pointer is over the side that is moved with the wheel or the scroll bar.
            let pointer = gtk::EventControllerMotion::new();
            let ui = self.clone();
            let last = std::rc::Rc::new(std::cell::Cell::new((-1., -1.)));
            let entered = last.clone();
            pointer.connect_enter(move |_, x, y| entered.set((x, y)));
            pointer.connect_motion(move |_, x, y| {
                // GTK also says so when the page moves below a pointer that rests.
                if last.replace((x, y)) != (x, y) {
                    ui.scrolling.leads.set(reading);
                }
            });
            pane.add_controller(pointer);
            let press = gtk::GestureClick::new();
            press.set_button(0);
            press.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            press.connect_pressed(move |_, _, _, _| {
                ui.scrolling.writes.set(false);
                ui.scrolling.leads.set(reading);
            });
            pane.add_controller(press);
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            keys.connect_key_pressed(move |_, key, _, state| {
                ui.scrolling.leads.set(reading);
                if !reading {
                    return glib::Propagation::Proceed;
                }
                // GTK would go to where the end of the note was before the lines on the way there
                // had their height.
                use gdk::Key;
                let held = state & gtk::accelerator_get_default_mod_mask();
                let only = held.is_empty() || held == gdk::ModifierType::CONTROL_MASK;
                let page = ui.read_pane.vadjustment().page_size();
                match key {
                    Key::Home | Key::KP_Home if only => ui.hold(true, 0, Aim::Below(page)),
                    Key::End | Key::KP_End if only => {
                        let end = ui.reader.buffer().char_count();
                        ui.hold(true, end, Aim::Below(0.));
                    }
                    _ => {
                        ui.release(true);
                        return glib::Propagation::Proceed;
                    }
                }
                glib::Propagation::Stop
            });
            view.add_controller(keys);
        }
    }

    /// The other side of the split view shows the same part of the note.
    pub fn scroll_along(&self, reading: bool) {
        if self.mode.get() != Mode::Split || self.scrolling.leads.get() != reading {
            return;
        }
        let (view, pane) = self.page_view(reading);
        let bar = pane.vadjustment();
        if !view.is_mapped() || bar.page_size() <= 1. {
            return;
        }
        if bar.value() <= bar.lower() {
            return self.hold_along(!reading, 0, Aim::Below(bar.page_size()));
        }
        if bar.value() >= bar.upper() - bar.page_size() - 1. {
            let end = view.buffer().char_count();
            return self.hold_along(!reading, end, Aim::Below(0.));
        }
        let (line, top) = view.line_at_y(bar.value() as i32);
        let (_, height) = view.line_yrange(&line);
        let past = (bar.value() - f64::from(top)) / f64::from(height.max(1));
        self.hold_along(!reading, line.offset(), Aim::Past(past.clamp(0., 1.)));
    }

    pub fn scroll_along_writing(&self) {
        if self.scrolling.writes.get() {
            self.scroll_along(false);
        }
    }

    /// Keeps a line of the reading view in its place. While someone writes beside it, what they
    /// write comes first: a picture is much higher than its source.
    pub fn hold_along(&self, reading: bool, line: i32, aim: Aim) {
        let beside = reading && self.mode.get() == Mode::Split && !self.scrolling.leads.get();
        self.hold_with(reading, line, aim, beside && self.scrolling.writes.get());
    }

    /// The person scrolls, so the page is theirs.
    fn release(&self, reading: bool) {
        self.scrolling.held[usize::from(reading)].set(None);
    }

    pub fn release_all(&self) {
        self.release(false);
        self.release(true);
    }
    pub fn follows_caret(&self) -> bool {
        let held = self.scrolling.held[0].get();
        held.is_some_and(|h| matches!(h.aim, Aim::Caret | Aim::At(_) | Aim::Show(_)))
    }

    /// Notes that a key was pressed. Only then the page follows the caret, not after a click.
    pub fn key_pressed(&self) {
        self.scrolling.key.set(Some(Instant::now()));
    }

    /// The caret moved or the text changed.
    pub fn follow_caret(&self) {
        let recent = |key: Instant| key.elapsed() < Duration::from_secs(1);
        if self.scrolling.key.get().is_some_and(recent) && !self.injecting.get() {
            self.hold(false, 0, Aim::Caret);
            self.scrolling.writes.set(true);
            self.scroll_along(false);
        }
    }

    pub(crate) fn line_below(&self, reading: bool, line: i32) -> Option<(f64, f64, f64)> {
        let (view, _) = self.page_view(reading);
        let area = view.visible_rect();
        let buffer = view.buffer();
        let at = buffer.iter_at_offset(line.clamp(0, buffer.char_count()));
        let place = view.iter_location(&at);
        (area.height() > 1).then(|| {
            (
                f64::from(place.y() - area.y()),
                f64::from(place.height()),
                f64::from(area.height()),
            )
        })
    }

    /// The line to come back to: the one with the caret when it can be seen, or else the top one.
    pub fn spot(&self, reading: bool) -> Option<Spot> {
        let (view, _) = self.page_view(reading);
        if !view.is_mapped() {
            return None;
        }
        let caret = self.text().cursor_position();
        if let Some((below, height, page)) = self.line_below(reading, caret)
            && !reading
            && below >= 0.
            && below + height <= page
        {
            return Some(Spot { line: caret, below });
        }
        let area = view.visible_rect();
        let (mut top, _) = view.line_at_y(area.y());
        // A line that is cut at the edge is not the one that is being read.
        if view.iter_location(&top).y() < area.y() {
            top.forward_line();
        }
        let line = top.offset();
        let (below, ..) = self.line_below(reading, line)?;
        Some(Spot { line, below })
    }

    /// The same for later or for another view. The start of a note stays its start.
    pub fn resting_place(&self) -> Option<Spot> {
        self.place_of(self.mode.get() == Mode::Read)
    }
    pub fn place_of(&self, reading: bool) -> Option<Spot> {
        let (view, pane) = self.page_view(reading);
        let bar = pane.vadjustment();
        if view.is_mapped() && bar.value() <= bar.lower() {
            return Some(Spot {
                line: 0,
                below: bar.page_size(),
            });
        }
        self.spot(reading)
    }

    pub fn go_to_spot(&self, reading: bool, place: Spot) {
        self.hold(reading, place.line, Aim::Below(place.below));
    }

    /// Whether the page is still on its way to a line. The way starts anew then, as for more that
    /// came in between and moves the lines.
    pub fn keeps_going(&self, reading: bool) -> bool {
        let held = &self.scrolling.held[usize::from(reading)];
        if let Some(mut hold) = held.get() {
            (hold.frames, hold.still) = (0, 0);
            held.set(Some(hold));
        }
        held.get().is_some()
    }

    /// Shows the page as it is for a moment longer, while the next one gets its looks behind it, so
    /// that nobody sees Markdown turn into what it means.
    pub fn keep_page(&self, next: Mode) {
        let now = self.mode.get();
        let (page, _) = self.page_view(now == Mode::Read);
        if [now, next].contains(&Mode::Split)
            || next == Mode::Source
            || !page.is_mapped()
            || self.veil.is_visible()
        {
            return;
        }
        self.dressed.set(false);
        let image = gtk::WidgetPaintable::new(Some(&page)).current_image();
        self.veil.set_paintable(Some(&image));
        self.veil.set_visible(true);
        let (ui, since) = (self.clone(), Instant::now());
        let ready = std::cell::Cell::new(0);
        self.veil.add_tick_callback(move |veil, _| {
            let at_rest = ui.scrolling.held.iter().all(|held| {
                let held = held.get();
                held.is_none_or(|hold| hold.still > 0)
            });
            ready.set(if ui.dressed.get() && at_rest {
                ready.get() + 1
            } else {
                0
            });
            if ready.get() < 2 && since.elapsed() < Duration::from_millis(150) {
                return glib::ControlFlow::Continue;
            }
            veil.set_visible(false);
            veil.set_paintable(gdk::Paintable::NONE);
            glib::ControlFlow::Break
        });
    }

    pub fn hold(&self, reading: bool, line: i32, aim: Aim) {
        self.hold_with(reading, line, aim, false);
    }
    fn hold_with(&self, reading: bool, line: i32, aim: Aim, caret: bool) {
        let index = usize::from(reading);
        let next = Hold {
            line,
            aim,
            caret,
            frames: 0,
            still: 0,
        };
        self.scrolling.held[index].set(Some(next));
        if self.scrolling.runs[index].replace(true) {
            return;
        }
        let ui = self.clone();
        let (view, _) = self.page_view(reading);
        view.add_tick_callback(move |_, _| {
            let next = ui.scrolling.held[index]
                .get()
                .and_then(|h| ui.steady(reading, h));
            ui.scrolling.held[index].set(next);
            ui.scrolling.runs[index].set(next.is_some());
            next.map_or(glib::ControlFlow::Break, |_| glib::ControlFlow::Continue)
        });
    }

    // One frame. None once the line stays where it should be.
    fn steady(&self, reading: bool, mut hold: Hold) -> Option<Hold> {
        hold.frames += 1;
        if hold.frames > FRAMES || hold.still > STILL {
            return None;
        }
        if matches!(hold.aim, Aim::Caret) {
            hold.line = self.text().cursor_position();
        }
        let Some((below, height, page)) = self.line_below(reading, hold.line) else {
            return Some(hold);
        };
        // Two lines above and below the caret.
        let room = (height * 2.).min(60.).min(page / 4.);
        let lowest = (page - height - room).max(0.);
        // How much further down the page has to be for the line with the caret.
        let more = |wanted: f64| {
            let text = self.text();
            // The reading view gets the text at the next pause. What follows the caret is the same.
            let after = text.char_count() - text.cursor_position();
            let caret = self.page_view(reading).0.buffer().char_count() - after;
            let Some((at, height, page)) = self.line_below(reading, caret).filter(|_| hold.caret)
            else {
                return wanted;
            };
            let (room, at) = ((height * 2.).min(60.).min(page / 4.), at - below + wanted);
            let lowest = (page - height - room).max(0.);
            wanted + at.clamp(room.min(lowest), lowest) - at
        };
        if let Aim::Past(part) = hold.aim {
            let (view, _) = self.page_view(reading);
            let buffer = view.buffer();
            let at = buffer.iter_at_offset(hold.line.clamp(0, buffer.char_count()));
            let (_, whole) = view.line_yrange(&at);
            let above = f64::from(view.iter_location(&at).y() - view.line_yrange(&at).0);
            let wanted = more(above - part * f64::from(whole));
            return Some(self.bring(reading, hold, below, wanted));
        }
        let wanted = match hold.aim {
            Aim::At(part) => page * part,
            Aim::Below(below) => below,
            Aim::Caret => below.clamp(room.min(lowest), lowest),
            Aim::Show(part) => {
                let seen = below >= room && below <= lowest;
                let wanted = if seen { below } else { page * part };
                hold.aim = Aim::Below(wanted);
                wanted
            }
            Aim::Past(_) => below,
        };
        let wanted = more(wanted);
        Some(self.bring(reading, hold, below, wanted))
    }

    // Moves the page so that the line comes from one place to another.
    fn bring(&self, reading: bool, mut hold: Hold, below: f64, wanted: f64) -> Hold {
        let (view, pane) = self.page_view(reading);
        let bar = pane.vadjustment();
        // A note that is shorter than the one before can leave the page where its end was, although
        // the scroll bar is at the start. The page looks there again when the bar says so.
        let shown = f64::from(view.visible_rect().y() + view.top_margin());
        if (shown - bar.value()).abs() >= 2. {
            bar.emit_by_name::<()>("value-changed", &[]);
            hold.still = 0;
            return hold;
        }
        let last = (bar.upper() - bar.page_size()).max(bar.lower());
        let goal = bar.value() + below - wanted;
        if goal > last + 1. && hold.frames % 8 == 1 {
            // GTK does not know the height of the lines up to there yet. It measures those around
            // the line first when it is asked for a mark, and not all of a long note.
            let buffer = view.buffer();
            let at = buffer.iter_at_offset(hold.line.clamp(0, buffer.char_count()));
            let mark = buffer.create_mark(None, &at, true);
            let part = (wanted / bar.page_size().max(1.)).clamp(0., 1.);
            view.scroll_to_mark(&mark, 0., true, 0., part);
            buffer.delete_mark(&mark);
            hold.still = 0;
            return hold;
        }
        let goal = goal.clamp(bar.lower(), last);
        if (goal - bar.value()).abs() >= 1. {
            // This also ends the animation of GTK, which goes to where the line was before.
            bar.set_value(goal);
            hold.still = 0;
        } else {
            hold.still += 1;
        }
        hold
    }

    /// Brings a line of the editor below the pointer.
    pub fn hold_at(&self, line: i32, y: f64) {
        self.hold(false, line, Aim::Below((y - 14.).max(0.)));
    }

    /// Shows a place of the note in every view that is open.
    pub fn show_spot(&self, line: i32, aim: Aim) {
        self.scrolling.writes.set(false);
        if matches!(aim, Aim::Show(_)) {
            self.unfold(line);
        }
        let mode = self.mode.get();
        if mode != Mode::Read {
            self.hold(false, line, aim);
        }
        if mode.shows_reader() {
            self.hold(true, line, aim);
        }
    }
}
