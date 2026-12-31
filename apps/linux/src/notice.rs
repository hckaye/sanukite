//! The line above the note that says what happened. News leaves by itself, a problem stays until
//! someone closes it or the next message comes.
use super::*;

pub(crate) struct Notice {
    pub area: gtk::Box,
    sign: gtk::DrawingArea,
    text: gtk::Label,
    close: gtk::Button,
    leaving: RefCell<Option<glib::SourceId>>,
}

impl Notice {
    pub fn new() -> Self {
        let area = gtk::Box::new(Horizontal, 8);
        area.add_css_class("notice");
        area.set_visible(false);
        let sign = icon(Icon::Info);
        let text = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let close = icon_button(Icon::Close, t("Close"));
        area.append(&sign);
        area.append(&text);
        area.append(&close);
        let shown = area.downgrade();
        close.connect_clicked(move |_| {
            if let Some(area) = shown.upgrade() {
                area.set_visible(false);
            }
        });
        Self {
            area,
            sign,
            text,
            close,
            leaving: Default::default(),
        }
    }

    fn show(&self, message: &str, problem: bool) {
        if let Some(timer) = self.leaving.take() {
            timer.remove();
        }
        self.text.set_text(message);
        self.text.set_tooltip_text(Some(message));
        self.area.set_visible(!message.is_empty());
        if message.is_empty() {
            return;
        }
        if problem {
            self.area.add_css_class("error");
        } else {
            self.area.remove_css_class("error");
        }
        show_icon(&self.sign, if problem { Icon::Warning } else { Icon::Info });
        announce(&self.text, message, problem);
    }
}

// GTK can hand a message to the screen reader from 4.14 on. The program also runs with older
// releases, so it asks for the function at run time.
fn announce(widget: &gtk::Label, message: &str, urgent: bool) {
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
        let widget: *mut gtk::ffi::GtkLabel = widget.to_glib_none().0;
        // The numbers of a medium and of a high priority.
        announce(
            widget.cast(),
            message.to_glib_none().0,
            if urgent { 2 } else { 1 },
        );
    }
}

impl Ui {
    /// Something failed or waits for a decision.
    pub fn report(&self, message: &str) {
        self.notice.show(message, true);
    }
    /// News that asks for nothing.
    pub fn inform(&self, message: &str) {
        self.notice.show(message, false);
        let ui = self.clone();
        let timer = glib::timeout_add_local(Duration::from_secs(6), move || {
            // It waits while someone is about to use its button.
            if ui.notice.close.has_focus()
                || ui
                    .notice
                    .area
                    .state_flags()
                    .contains(gtk::StateFlags::PRELIGHT)
            {
                return glib::ControlFlow::Continue;
            }
            ui.notice.leaving.take();
            ui.notice.area.set_visible(false);
            glib::ControlFlow::Break
        });
        self.notice.leaving.replace(Some(timer));
    }
}
