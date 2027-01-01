//! Earlier versions of the note and text that was not saved, compared with the note as it is.
use super::*;
use commands::{differences, until, viewer};

/// One entry of the list. A version of Sanukite Sync is shown like one of this device.
#[derive(Clone)]
struct Entry {
    draft: bool,
    path: String,
    data: Value,
}

impl Entry {
    fn text(&self) -> &str {
        self.data["text"].as_str().unwrap_or_default()
    }
    fn label(&self) -> gtk::Box {
        let lines = gtk::Box::new(Vertical, 2);
        let title = if self.draft {
            tr!("Not saved · {0}", explorer::note_title(&self.path))
        } else {
            until(&self.data).unwrap_or_else(|| t("Earlier version").to_owned())
        };
        // The properties at the top are the same in most versions and say little.
        let text = self.text();
        let body = text
            .strip_prefix("---\n")
            .and_then(|t| t.split_once("\n---"));
        let body = body.map_or(text, |(_, body)| body);
        let start = body.lines().find(|l| !l.trim().is_empty());
        let start = caption(start.unwrap_or_default());
        start.set_ellipsize(gtk::pango::EllipsizeMode::End);
        start.set_max_width_chars(30);
        start.add_css_class("detail");
        // The time is what tells one version from the next, so it is never cut off.
        let title = caption(&title);
        title.set_ellipsize(gtk::pango::EllipsizeMode::None);
        title.set_wrap(true);
        lines.append(&title);
        lines.append(&start);
        lines
    }
}

impl Ui {
    pub async fn recovery(&self) -> Result<()> {
        let page = self.page.borrow().clone();
        let drafts = self.call("drafts", json!({})).await?;
        let first: Vec<Entry> = drafts
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| Entry {
                draft: true,
                path: d["path"].as_str().unwrap_or_default().to_owned(),
                data: d.clone(),
            })
            .collect();
        let synced = self.config.borrow().peer.as_deref() == Some(managed::OFFICIAL)
            && !page.path.is_empty();

        let layout = gtk::Paned::new(Horizontal);
        layout.set_position((270. * settings::side_scale()) as i32);
        layout.set_wide_handle(true);
        layout.set_vexpand(true);
        let list = named(gtk::ListBox::new(), t("Drafts and history"));
        list.add_css_class("versions");
        open::pass_with_tab(&list);
        let side = gtk::Box::new(Vertical, 6);
        let scroller = scroll(&list);
        scroller.set_vexpand(true);
        side.append(&scroller);
        let older = button(t("Show older versions"), "");
        older.set_has_tooltip(false);
        side.append(&older);
        let service = button(t("History on Sanukite Sync…"), "");
        service.set_has_tooltip(false);
        service.set_visible(synced);
        side.append(&service);
        let pane = gtk::Box::new(Vertical, 8);
        pane.set_margin_start(14);
        layout.set_start_child(Some(&side));
        layout.set_end_child(Some(&pane));

        let dialog = self.dialog(t("Drafts and history"), &layout);
        dialog.set_default_size(940, 610);
        dialog.add_button(t("Close"), gtk::ResponseType::Cancel);
        dialog.add_button(t("Save as another note"), gtk::ResponseType::No);
        dialog
            .add_button(t("Return to this version"), gtk::ResponseType::Accept)
            .add_css_class("suggested-action");
        dialog.set_response_sensitive(gtk::ResponseType::No, false);
        dialog.set_response_sensitive(gtk::ResponseType::Accept, false);
        let weak = dialog.downgrade();
        service.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.response(gtk::ResponseType::Help);
            }
        });

        let entries: Rc<RefCell<Vec<Entry>>> = Default::default();
        let add: Rc<dyn Fn(Vec<Entry>)> = {
            let (entries, list) = (entries.clone(), list.clone());
            Rc::new(move |found| {
                for entry in found {
                    list.append(&entry.label());
                    entries.borrow_mut().push(entry);
                }
            })
        };
        add(first);

        // The version chosen last wins, however long the reading of an earlier choice takes.
        let request = Rc::new(Cell::new(0u32));
        let current: Rc<RefCell<Option<Page>>> = Default::default();
        {
            let (ui, entries, pane) = (self.clone(), entries.clone(), pane.clone());
            let (request, current, weak) = (request.clone(), current.clone(), dialog.downgrade());
            list.connect_row_selected(move |_, row| {
                let Some(row) = row else { return };
                let Some(entry) = entries.borrow().get(row.index() as usize).cloned() else {
                    return;
                };
                let ticket = request.get() + 1;
                request.set(ticket);
                let (request, current) = (request.clone(), current.clone());
                let (pane, weak) = (pane.clone(), weak.clone());
                ui.spawn(move |ui| async move {
                    let now = ui.read(&entry.path).await.ok();
                    let now = now.filter(|page| !page.version.is_empty());
                    let before = now.as_ref().map_or("", |page| page.text.as_str());
                    let texts = json!({"before":before,"after":entry.text()});
                    let changed = ui.call("compare", texts).await?;
                    let Some(dialog) = weak.upgrade().filter(|_| request.get() == ticket) else {
                        return Ok(());
                    };
                    clear(&pane);
                    pane.append(&commands::message(&entry.path));
                    let tabs = named(gtk::Notebook::new(), t("Differences"));
                    tabs.set_vexpand(true);
                    let title = |name| gtk::Label::new(Some(name));
                    if now.is_some() {
                        let changes = gtk::Box::new(Vertical, 0);
                        let summary = caption(changed["summary"].as_str().unwrap_or_default());
                        summary.add_css_class("summary");
                        changes.append(&summary);
                        let rows = changed["rows"].as_array().cloned().unwrap_or_default();
                        let rows = differences(&rows);
                        rows.set_vexpand(true);
                        changes.append(&rows);
                        tabs.append_page(&changes, Some(&title(t("What restoring would change"))));
                    }
                    tabs.append_page(
                        &viewer(t("Full text"), entry.text(), false),
                        Some(&title(t("Full text"))),
                    );
                    pane.append(&tabs);
                    let differs = now.as_ref().is_some_and(|page| page.text != entry.text());
                    dialog.set_response_sensitive(gtk::ResponseType::No, true);
                    dialog.set_response_sensitive(gtk::ResponseType::Accept, differs);
                    current.replace(now);
                    Ok(())
                });
            });
        }

        let answers: Vec<_> = [gtk::ResponseType::No, gtk::ResponseType::Accept]
            .into_iter()
            .filter_map(|answer| dialog.widget_for_response(answer))
            .collect();
        let before: Rc<RefCell<Option<Value>>> = Default::default();
        let more: Rc<dyn Fn()> = {
            let (ui, path) = (self.clone(), page.path.clone());
            let (add, before, older) = (add.clone(), before.clone(), older.clone());
            let (list, entries, pane) = (list.clone(), entries.clone(), pane.clone());
            let (side, shown) = (side.clone(), dialog.downgrade());
            Rc::new(move || {
                let path = path.clone();
                let (add, before, older) = (add.clone(), before.clone(), older.clone());
                let (list, entries, pane) = (list.clone(), entries.clone(), pane.clone());
                let (side, answers) = (side.clone(), answers.clone());
                let shown = shown.clone();
                older.set_sensitive(false);
                ui.spawn(move |ui| async move {
                    let last = before.borrow().clone();
                    let (found, more) = ui.earlier(&path, last.as_ref()).await?;
                    before.replace(found.last().map(|(_, d)| d["id"].clone()));
                    add(found
                        .into_iter()
                        .map(|(_, data)| Entry {
                            draft: false,
                            path: path.clone(),
                            data,
                        })
                        .collect());
                    older.set_visible(more);
                    older.set_sensitive(true);
                    if list.selected_row().is_none() {
                        if let Some(row) = list.row_at_index(0) {
                            list.select_row(Some(&row));
                            row.grab_focus();
                        } else if entries.borrow().is_empty() {
                            clear(&pane);
                            pane.append(&commands::nothing(t(
                                "No earlier versions yet. They are kept as you write.",
                            )));
                            if !synced {
                                side.set_visible(false);
                                if let Some(dialog) = shown.upgrade() {
                                    dialog.set_default_size(520, 230);
                                    let close =
                                        dialog.widget_for_response(gtk::ResponseType::Cancel);
                                    gtk::prelude::GtkWindowExt::set_focus(&dialog, close.as_ref());
                                }
                            }
                            for button in &answers {
                                button.set_visible(false);
                            }
                        }
                    }
                    Ok(())
                });
            })
        };
        older.connect_clicked({
            let more = more.clone();
            move |_| more()
        });
        more();

        let answer = dialog.run_future().await;
        dialog.close();
        request.set(request.get() + 1);
        let chosen = list
            .selected_row()
            .and_then(|row| entries.borrow().get(row.index() as usize).cloned());
        match (answer, chosen) {
            (gtk::ResponseType::Help, _) => {
                if let Some(revision) = self.managed_revision(&page.path).await? {
                    let text = revision["text"].as_str().unwrap_or_default();
                    let body = viewer(t("Content"), text, false);
                    let title = t("Create a separate note");
                    if self.ask(title, &body, t("Create"), "").await == gtk::ResponseType::Accept {
                        self.keep_as_note(text).await?;
                    }
                }
            }
            (gtk::ResponseType::No, Some(entry)) => {
                self.keep_as_note(entry.text()).await?;
                self.discard_draft(&entry).await?;
            }
            (gtk::ResponseType::Accept, Some(entry)) => {
                let now = current.borrow_mut().take();
                let now = now.context(t("Source file not found."))?;
                self.write_version(&now, entry.text()).await?;
                self.discard_draft(&entry).await?;
                let saved = self.read(&entry.path).await?;
                self.inform_with(t("Returned to the earlier version."), t("Undo"), {
                    move |ui| {
                        let (saved, now) = (saved.clone(), now.clone());
                        ui.transition(move |ui| async move {
                            // Text written since then is not replaced.
                            let latest = ui.read(&saved.path).await?;
                            ensure!(
                                latest.version == saved.version,
                                t("The note changed since then.")
                            );
                            ui.write_version(&latest, &now.text).await
                        });
                    }
                });
            }
            _ => (),
        }
        Ok(())
    }

    /// Writes an earlier text into the note. What the note says now becomes a version itself.
    async fn write_version(&self, now: &Page, text: &str) -> Result<()> {
        let request = json!({"path":now.path,"version":now.version,"text":text});
        let saved: Page = serde_json::from_value(self.call("save", request).await?)?;
        if self.page.borrow().path == saved.path {
            self.renew(saved);
        }
        self.spawn(|ui| async move {
            ui.refresh().await?;
            ui.synchronize().await
        });
        Ok(())
    }

    async fn keep_as_note(&self, text: &str) -> Result<()> {
        let request = json!({"path":self.blank().path,"finished":true,"text":text});
        let saved = self.call("saveNew", request).await?;
        self.open_saved(serde_json::from_value(saved)?);
        self.spawn(|ui| async move { ui.refresh().await });
        Ok(())
    }

    async fn discard_draft(&self, entry: &Entry) -> Result<()> {
        if entry.draft {
            self.call("discard", json!({"id":entry.data["id"]})).await?;
        }
        Ok(())
    }
}
