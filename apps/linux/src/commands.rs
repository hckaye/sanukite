use super::*;
use base64::Engine;

const COMMANDS: &[(&str, &str, &str)] = &[
    ("new", "New note", "<Ctrl>n"),
    ("new-folder", "New folder", "<Ctrl><Shift>n"),
    ("daily-note", "Open today's note", ""),
    ("bookmarks", "Bookmarks", ""),
    ("bookmark", "Add bookmark", ""),
    ("template", "Insert template…", ""),
    ("properties", "Properties", "<Ctrl>semicolon"),
    ("next-tab", "Next tab", "<Ctrl>Tab"),
    ("previous-tab", "Previous tab", "<Ctrl><Shift>Tab"),
    ("search", "Search", "<Ctrl>o"),
    ("search-selection", "Search vault", "<Ctrl><Shift>f"),
    ("tags", "Tags", ""),
    ("graph", "Graph view", ""),
    ("mentions", "Unlinked mentions", ""),
    ("find", "Find in note", "<Ctrl>f"),
    ("replace", "Find and replace", "<Ctrl>h"),
    ("find-next", "Next match", "F3"),
    ("find-previous", "Previous match", "<Shift>F3"),
    ("bold", "Bold", "<Ctrl>b"),
    ("italic", "Italic", "<Ctrl>i"),
    ("strike", "Strikethrough", "<Ctrl><Shift>x"),
    ("inline-code", "Inline code", ""),
    ("save", "Save", "<Ctrl>s"),
    ("close-tab", "Close tab", "<Ctrl>w"),
    ("reopen-tab", "Reopen closed tab", "<Ctrl><Shift>t"),
    ("vault", "Open folder", "<Ctrl><Shift>o"),
    ("export-pdf", "Export as PDF…", ""),
    ("export-vault", "Export vault…", ""),
    ("rename", "Rename or move a note", "F2"),
    ("delete", "Delete", ""),
    ("attach", "Attach file", ""),
    ("apps", "Open HTML app or source", ""),
    ("link", "Insert link", "<Ctrl>k"),
    ("task", "Insert task", ""),
    ("toggle-task", "Toggle task   Ctrl+Enter", ""),
    ("back", "Back", "<Alt>Left"),
    ("forward", "Forward", "<Alt>Right"),
    ("focus", "Focus mode", "F11"),
    ("mode", "Toggle reading view", "<Ctrl>e"),
    ("source", "Edit source", ""),
    ("live", "Live preview", ""),
    ("split", "Split preview", "<Ctrl><Shift>e"),
    ("read", "Reading view", ""),
    ("rail", "Sidebar", "<Ctrl><Shift>b"),
    ("details", "Outline", ""),
    ("refresh", "Refresh index", "F5"),
    ("recovery", "Drafts and history", ""),
    ("missing", "Restore deleted or moved notes", ""),
    ("sync", "Sync and conflicts", ""),
    ("agent", "AI assistant", "<Ctrl>grave"),
    ("changes", "Review changes", ""),
    ("undo", "Undo approval", ""),
    ("list", "Convert Japanese bullets to Markdown", ""),
    ("task-list", "List incomplete tasks", ""),
    ("extensions", "JavaScript extensions", ""),
    ("settings", "Settings", "<Ctrl>comma"),
    ("commands", "Commands", "<Ctrl>p"),
];

/// The keys of a command as the rest of the window writes them: Ctrl+Shift+O for
/// `<Ctrl><Shift>o` and Alt+← for `<Alt>Left`, which are the forms GTK takes them in.
fn key_label(keys: &str) -> String {
    let Some(end) = keys.rfind('>') else {
        return keys.to_owned();
    };
    let (modifiers, key) = keys.split_at(end + 1);
    let key = match key {
        "grave" => "`".to_owned(),
        "comma" => ",".to_owned(),
        "semicolon" => ";".to_owned(),
        "Left" => "←".to_owned(),
        "Right" => "→".to_owned(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => key.to_owned(),
    };
    format!("{}{key}", modifiers.replace('<', "").replace('>', "+"))
}

impl Ui {
    pub fn install_commands(&self, app: &gtk::Application) {
        // GTK otherwise uses Ctrl+Tab to move focus between groups of controls.
        let tabs = gtk::EventControllerKey::new();
        tabs.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        tabs.connect_key_pressed(move |_, key, _, modifiers| {
            let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
            if matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab)
                && modifiers - gdk::ModifierType::SHIFT_MASK == gdk::ModifierType::CONTROL_MASK
            {
                ui.dispatch(if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                    "previous-tab"
                } else {
                    "next-tab"
                });
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.win.add_controller(tabs);
        for &(name, _, keys) in COMMANDS {
            if keys.is_empty()
                && Mode::for_action(name).is_none()
                && !matches!(
                    name,
                    "inline-code" | "daily-note" | "bookmarks" | "template"
                )
            {
                continue;
            }
            let action = gio::SimpleAction::new(name, None);
            let ui = self.clone();
            action.connect_activate(move |_, _| ui.dispatch(name));
            self.win.add_action(&action);
            if !keys.is_empty() {
                app.set_accels_for_action(&format!("win.{name}"), &[keys]);
            }
        }
    }
    pub fn dispatch(&self, name: &'static str) {
        if self.composing.get() {
            return;
        }
        match name {
            // A save does not change the active page. Keep the user's focus
            // if they open Search before the asynchronous write finishes.
            "save" => {
                if !self.busy.get() {
                    self.spawn(|ui| async move {
                        ui.save().await?;
                        ui.remember()
                    });
                }
            }
            "search" => self.show_search(None),
            "search-selection" => self.search_selection(),
            "tags" => self.spawn(|ui| async move { ui.browse_tags().await }),
            "mentions" if self.page.borrow().version.is_empty() => {
                self.report(t("Save the note first."))
            }
            "mentions" => {
                self.summary.set_visible(true);
                if self.mentions.expander.is_expanded() {
                    self.refresh_mentions();
                } else {
                    self.mentions.expander.set_expanded(true);
                }
                self.mentions.expander.grab_focus();
            }
            "properties" => self.properties(),
            "link" if self.text.has_selection() => self.toggle_format("[["),
            "link" => self.insert("[["),
            "find" | "replace" => self.show_find(name == "replace"),
            "find-next" | "find-previous" => self.find_next(name == "find-next"),
            "bold" => self.toggle_format("**"),
            "italic" => self.toggle_format("*"),
            "strike" => self.toggle_format("~~"),
            "inline-code" => self.toggle_format("`"),
            "task" => self.insert("- [ ] "),
            "toggle-task" => self.activate_line(false),
            "mode" | "source" | "live" | "split" | "read" if !self.busy.get() => {
                let next = Mode::for_action(name).unwrap_or_else(|| {
                    if self.mode.get() == Mode::Read {
                        self.edit_mode.get()
                    } else {
                        Mode::Read
                    }
                });
                self.set_mode(next);
                self.focus_document();
            }
            "rail" => self.rail.set_visible(!self.rail.is_visible()),
            "details" => self.summary.set_visible(!self.summary.is_visible()),
            "focus" => {
                if let Some((a, b, c)) = self.focus_layout.take() {
                    self.rail.set_visible(a);
                    self.summary.set_visible(b);
                    self.chat.set_visible(c);
                } else {
                    self.focus_layout.set(Some((
                        self.rail.is_visible(),
                        self.summary.is_visible(),
                        self.chat.is_visible(),
                    )));
                    self.rail.set_visible(false);
                    self.summary.set_visible(false);
                    self.chat.set_visible(false);
                }
            }
            "stop" => self.spawn(|ui| async move { ui.stop_agent().await }),
            "reset" => self.spawn(|ui| async move {
                ui.stop_agent().await?;
                ui.reset_chat();
                Ok(())
            }),
            "agent" => self.spawn(|ui| async move { ui.toggle_agent().await }),
            "apps" => self.spawn(|ui| async move { ui.choose_sheet().await }),
            "sync" => self.spawn(|ui| async move { ui.sync_menu().await }),
            "settings" if !self.busy.get() => {
                self.spawn(|ui| async move { ui.preferences_dialog().await })
            }
            // Opening the queue should not commit an unrelated, unfinished edit.
            "changes" | "undo" => self.lock_editor(false, move |ui| async move {
                ui.review_changes(name == "undo", None).await
            }),
            "recovery" if self.dirty.get() && !self.busy.get() => self.spawn(|ui| async move {
                let copy = ui.contents();
                let page = ui.page.borrow().clone();
                if !ui
                    .confirm(
                        t("Unsaved note"),
                        t("Save changes as a separate note?"),
                        t("Save as"),
                    )
                    .await
                {
                    return Ok(());
                }
                let saved = ui
                    .call(
                        "saveNew",
                        json!({"path":Page::blank().path,"finished":true,"text":copy}),
                    )
                    .await?;
                // The text is a note now. A draft of it would hold back the sync of the old note.
                let drafts = ui.call("drafts", json!({})).await?;
                for draft in drafts.as_array().into_iter().flatten() {
                    if draft["path"] == page.path
                        && draft["version"] == page.version
                        && draft["text"] == copy
                    {
                        ui.call("discard", json!({"id":draft["id"]})).await?;
                    }
                }
                if ui.contents() == copy && !ui.composing.get() {
                    ui.load(serde_json::from_value(saved)?, 0);
                }
                ui.refresh().await
            }),
            "commands" => self.spawn(|ui| async move {
                if let Some(i) = ui
                    .pick(
                        t("Commands"),
                        COMMANDS
                            .iter()
                            .map(|&(id, name, key)| {
                                let title = if id == "bookmark" {
                                    ui.bookmark_label(&ui.page.borrow().path)
                                } else {
                                    t(name)
                                };
                                format!("{title}    {}", key_label(key))
                            })
                            .collect(),
                    )
                    .await
                {
                    ui.dispatch(COMMANDS[i].0)
                }
                Ok(())
            }),
            _ => self.transition(move |ui| async move { ui.command(name).await }),
        }
    }
    pub fn transition<F>(&self, action: impl FnOnce(Ui) -> F + 'static)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        self.lock_editor(true, action);
    }
    pub(crate) fn lock_editor<F>(&self, save_first: bool, action: impl FnOnce(Ui) -> F + 'static)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        if self.composing.get() || self.busy.replace(true) {
            return;
        }
        self.edit.set_editable(false);
        self.spawn(move |ui| async move {
            let result = async {
                if save_first && !ui.page.borrow().path.is_empty() {
                    ui.save().await?;
                    ui.remember()?
                }
                action(ui.clone()).await
            }
            .await;
            ui.busy.set(false);
            ui.set_editable(ui.mode.get() != Mode::Read);
            if !ui.close.get() {
                ui.focus_document();
            }
            result
        });
    }
    pub fn go(&self, path: String, query: String) {
        // HTML apps and their sources open beside the notes, in a window of their own.
        if apps::is_source(&path) {
            self.open_sheet(path);
            return;
        }
        self.transition(move |ui| async move { ui.navigate(&path, &query, None).await });
    }
    pub async fn follow(&self, target: String) -> Result<()> {
        let origin = self.generation.get();
        let paths: Vec<String> = if target.starts_with('#') {
            vec![self.page.borrow().path.clone()]
        } else {
            serde_json::from_value(self.call("resolve", json!({"target":target})).await?)?
        };
        if self.generation.get() != origin {
            return Ok(());
        }
        let path = match paths.len() {
            // A link to a PDF, audio, video or image file opens in the OS viewer.
            0 if !matches!(kind_of(&target).as_str(), "" | "md") => {
                if self.follow_source(&target).await? {
                    return Ok(());
                }
                return self
                    .open_attachment(target)
                    .await
                    .context(t("Cannot open link."));
            }
            0 => {
                let proposal = self.call("newLinkPath", json!({"target":target})).await?;
                let Some(path) = proposal["path"].as_str() else {
                    bail!(t("Note not found."));
                };
                if self.generation.get() == origin
                    && !self.busy.get()
                    && self.confirm(t("Create note?"), path, t("Create")).await
                    && self.generation.get() == origin
                {
                    let path = path.to_owned();
                    self.transition(move |ui| async move { ui.create_note(&path).await });
                }
                return Ok(());
            }
            1 => Some(0),
            _ => self.pick(t("Link target"), paths.clone()).await,
        };
        if let Some(i) = path
            && self.generation.get() == origin
        {
            self.transition(move |ui| async move {
                let heading = target
                    .split_once('#')
                    .map(|(_, h)| h)
                    .filter(|h| !h.is_empty());
                ui.navigate(&paths[i], "", heading).await
            });
        }
        Ok(())
    }

    pub(crate) fn dialog(&self, title: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Dialog {
        self.dialog_in(&self.win, title, widget)
    }
    pub(crate) fn dialog_in(
        &self,
        parent: &impl IsA<gtk::Window>,
        title: &str,
        widget: &impl IsA<gtk::Widget>,
    ) -> gtk::Dialog {
        let dialog = gtk::Dialog::builder()
            .title(title)
            .transient_for(parent)
            .modal(true)
            .default_width(510)
            .build();
        let body = dialog.content_area();
        body.set_spacing(12);
        body.set_margin_top(16);
        body.set_margin_bottom(16);
        body.set_margin_start(20);
        body.set_margin_end(20);
        body.append(widget);
        dialog
    }
    pub async fn ask(
        &self,
        title: &str,
        widget: &impl IsA<gtk::Widget>,
        ok: &str,
        other: &str,
    ) -> gtk::ResponseType {
        self.ask_in(&self.win, title, widget, ok, other).await
    }
    pub async fn ask_in(
        &self,
        parent: &impl IsA<gtk::Window>,
        title: &str,
        widget: &impl IsA<gtk::Widget>,
        ok: &str,
        other: &str,
    ) -> gtk::ResponseType {
        let dialog = self.dialog_in(parent, title, widget);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        if !other.is_empty() {
            dialog.add_button(other, gtk::ResponseType::No);
        }
        dialog.add_button(ok, gtk::ResponseType::Accept);
        let result = dialog.run_future().await;
        dialog.close();
        result
    }
    // A text to read and to accept. GTK 4.14 starts a dialog on its first text and GTK 4.8 on
    // its first button. The keyboard starts on the button that changes nothing under both.
    pub async fn agree_in(
        &self,
        parent: &impl IsA<gtk::Window>,
        title: &str,
        text: &str,
        ok: &str,
    ) -> bool {
        let body = scroll(&message(text));
        body.set_height_request(300);
        let dialog = self.dialog_in(parent, title, &body);
        let cancel = dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog.add_button(ok, gtk::ResponseType::Accept);
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&cancel));
        let result = dialog.run_future().await;
        dialog.close();
        result == gtk::ResponseType::Accept
    }
    pub async fn confirm(&self, title: &str, body: &str, ok: &str) -> bool {
        self.ask(title, &message(body), ok, "").await == gtk::ResponseType::Accept
    }
    pub async fn pick(&self, title: &str, options: Vec<String>) -> Option<usize> {
        self.pick_in(&self.win, title, options).await
    }
    pub async fn pick_in(
        &self,
        parent: &impl IsA<gtk::Window>,
        title: &str,
        options: Vec<String>,
    ) -> Option<usize> {
        if options.is_empty() {
            self.report(t("No matching items."));
            return None;
        }
        let dialog = gtk::Dialog::builder()
            .title(title)
            .transient_for(parent)
            .modal(true)
            .default_width(530)
            .default_height(360)
            .build();
        dialog.add_button(t("Close"), gtk::ResponseType::Cancel);
        let body = dialog.content_area();
        let query = named(gtk::SearchEntry::new(), &tr!("Search {0}", title));
        body.append(&query);
        let menu = named(gtk::ListBox::new(), title);
        for entry in &options {
            let label = caption(entry);
            label.set_margin_start(18);
            label.set_margin_top(7);
            label.set_margin_bottom(7);
            label.set_tooltip_text(Some(entry));
            menu.append(&label);
            // The keyboard is on the row around the label.
            if let Some(row) = label.parent() {
                speak_as(&row, entry);
            }
        }
        let filter = query.clone();
        let commands = title == t("Commands");
        menu.set_filter_func(move |row| {
            let index = row.index() as usize;
            let needle = filter.text().to_lowercase();
            options[index].to_lowercase().contains(&needle)
                || commands
                    && COMMANDS.get(index).is_some_and(|(id, title, _)| {
                        title.to_lowercase().contains(&needle)
                            || id.replace('-', "").contains(&needle)
                    })
        });
        let search = menu.downgrade();
        query.connect_search_changed(move |_| {
            if let Some(list) = search.upgrade() {
                list.invalidate_filter();
            }
        });
        let answer = Rc::new(Cell::new(None));
        let value = answer.clone();
        let target = dialog.downgrade();
        menu.connect_row_activated(move |_, row| {
            value.set(Some(row.index() as usize));
            if let Some(d) = target.upgrade() {
                d.response(gtk::ResponseType::Accept);
            }
        });
        dismiss_filter(&dialog, &query);
        let list = menu.downgrade();
        query.connect_activate(move |_| {
            if let Some(list) = list.upgrade()
                && let Some(row) = list.first_child().and_downcast::<gtk::ListBoxRow>()
            {
                let mut next = Some(row);
                while let Some(r) = next {
                    if r.is_child_visible() {
                        r.activate();
                        break;
                    };
                    next = r.next_sibling().and_downcast();
                }
            }
        });
        body.append(&scroll(&menu));
        dialog.run_future().await;
        dialog.close();
        answer.get()
    }
    async fn choose(&self, folder: bool) -> Option<PathBuf> {
        self.choose_path(folder, t("Open"), t("Open")).await
    }
    async fn choose_path(&self, folder: bool, title: &str, accept: &str) -> Option<PathBuf> {
        let dlg = gtk::FileChooserNative::new(
            Some(title),
            Some(&self.win),
            if folder {
                gtk::FileChooserAction::SelectFolder
            } else {
                gtk::FileChooserAction::Open
            },
            Some(accept),
            Some(t("Cancel")),
        );
        if dlg.run_future().await == gtk::ResponseType::Accept {
            dlg.file()?.path()
        } else {
            None
        }
    }

    fn show_exporting(&self) {
        clear(&self.export_status);
        self.export_status.set_visible(true);
        let spinner = gtk::Spinner::new();
        spinner.start();
        self.export_status.append(&spinner);
        self.export_status.append(&caption(t("Exporting…")));
    }
    /// Says what was written. A click opens it.
    fn show_exported(&self, summary: &str, file: PathBuf) {
        clear(&self.export_status);
        // Children of a hidden box would not make the bar wider.
        self.export_status.set_visible(true);
        let show = button("", summary);
        let label = caption(summary);
        label.set_max_width_chars(40);
        // An ellipsized label gives way to nothing, so a short one stays whole.
        let long = summary.chars().count() > 40;
        label.set_width_chars(if long { 40 } else { -1 });
        label.set_ellipsize(if long {
            gtk::pango::EllipsizeMode::Middle
        } else {
            gtk::pango::EllipsizeMode::None
        });
        show.set_child(Some(&label));
        let view = self.clone();
        show.connect_clicked(move |_| view.show_folder(&file));
        let close = button("×", t("Close"));
        let status = self.export_status.downgrade();
        close.connect_clicked(move |_| {
            if let Some(status) = status.upgrade() {
                status.set_visible(false);
                clear(&status);
            }
        });
        self.export_status.append(&show);
        self.export_status.append(&close);
    }

    /// Writes the note as a PDF. Without a path it is the open one, with its unsaved text.
    pub(crate) async fn export_pdf(&self, path: Option<String>) -> Result<()> {
        ensure!(!self.exporting.get(), t("Export in progress."));
        let open = self.page.borrow().path.clone();
        let path = path.unwrap_or_else(|| open.clone());
        let mut request = json!({"path": path});
        if path == open {
            request["text"] = json!(self.contents());
        }
        if gtk::PaperSize::new(None).name() == "na_letter" {
            request["paper"] = json!("letter");
        }
        // The names that stand for a font of the system are no fonts to look for.
        let (body, code) = self.preferences.borrow().families();
        if body != "Sans" {
            request["font"] = json!(body);
        }
        if code != "Monospace" {
            request["codeFont"] = json!(code);
        }
        self.exporting.set(true);
        self.show_exporting();
        let made = self.make_pdf(request).await;
        self.exporting.set(false);
        self.export_status.set_visible(false);
        clear(&self.export_status);
        let (pdf, reply) = made?;
        let chooser = gtk::FileChooserNative::new(
            Some(t("Export as PDF…")),
            Some(&self.win),
            gtk::FileChooserAction::Save,
            Some(t("Export")),
            Some(t("Cancel")),
        );
        chooser.set_current_name(reply["name"].as_str().unwrap_or("note.pdf"));
        if chooser.run_future().await != gtk::ResponseType::Accept {
            return Ok(());
        }
        let file = chooser
            .file()
            .and_then(|file| file.path())
            .context(t("Invalid path."))?;
        let target = file.clone();
        gio::spawn_blocking(move || std::fs::write(target, pdf))
            .await
            .map_err(|_| anyhow::anyhow!(t("Core process stopped.")))??;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.show_exported(&tr!("Exported to {0}", name), file.clone());
        let missing: Vec<_> = reply["missing"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !missing.is_empty() {
            self.report(&tr!("Not in the PDF: {0}", missing.join(", ")));
        } else if reply["unknown"].as_str().is_some_and(|c| !c.is_empty()) {
            self.report(t("No font on this device has some of the characters."));
        }
        Ok(())
    }
    async fn make_pdf(&self, mut request: Value) -> Result<(Vec<u8>, Value)> {
        let engine = base64::engine::general_purpose::STANDARD;
        let mut reply = self.call("exportPdf", request.clone()).await?;
        // The core knows the usual formats. GTK reads the others with the loaders of the system.
        let mut pictures = vec![];
        let missing = reply["missing"].as_array().cloned().unwrap_or_default();
        for target in missing {
            let Ok(data) = self.call("image", json!({"path": target})).await else {
                continue;
            };
            let png = gio::spawn_blocking(move || crate::presentation::png(data)).await;
            if let Ok(Some(png)) = png {
                pictures.push(json!({"target": target, "base64": engine.encode(png)}));
            }
        }
        if !pictures.is_empty() {
            request["pictures"] = json!(pictures);
            reply = self.call("exportPdf", request).await?;
        }
        let pdf = engine.decode(reply["pdf"].as_str().unwrap_or_default())?;
        Ok((pdf, reply))
    }

    async fn export_vault(&self) -> Result<()> {
        ensure!(!self.exporting.get(), t("Export in progress."));
        let Some(directory) = self
            .choose_path(true, t("Export vault…"), t("Export"))
            .await
        else {
            return Ok(());
        };
        let args = json!({"directory": directory.to_str().context(t("Invalid path."))?});
        if !self.save_sources_for_export().await? {
            return Ok(());
        }
        let root = self.root();
        self.exporting.set(true);
        self.show_exporting();
        // The chooser and saves use the editor gate. The copy runs after it is released.
        self.spawn(move |ui| async move {
            let reply = Self::call_at(&root, "exportVault", args).await;
            ui.exporting.set(false);
            ui.export_status.set_visible(false);
            clear(&ui.export_status);
            let result = reply?;
            let folder = directory.join(result["folder"].as_str().context(t("Invalid path."))?);
            let summary = tr!(
                "Exported {0} files to {1}",
                result["files"],
                folder.display()
            );
            ui.show_exported(&summary, folder);
            Ok(())
        });
        Ok(())
    }

    async fn command(&self, name: &str) -> Result<()> {
        let path = self.page.borrow().path.clone();
        match name {
            "graph" => self.show_graph().await?,
            "new" => {
                self.set_mode(self.edit_mode.get());
                self.load(Page::blank(), 0);
            }
            "daily-note" => {
                let now = glib::DateTime::now_local()?;
                let note = self
                    .call(
                        "dailyNote",
                        json!({
                            "date":now.format("%Y-%m-%d")?.as_str(),
                            "time":now.format("%H:%M")?.as_str()
                        }),
                    )
                    .await?;
                let page: Page = serde_json::from_value(note)?;
                let reveal = page.path.clone();
                self.open_saved(page);
                if !self.filenames.borrow().contains(&reveal) {
                    self.reload_entries(Some(reveal));
                }
            }
            "bookmark" => self.toggle_bookmark(&path).await?,
            "bookmarks" => {
                let paths: Vec<String> =
                    serde_json::from_value(self.call("bookmarks", json!({})).await?)?;
                if paths.is_empty() {
                    self.report(t("No bookmarks."));
                } else if let Some(index) = self.pick(t("Bookmarks"), paths.clone()).await {
                    self.navigate(&paths[index], "", None).await?;
                }
            }
            "template" => {
                ensure!(
                    self.mode.get() != Mode::Read,
                    t("Switch to edit mode to insert a template.")
                );
                let templates: Vec<String> =
                    serde_json::from_value(self.call("templateList", json!({})).await?)?;
                if templates.is_empty() {
                    self.report(t("No templates."));
                } else if let Some(index) = self.pick(t("Insert template"), templates.clone()).await
                {
                    let now = glib::DateTime::now_local()?;
                    let title = Path::new(&path)
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy();
                    let template = self
                        .call(
                            "templateText",
                            json!({
                                "path":templates[index],"title":title,
                                "date":now.format("%Y-%m-%d")?.as_str(),
                                "time":now.format("%H:%M")?.as_str()
                            }),
                        )
                        .await?;
                    let text = template["text"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .context(t("Template is empty."))?;
                    self.replace_selection(text);
                }
            }
            "close" => {
                ensure!(!self.exporting.get(), t("Export in progress."));
                ensure!(
                    self.close_sheets().await,
                    t("A source file has unsaved changes.")
                );
                self.stop_agent().await?;
                self.flush_options()?;
                self.close.set(true);
                self.win.close();
            }
            "export-pdf" => self.export_pdf(None).await?,
            "export-vault" => self.export_vault().await?,
            "vault" | "synced-folder" => {
                if let Some(path) = self.choose(true).await {
                    self.open_root(path, name == "synced-folder").await?;
                }
            }
            "back" | "forward" => self.go_history(name == "forward").await?,
            "refresh" => self.refresh().await?,
            "new-folder" => self.edit_entry(name, "", true, None).await?,
            "rename" | "delete" => self.edit_entry(name, &path, false, None).await?,
            "close-tab" => self.close_tab(&path, true).await?,
            "reopen-tab" => self.reopen_tab().await?,
            "next-tab" | "previous-tab" => self.switch_tab(name == "next-tab").await?,
            "attach" if self.mode.get() == Mode::Read => {
                self.report(t("Switch to edit mode to attach a file."))
            }
            "attach" => {
                if let Some(file) = self.choose(false).await {
                    let filename = file
                        .file_name()
                        .context(t("Missing file name."))?
                        .to_string_lossy()
                        .to_string();
                    let body = gio::spawn_blocking(move || -> Result<String> {
                        ensure!(
                            file.metadata()?.len() <= 50 * 1024 * 1024,
                            t("Files must be 50 MiB or smaller.")
                        );
                        Ok(base64::engine::general_purpose::STANDARD.encode(std::fs::read(file)?))
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!(t("Could not read the attachment.")))??;
                    let dest = self.config.borrow().attachment_path(&path, &filename);
                    self.call("attach", json!({"path":dest,"base64":body}))
                        .await?;
                    self.replace_selection(&format!("![[{dest}]]"));
                }
            }
            "recovery" => self.recovery().await?,
            "missing" => {
                let paths: Vec<String> =
                    serde_json::from_value(self.call("missingNotes", json!({})).await?)?;
                if let Some(i) = self
                    .pick(t("Restore deleted or moved notes"), paths.clone())
                    .await
                {
                    let path = &paths[i];
                    let preview = self.call("missingNote", json!({"path":path})).await?;
                    let body = gtk::Box::new(Vertical, 10);
                    body.append(&viewer(
                        t("Local copy"),
                        preview["text"].as_str().unwrap(),
                        false,
                    ));
                    let erase = gtk::Button::with_label(t("Erase for good…"));
                    erase.add_css_class("destructive-action");
                    erase.set_halign(gtk::Align::End);
                    let erasing = Rc::new(Cell::new(false));
                    erase.connect_clicked({
                        let erasing = erasing.clone();
                        move |button| {
                            erasing.set(true);
                            if let Some(window) = button.root().and_downcast::<gtk::Window>() {
                                window.close();
                            }
                        }
                    });
                    body.append(&erase);
                    let answer = self
                        .ask(path, &body, t("Restore in place"), t("Save as new note"))
                        .await;
                    if erasing.get() {
                        return self.erase_missing(path, &preview["version"]).await;
                    }
                    let saved = match answer {
                        gtk::ResponseType::Accept => self.call("restoreMissing",
                            json!({"path":path,"version":preview["version"]})).await?,
                        gtk::ResponseType::No => self.call("saveNew",
                            json!({"path":Page::blank().path,"finished":true,"text":preview["text"]})).await?,
                        _ => return Ok(()),
                    };
                    self.load(serde_json::from_value(saved)?, 0);
                    self.spawn(|ui| async move { ui.refresh().await });
                    self.spawn(|ui| async move { ui.synchronize().await });
                }
            }
            "list" => self.selection_command("markdownList", None, None).await?,
            "task-list" => self.selection_command("taskList", None, None).await?,
            "extensions" => self.extensions().await?,
            _ => (),
        }
        if !self.close.get() {
            self.remember()?;
        }
        Ok(())
    }

    async fn erase_missing(&self, path: &str, version: &Value) -> Result<()> {
        let notice = self.call("eraseWarning", json!({"path":path})).await?;
        if !self
            .confirm(
                t("Erase for good?"),
                notice["warning"].as_str().unwrap_or_default(),
                t("Erase"),
            )
            .await
        {
            return Ok(());
        }
        let result = self
            .call("eraseMissing", json!({"path":path,"version":version}))
            .await?;
        self.report(
            result["note"]
                .as_str()
                .unwrap_or(t("Erased from this device.")),
        );
        Ok(())
    }

    pub async fn recovery(&self) -> Result<()> {
        let page = self.page.borrow().clone();
        let drafts = self.call("drafts", json!({})).await?;
        let drafts = drafts.as_array().unwrap();
        let mut before = None;
        let (kind, value) = loop {
            let (mut options, more) = self.earlier(&page.path, before.as_ref()).await?;
            // Drafts and the synced versions belong to the first page.
            if before.is_none() {
                options.splice(0..0, drafts.iter().map(|d| ("drafts", d.clone())));
            }
            let mut titles: Vec<String> = options
                .iter()
                .map(|(k, d)| {
                    format!(
                        "{}   {}   {:.32}",
                        if *k == "drafts" {
                            t("Drafts")
                        } else {
                            t("History")
                        },
                        d["path"]
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| until(d))
                            .unwrap_or_else(|| page.path.clone()),
                        d["text"].as_str().unwrap().replace('\n', " ")
                    )
                })
                .collect();
            if more {
                titles.push(t("Show older versions").into());
            }
            let synced = before.is_none()
                && self.config.borrow().peer.as_deref() == Some(managed::OFFICIAL)
                && !page.path.is_empty();
            if synced {
                titles.push(tr!("Sanukite Sync · Version history for {0}", page.path));
            }
            let Some(i) = self.pick(t("Drafts and history"), titles).await else {
                return Ok(());
            };
            if i < options.len() {
                break options.swap_remove(i);
            }
            if more && i == options.len() {
                before = options.last().map(|(_, d)| d["id"].clone());
                continue;
            }
            let Some(revision) = self.managed_revision(&page.path).await? else {
                return Ok(());
            };
            break ("official", revision);
        };
        let body = viewer(t("Content"), value["text"].as_str().unwrap(), false);
        if self
            .ask(t("Create a separate note"), &body, t("Restore"), "")
            .await
            == gtk::ResponseType::Accept
        {
            let saved = self
                .call(
                    "saveNew",
                    json!({"path":Page::blank().path,"finished":true,"text":value["text"]}),
                )
                .await?;
            if kind == "drafts" {
                self.call("discard", json!({"id":value["id"]})).await?;
            }
            self.load(serde_json::from_value(saved)?, 0);
            self.spawn(|ui| async move { ui.refresh().await });
        }
        Ok(())
    }
    /// One page of the versions kept on this device, and whether an older page can follow.
    pub async fn earlier(
        &self,
        path: &str,
        before: Option<&Value>,
    ) -> Result<(Vec<(&'static str, Value)>, bool)> {
        let data = self
            .call("history", json!({"path":path,"before":before}))
            .await?;
        let page = data.as_array().unwrap();
        let more = page.len() == 100;
        Ok((page.iter().map(|d| ("history", d.clone())).collect(), more))
    }
    async fn extensions(&self) -> Result<()> {
        let plugins = self.config.borrow().extensions.clone();
        let mut items = vec![t("Add extension folder").into()];
        for p in &plugins {
            items.push(p["id"].as_str().unwrap().to_string())
        }
        let Some(i) = self.pick(t("Extensions"), items).await else {
            return Ok(());
        };
        if i == 0 {
            let Some(directory) = self.choose(true).await else {
                return Ok(());
            };
            let info = self.call("install", json!({"directory":directory})).await?;
            if self
                .confirm(
                    t("Extension permissions for this vault"),
                    &format!(
                        "{}\n{}\n{}",
                        directory.display(),
                        info["id"],
                        info["permissions"]
                    ),
                    t("Allow"),
                )
                .await
            {
                self.call("grant", json!({"directory":directory,"hash":info["hash"]}))
                    .await?;
                let mut cfg = self.config.borrow_mut();
                cfg.extensions.retain(|p| p["id"] != info["id"]);
                cfg.extensions.push(info);
            }
        } else {
            let plugin = &plugins[i - 1];
            let cmds = plugin["commands"].as_array().unwrap();
            let mut labels: Vec<_> = cmds
                .iter()
                .map(|c| c["title"].as_str().unwrap().to_string())
                .collect();
            labels.push(t("Disable").to_string());
            if let Some(index) = self.pick(t("Commands"), labels).await {
                if index == cmds.len() {
                    self.call("revoke", json!({"id":plugin["id"]})).await?;
                    self.config.borrow_mut().extensions.remove(i - 1);
                } else {
                    self.selection_command(
                        cmds[index]["id"].as_str().unwrap(),
                        plugin["id"].as_str(),
                        None,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }
    pub async fn selection_command(
        &self,
        command: &str,
        plugin: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()> {
        let page = self.page.borrow().clone();
        let (a, b) = self
            .text
            .selection_bounds()
            .context(t("Select some text."))?;
        let to_byte = |i: &gtk::TextIter| {
            self.text
                .text(&self.text.start_iter(), i, true)
                .as_bytes()
                .len()
        };
        let item = self
            .call(
                if agent.is_some() {
                    "agentPropose"
                } else {
                    "command"
                },
                json!({"path":page.path,"version":page.version,
            "start":to_byte(&a),"end":to_byte(&b),"command":command,"plugin":plugin,"id":agent}),
            )
            .await?;
        if let Some(items) = item["items"].as_array() {
            let source = item["source"]
                .as_str()
                .context(t("Missing command name."))?;
            let panel = gtk::Box::new(Vertical, 8);
            panel.append(&message(&tr!("{0} · Read-only", source)));
            if items.is_empty() {
                panel.append(&message(t("No matching items.")));
            } else {
                let rows = items.iter().take(100).map(|row| {
                    (
                        row["title"].as_str().unwrap_or_default(),
                        row["description"].as_str().unwrap_or_default().to_owned(),
                    )
                });
                panel.append(&text_list(t("Results"), rows, 320));
            }
            let title = if plugin.is_none() && command == "taskList" {
                t("Incomplete tasks")
            } else {
                t("Extension results")
            };
            let dialog = self.dialog(
                &tr!("{0} · {1} results", title, items.len().min(100)),
                &panel,
            );
            dialog.add_button(t("Close"), gtk::ResponseType::Close);
            dialog.run_future().await;
            dialog.close();
            return Ok(());
        }
        self.review_changes(false, Some(item)).await
    }
}

// GtkSearchEntry consumes Escape before the dialog can see it.
pub(crate) fn dismiss_filter(dialog: &gtk::Dialog, query: &gtk::SearchEntry) {
    let target = dialog.downgrade();
    query.connect_stop_search(move |_| {
        if let Some(dialog) = target.upgrade() {
            dialog.response(gtk::ResponseType::Cancel);
        }
    });
}

// Render external titles and descriptions as selectable plain text. No markup,
// links or executable actions are interpreted by a read-only result list.
pub(crate) fn text_list<'a>(
    name: &str,
    items: impl Iterator<Item = (&'a str, String)>,
    height: i32,
) -> gtk::ScrolledWindow {
    let list = named(gtk::ListBox::new(), name);
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_show_separators(true);
    for (title, description) in items {
        let row = gtk::Box::new(Vertical, 3);
        row.add_css_class("result-row");
        row.append(&message(title));
        if !description.is_empty() {
            let detail = message(&description);
            detail.add_css_class("dim-label");
            row.append(&detail);
        }
        let row = gtk::ListBoxRow::builder()
            .activatable(false)
            .child(&row)
            .build();
        speak_as(&row, format!("{title} {description}").trim_end());
        list.append(&row);
    }
    let view = scroll(&list);
    view.set_height_request(height);
    view
}
pub(crate) fn message(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .selectable(true)
        .max_width_chars(62)
        .build()
}
/// When a version of the history was replaced. Versions of earlier releases have no time.
pub fn until(version: &Value) -> Option<String> {
    let time = glib::DateTime::from_unix_local(version["until"].as_i64()?).ok()?;
    Some(tr!("Until {0}", time.format("%Y-%m-%d %H:%M").ok()?))
}

/// The rows of a conflict. The marks say which side a line is from, and the colours repeat it.
pub(crate) fn differences(rows: &[Value]) -> gtk::ScrolledWindow {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .editable(false)
        .build();
    let buffer = view.buffer();
    for (kind, colour) in [
        ("local", "rgba(214, 120, 30, 0.24)"),
        ("remote", "rgba(40, 140, 220, 0.24)"),
    ] {
        buffer.create_tag(Some(kind), &[("paragraph-background", &colour)]);
    }
    buffer.create_tag(
        Some("gap"),
        &[("scale", &0.85f64), ("style", &gtk::pango::Style::Italic)],
    );
    for (i, row) in rows.iter().enumerate() {
        let kind = row["kind"].as_str().unwrap_or_default();
        let mark = match kind {
            "local" => "− ",
            "remote" => "+ ",
            "gap" => "⋯ ",
            _ => "   ",
        };
        let end = if i + 1 == rows.len() { "" } else { "\n" };
        let line = format!("{mark}{}{end}", row["text"].as_str().unwrap_or_default());
        let mut at = buffer.end_iter();
        if buffer.tag_table().lookup(kind).is_some() {
            buffer.insert_with_tags_by_name(&mut at, &line, &[kind]);
        } else {
            buffer.insert(&mut at, &line);
        }
    }
    speak_as(&view, t("Differences"));
    let out = scroll(&view);
    out.set_height_request(260);
    out
}

pub(crate) fn viewer(name: &str, text: &str, edit: bool) -> gtk::ScrolledWindow {
    let v = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .editable(edit)
        .build();
    v.buffer().set_text(text);
    speak_as(&v, name);
    let out = scroll(&v);
    out.set_height_request(164);
    out
}
