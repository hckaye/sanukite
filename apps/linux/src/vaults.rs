//! The list of vaults behind the name at the top of the sidebar.
use super::*;

impl Ui {
    pub fn show_vaults(&self) {
        if self.busy.get() || self.composing.get() {
            return;
        }
        let popup = gtk::Popover::new();
        popup.set_has_arrow(false);
        popup.set_position(gtk::PositionType::Bottom);
        popup.set_parent(&self.vault_button);
        let content = gtk::Box::new(Vertical, 2);
        content.add_css_class("vaults");
        let current = self.root();
        for root in Session::known() {
            let line = gtk::Box::new(Horizontal, 2);
            let open = root == current;
            let name = root.file_name().unwrap_or(root.as_os_str());
            let name = name.to_string_lossy();
            let there = root.is_dir();
            let words = gtk::Box::new(Vertical, 0);
            words.set_hexpand(true);
            words.append(&caption(&name));
            let place = root.parent().unwrap_or(&root).display().to_string();
            let place = caption(&if there {
                place
            } else {
                tr!("Not found: {0}", place)
            });
            place.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            place.set_max_width_chars(34);
            place.add_css_class("detail");
            words.append(&place);
            let row = gtk::Box::new(Horizontal, 8);
            let sign = icon(Icon::Check);
            sign.set_opacity(if open { 1.0 } else { 0.0 });
            row.append(&sign);
            row.append(&words);
            let choose = button("", &root.display().to_string());
            choose.set_child(Some(&row));
            choose.set_hexpand(true);
            choose.set_sensitive(there);
            speak_as(
                &choose,
                &if open {
                    tr!("{0}, open now", name)
                } else {
                    name.to_string()
                },
            );
            let (ui, popped, path) = (self.clone(), popup.downgrade(), root.clone());
            choose.connect_clicked(move |_| {
                if let Some(popup) = popped.upgrade() {
                    popup.popdown();
                }
                if path != ui.root() {
                    let path = path.clone();
                    ui.transition(move |ui| async move { ui.open_root(path, false).await });
                }
            });
            line.append(&choose);
            if !open {
                let remove = icon_button(Icon::Close, t("Remove from this list. The files stay."));
                speak_as(&remove, &tr!("Remove {0} from the list", name));
                let (ui, shown, path) = (self.clone(), line.downgrade(), root.clone());
                remove.connect_clicked(move |_| {
                    if let Err(error) = Session::hide(&path) {
                        ui.report(&error.to_string());
                    } else if let Some(line) = shown.upgrade() {
                        line.set_visible(false);
                    }
                });
                line.append(&remove);
            }
            content.append(&line);
        }
        content.append(&gtk::Separator::new(Horizontal));
        for (label, name) in [
            (t("Open folder…"), "open-folder"),
            (t("New vault…"), "new-vault"),
        ] {
            let command = button(label, label);
            command.set_has_tooltip(false);
            if let Some(label) = command.child().and_downcast::<gtk::Label>() {
                label.set_xalign(0.0);
            }
            let (ui, popped) = (self.clone(), popup.downgrade());
            command.connect_clicked(move |_| {
                if let Some(popup) = popped.upgrade() {
                    popup.popdown();
                }
                ui.dispatch(name);
            });
            content.append(&command);
        }
        let area = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(460)
            .build();
        popup.set_child(Some(&area));
        popup.connect_closed(|popup| {
            let popup = popup.clone();
            glib::idle_add_local_once(move || popup.unparent());
        });
        popup.popup();
    }

    pub async fn new_vault(&self) -> Result<()> {
        let layout = gtk::Box::new(Vertical, 8);
        let name = gtk::Entry::builder().activates_default(true).build();
        settings::row(&layout, t("Name"), &name);
        let place = Rc::new(RefCell::new(
            self.root()
                .parent()
                .map_or_else(glib::home_dir, Path::to_path_buf),
        ));
        let folder = gtk::Button::new();
        let shown = caption(&place.borrow().display().to_string());
        shown.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        shown.set_max_width_chars(34);
        folder.set_child(Some(&shown));
        settings::row(&layout, t("Location"), &folder);
        let (ui, chosen) = (self.clone(), place.clone());
        folder.connect_clicked(move |_| {
            let (chosen, shown) = (chosen.clone(), shown.clone());
            ui.spawn(|ui| async move {
                if let Some(path) = ui.choose(true).await {
                    shown.set_text(&path.display().to_string());
                    chosen.replace(path);
                }
                Ok(())
            });
        });
        let dialog = self.dialog(t("New vault"), &layout);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        let create = dialog.add_button(t("Create"), gtk::ResponseType::Accept);
        create.add_css_class("suggested-action");
        create.set_sensitive(false);
        dialog.set_default_response(gtk::ResponseType::Accept);
        name.connect_changed(move |name| {
            let text = name.text();
            let text = text.trim();
            create.set_sensitive(!matches!(text, "" | "." | "..") && !text.contains('/'));
        });
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&name));
        let answer = dialog.run_future().await;
        dialog.close();
        if answer != gtk::ResponseType::Accept {
            return Ok(());
        }
        let path = place.borrow().join(name.text().trim());
        ensure!(
            !path.exists(),
            tr!(
                "{0} already exists. Open it as a folder instead.",
                path.display()
            )
        );
        std::fs::create_dir(&path)?;
        self.open_root(path, false).await
    }
}
