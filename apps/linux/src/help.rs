//! The keyboard shortcuts, the manual, and what the program is made of.
use super::*;
use commands::{message, viewer};

const MANUAL: &str = "https://github.com/hckaye/sanukite/blob/main/docs/linux.md";
const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";

impl Ui {
    pub async fn show_shortcuts(&self) {
        let layout = gtk::Box::new(Vertical, 8);
        let filter = named(gtk::SearchEntry::new(), t("Search shortcuts"));
        filter.set_placeholder_text(Some(t("Search shortcuts")));
        layout.append(&filter);
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("shortcuts");
        speak_as(&list, t("Keyboard shortcuts"));
        let mut names = vec![];
        for (name, keys) in commands::shortcuts() {
            let row = gtk::Box::new(Horizontal, 12);
            let title = caption(&name);
            title.set_hexpand(true);
            title.set_wrap(true);
            row.append(&title);
            let shown = caption(&keys);
            shown.add_css_class("keys");
            row.append(&shown);
            list.append(&row);
            names.push(format!("{name} {keys}").to_lowercase());
        }
        let query = filter.clone();
        list.set_filter_func(move |row| {
            let query = query.text().trim().to_lowercase();
            names
                .get(row.index() as usize)
                .is_some_and(|name| query.split_whitespace().all(|word| name.contains(word)))
        });
        let shown = list.downgrade();
        filter.connect_search_changed(move |_| {
            if let Some(list) = shown.upgrade() {
                list.invalidate_filter();
            }
        });
        let area = scroll(&list);
        area.set_vexpand(true);
        layout.append(&area);
        let dialog = self.dialog(t("Keyboard shortcuts"), &layout);
        dialog.set_default_size(560, 620);
        commands::dismiss_filter(&dialog, &filter);
        dialog.add_button(t("Close"), gtk::ResponseType::Close);
        dialog.run_future().await;
        dialog.close();
    }

    pub fn open_manual(&self) {
        self.open_web(MANUAL);
    }

    pub async fn show_about(&self) -> Result<()> {
        let layout = gtk::Box::new(Vertical, 10);
        let title = caption("Sanukite");
        title.add_css_class("heading");
        layout.append(&title);
        layout.append(&message(&tr!("Version {0}", env!("CARGO_PKG_VERSION"))));
        layout.append(&message(t(
            "Notes stay on your devices as Markdown files. Sync and AI are used only when you set them up.",
        )));
        layout.append(&message(t("Licensed under the Apache License 2.0.")));
        let links = gtk::Box::new(Horizontal, 8);
        let manual = button(t("Manual"), MANUAL);
        let ui = self.clone();
        manual.connect_clicked(move |_| ui.dispatch("help"));
        let shortcuts = gtk::Button::with_label(t("Keyboard shortcuts"));
        let licences = gtk::Button::with_label(t("Licences of the parts"));
        links.append(&manual);
        links.append(&shortcuts);
        links.append(&licences);
        layout.append(&links);
        let dialog = self.dialog(t("About Sanukite"), &layout);
        dialog.add_button(t("Close"), gtk::ResponseType::Close);
        for (button, answer) in [
            (&shortcuts, gtk::ResponseType::Help),
            (&licences, gtk::ResponseType::Apply),
        ] {
            let dialog = dialog.downgrade();
            button.connect_clicked(move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.response(answer);
                }
            });
        }
        let answer = dialog.run_future().await;
        dialog.close();
        match answer {
            gtk::ResponseType::Help => self.show_shortcuts().await,
            gtk::ResponseType::Apply => {
                let text = gio::spawn_blocking(notices).await.ok().flatten();
                let text = text.unwrap_or_else(|| {
                    t("This build has no list. Packages of Sanukite contain it.").to_owned()
                });
                let body = viewer(t("Licences of the parts"), &text, false);
                let dialog = self.dialog(t("Licences of the parts"), &body);
                body.set_vexpand(true);
                dialog.set_default_size(760, 620);
                dialog.add_button(t("Close"), gtk::ResponseType::Close);
                dialog.run_future().await;
                dialog.close();
            }
            _ => (),
        }
        Ok(())
    }
}

/// The packages put the list beside the program or where the system keeps such files.
fn notices() -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    [
        folder.join(NOTICES),
        folder.join("../share/doc/sanukite").join(NOTICES),
        PathBuf::from("/usr/share/doc/sanukite").join(NOTICES),
    ]
    .iter()
    .find_map(|path| std::fs::read_to_string(path).ok())
}
