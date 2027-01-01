//! The line above the note that says what happened. News leaves by itself, a problem stays until
//! someone closes it or the next message comes.
use super::*;

/// What a message is shown with.
struct Bar {
    area: gtk::Box,
    text: gtk::Label,
    act: gtk::Button,
    does: RefCell<Option<Box<dyn Fn()>>>,
    close: gtk::Button,
}

/// A problem stands above the note. News lies over the lower edge of the page, so that the page
/// does not move when it comes and goes.
pub(crate) struct Notice {
    pub area: gtk::Box,
    pub news: gtk::Box,
    bars: [Bar; 2],
    leaving: RefCell<Option<glib::SourceId>>,
    /// The problem is a text that could not be saved. It is solved when the text is.
    pub unsaved: Cell<bool>,
    /// The news stays until the window is the one that is used.
    waits: Cell<bool>,
    /// The problem is that the folder of the vault is not there.
    lost: Cell<bool>,
    /// The problem is one of the sync, and why it failed when that was told last.
    sync: Cell<bool>,
    told: RefCell<Option<String>>,
}

/// What the core says about a note with a text that waits for a decision.
const WAITS: &str = "Check drafts or sync conflicts first.";

/// What the core says then.
pub(crate) const LOST: &str = "Vault not found.";

impl Bar {
    fn new(problem: bool) -> Self {
        let area = gtk::Box::new(Horizontal, 8);
        area.add_css_class("notice");
        if problem {
            area.add_css_class("error");
        } else {
            area.add_css_class("news");
            area.set_halign(gtk::Align::Center);
            area.set_valign(gtk::Align::End);
        }
        area.set_visible(false);
        let sign = icon(if problem { Icon::Warning } else { Icon::Info });
        let text = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        if !problem {
            text.set_max_width_chars(60);
        }
        let act = gtk::Button::new();
        act.add_css_class("act");
        act.set_valign(gtk::Align::Center);
        let close = icon_button(Icon::Close, t("Close"));
        close.set_valign(gtk::Align::Center);
        area.append(&sign);
        area.append(&text);
        area.append(&act);
        area.append(&close);
        Self {
            area,
            text,
            act,
            does: Default::default(),
            close,
        }
    }
}

impl Notice {
    pub fn new() -> Self {
        let bars = [Bar::new(true), Bar::new(false)];
        Self {
            waits: Cell::new(false),
            area: bars[0].area.clone(),
            news: bars[1].area.clone(),
            bars,
            leaving: Default::default(),
            unsaved: Default::default(),
            lost: Default::default(),
            sync: Default::default(),
            told: Default::default(),
        }
    }

    fn show(&self, message: &str, problem: bool, action: Option<(&str, Box<dyn Fn()>)>) {
        if let Some(timer) = self.leaving.take() {
            timer.remove();
        }
        self.unsaved.set(false);
        self.lost.set(false);
        self.sync.set(false);
        let [first, second] = &self.bars;
        let (bar, other) = if problem {
            (first, second)
        } else {
            (second, first)
        };
        other.area.set_visible(false);
        bar.act.set_visible(action.is_some());
        if let Some((label, _)) = &action {
            bar.act.set_label(label);
        }
        bar.does.replace(action.map(|(_, run)| run));
        bar.text.set_text(message);
        bar.text.set_tooltip_text(Some(message));
        bar.area.set_visible(!message.is_empty());
        if !message.is_empty() {
            announce(&bar.text, message, problem);
        }
    }

    pub fn hide(&self) {
        self.area.set_visible(false);
        self.news.set_visible(false);
    }
}

// GTK can hand a message to the screen reader from 4.14 on. The program also runs with older
// releases, so it asks for the function at run time.
pub(crate) fn announce(widget: &impl IsA<gtk::Widget>, message: &str, urgent: bool) {
    use glib::translate::ToGlibPtr;
    type Announce = unsafe extern "C" fn(
        *mut gtk::ffi::GtkAccessible,
        *const std::ffi::c_char,
        std::ffi::c_int,
    );
    unsafe {
        let found = libc::dlsym(libc::RTLD_DEFAULT, c"gtk_accessible_announce".as_ptr());
        if found.is_null() {
            return;
        }
        let announce: Announce = std::mem::transmute(found);
        let widget: *mut gtk::ffi::GtkWidget = widget.upcast_ref().to_glib_none().0;
        // The numbers of a medium and of a high priority.
        announce(
            widget.cast(),
            message.to_glib_none().0,
            if urgent { 2 } else { 1 },
        );
    }
}

impl Notice {
    /// The time of the news that is shown runs only while someone can see it.
    pub fn waits_for_return(&self) {
        self.waits.set(true);
    }
}

impl Ui {
    pub fn wire_notice(&self) {
        for (index, bar) in self.notice.bars.iter().enumerate() {
            let ui = self.clone();
            bar.act.connect_clicked(move |_| {
                let bar = &ui.notice.bars[index];
                ui.show_panel(&bar.area, false);
                let run = bar.does.take();
                if let Some(run) = run {
                    run();
                }
            });
            let ui = self.clone();
            bar.close
                .connect_clicked(move |_| ui.show_panel(&ui.notice.bars[index].area, false));
        }
    }
    /// Something failed or waits for a decision.
    pub fn report(&self, message: &str) {
        if message == t(WAITS) {
            self.lead_to_what_waits();
        }
        let waits = self.notice.lost.get();
        self.notice.show(message, true, None);
        if message == t(LOST) {
            self.keep_waiting(waits);
        }
    }
    /// The button leads to the drafts or to the conflicts, whatever there is.
    fn lead_to_what_waits(&self) {
        self.spawn(|ui| async move {
            let drafts = ui.call("drafts", json!({})).await?;
            let drafts = drafts.as_array().is_some_and(|found| !found.is_empty());
            let bar = &ui.notice.bars[0];
            if !bar.area.is_visible() || bar.text.text() != t(WAITS) {
                return Ok(());
            }
            if drafts {
                ui.report_with(t(WAITS), t("Review drafts"), |ui| ui.dispatch("recovery"));
            } else {
                ui.report_with(t(WAITS), t("Review conflicts"), |ui| {
                    ui.transition(|ui| async move { ui.conflicts(None).await });
                });
            }
            Ok(())
        });
    }
    /// A note that cannot be saved because the folder is away is saved once it is back.
    pub fn report_unsaved(&self, message: &str, error: &str, run: impl Fn(&Ui) + 'static) {
        let waits = self.notice.lost.get();
        self.report_with(message, t("Save as another note…"), run);
        if error == t(LOST) {
            self.keep_waiting(waits);
        }
        self.notice.unsaved.set(true);
    }
    fn keep_waiting(&self, waits: bool) {
        self.notice.lost.set(true);
        if !waits {
            self.await_vault();
        }
    }
    /// Takes the word away once the folder is back, as after a disk was connected again.
    fn await_vault(&self) {
        let (ui, root) = (self.clone(), self.root());
        glib::spawn_future_local(async move {
            while ui.notice.lost.get() && !ui.close.get() && ui.root() == root {
                glib::timeout_future(Duration::from_secs(2)).await;
                let folder = root.clone();
                let back = gio::spawn_blocking(move || folder.is_dir()).await;
                if back.is_ok_and(|back| back) && ui.notice.lost.take() {
                    ui.show_panel(&ui.notice.area, false);
                    ui.spawn(|ui| async move {
                        // What was written meanwhile goes into the file now.
                        if ui.dirty.get() && !ui.composing.get() {
                            ui.save_or_tell(false).await;
                        }
                        ui.refresh().await
                    });
                }
            }
        });
    }
    /// A problem, with the button that leads out of it.
    pub fn report_with(&self, message: &str, label: &str, run: impl Fn(&Ui) + 'static) {
        let ui = self.clone();
        self.notice
            .show(message, true, Some((label, Box::new(move || run(&ui)))));
    }
    /// News that asks for nothing.
    pub fn inform(&self, message: &str) {
        self.notice.show(message, false, None);
        self.leave_after(6);
    }
    /// The same about something that happened while the person may be in another program.
    pub fn inform_on_return(&self, message: &str) {
        self.inform(message);
        self.notice.waits_for_return();
    }
    /// News about something that can be taken back.
    pub fn inform_with(&self, message: &str, label: &str, run: impl Fn(&Ui) + 'static) {
        let ui = self.clone();
        self.notice
            .show(message, false, Some((label, Box::new(move || run(&ui)))));
        self.leave_after(12);
    }
    /// The sync did not work. By itself it tries again and again, so a reason is told once, and a
    /// connection that is lost for a while stands only in the line of the state.
    pub fn report_sync(&self, error: &anyhow::Error, asked: bool) {
        let reason = error.to_string();
        let known = self.notice.told.borrow().as_ref() == Some(&reason);
        if !asked && (known || sanukite::temporary(error)) {
            return;
        }
        self.report(&reason);
        self.notice.sync.set(true);
        self.notice.told.replace(Some(reason));
    }
    /// The sync works, or nothing is connected any more.
    pub fn forget_sync_problem(&self) {
        self.notice.told.take();
        if self.notice.sync.take() {
            self.show_panel(&self.notice.area, false);
        }
    }
    /// The text is saved now, so nothing says any longer that it is not.
    pub fn forget_problem(&self) {
        if self.notice.unsaved.take() {
            self.show_panel(&self.notice.area, false);
        }
    }
    fn leave_after(&self, seconds: u64) {
        let ui = self.clone();
        self.notice.waits.set(false);
        let left = std::cell::Cell::new(seconds);
        let timer = glib::timeout_add_local(Duration::from_secs(1), move || {
            if ui.notice.waits.get() && !ui.win.is_active() {
                return glib::ControlFlow::Continue;
            }
            left.set(left.get().saturating_sub(1));
            if left.get() > 0 {
                return glib::ControlFlow::Continue;
            }
            // It waits while someone is about to use its button.
            let bar = &ui.notice.bars[1];
            let pointed = bar.area.state_flags().contains(gtk::StateFlags::PRELIGHT);
            if bar.close.has_focus() || bar.act.has_focus() || pointed {
                return glib::ControlFlow::Continue;
            }
            ui.notice.leaving.take();
            bar.area.set_visible(false);
            glib::ControlFlow::Break
        });
        self.notice.leaving.replace(Some(timer));
    }
}
