use super::*;
use commands::{differences, viewer};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Proposal {
    id: String,
    path: String,
    source: String,
    version: String,
    before: String,
    after: String,
}

struct Row {
    item: Rc<Proposal>,
    check: gtk::CheckButton,
    inspect: gtk::Button,
    status: gtk::Label,
}

#[derive(Clone)]
struct Preview {
    body: gtk::Box,
    request: Rc<Cell<u64>>,
}

// Words that can be marked with the mouse. Tab goes past them from button to button.
fn message(text: &str) -> gtk::Label {
    let label = commands::message(text);
    label.set_focusable(false);
    label
}

impl Preview {
    fn show(&self, ui: &Ui, item: Rc<Proposal>, history: bool) {
        let request = self.request.get() + 1;
        self.request.set(request);
        let pane = self.clone();
        clear(&pane.body);
        pane.body.append(&message(&item.path));
        pane.body.append(&message(t("Checking current version…")));
        ui.spawn(move |ui| async move {
            let current = ui.target(&item.path).await;
            let deleted = current.is_err() && ui.lacks(&item.path).await;
            let texts = json!({"before":item.before,"after":item.after});
            let changed = ui.call("compare", texts).await?;
            if pane.request.get() != request {
                return Ok(());
            }
            clear(&pane.body);
            pane.body.append(&message(&item.path));
            let dirty = ui.unfinished(&item.path);
            let gone = tr!("“{0}” was deleted.", explorer::note_title(&item.path));
            let status = match &current {
                _ if dirty => t("Unsaved changes. Save and reopen."),
                Err(_) if deleted => &gone,
                Err(_) => t("Could not read the file. Check access permissions."),
                Ok(page) if history && page.text != item.after => {
                    t("Changed since approval. Save the earlier version as a copy.")
                }
                Ok(page) if !history && page.version != item.version => {
                    t("The file has changed. Ask for a new suggestion.")
                }
                _ if history => t("Undo restores the earlier version."),
                _ => "",
            };
            if !status.is_empty() {
                pane.body.append(&message(status));
            }
            let tabs = named(gtk::Notebook::new(), t("Proposed changes"));
            tabs.set_scrollable(true);
            tabs.set_vexpand(true);
            let add = |title: &str, text: &str| {
                tabs.append_page(
                    &viewer(title, text, false),
                    Some(&gtk::Label::new(Some(title))),
                );
            };
            let changes = gtk::Box::new(Vertical, 0);
            let summary = caption(changed["summary"].as_str().unwrap_or_default());
            summary.add_css_class("summary");
            changes.append(&summary);
            changes.append(&differences(changed["rows"].as_array().unwrap()));
            tabs.append_page(&changes, Some(&gtk::Label::new(Some(t("Diff")))));
            add(t("Before"), &item.before);
            add(
                if history {
                    t("Approved version")
                } else {
                    t("Proposed")
                },
                &item.after,
            );
            if let Ok(page) = current {
                add(t("Current"), &page.text)
            }
            if dirty && ui.page.borrow().path == item.path {
                add(t("Editing"), &ui.contents())
            }
            pane.body.append(&tabs);
            Ok(())
        });
    }
}

impl Ui {
    fn unfinished(&self, path: &str) -> bool {
        self.editing_source(path)
            || self.page.borrow().path == path
                && (self.dirty.get() || self.composing.get() || self.saving.get())
    }

    async fn process_proposal(
        &self,
        item: &Proposal,
        action: &str,
        protected: Option<&str>,
    ) -> Result<String> {
        if action == "copy" {
            let saved = self
                .call(
                    "saveNew",
                    json!({"path":self.blank().path,"text":item.before,"finished":true}),
                )
                .await?;
            let path = saved["path"].as_str().unwrap_or_default().to_owned();
            self.filenames.borrow_mut().push(path.clone());
            self.entries.borrow_mut().push(path.clone());
            return Ok(tr!("Saved as {0}", path));
        }
        if action != "reject" {
            ensure!(
                protected != Some(item.path.as_str()) && !self.unfinished(&item.path),
                t("Unsaved changes. Save and reopen.")
            );
        }
        // The core locks the file and verifies drafts, conflicts and the
        // expected revision (including the post-approval hash for undo).
        let result = self.call(action, json!({"id":item.id})).await?;
        if action == "reject" {
            return Ok(t("Rejected").into());
        }
        if self.page.borrow().path == item.path && !self.unfinished(&item.path) {
            self.renew(serde_json::from_value(result)?);
        }
        if crate::apps::is_source(&item.path) {
            // Code an agent wrote: the list shows a created file, and an open page of it stops.
            if let Ok(sources) = self.call("sourceList", json!({})).await
                && let Ok(sources) = serde_json::from_value(sources)
            {
                self.sources.replace(sources);
                self.show_filenames();
            }
            self.check_sheets();
        }
        Ok(if action == "undo" {
            t("Undone")
        } else {
            t("Approved")
        }
        .into())
    }

    pub async fn review_changes(&self, mut history: bool, mut single: Option<Value>) -> Result<()> {
        let root = self.root();
        let protected = (self.dirty.get() || self.saving.get() || self.composing.get())
            .then(|| self.page.borrow().path.clone());
        loop {
            let proposals: Vec<Proposal> = if let Some(value) = single.take() {
                if value.is_array() {
                    serde_json::from_value(value)?
                } else {
                    vec![serde_json::from_value(value)?]
                }
            } else {
                let op = if history {
                    "appliedProposals"
                } else {
                    "proposals"
                };
                serde_json::from_value(self.call(op, json!({})).await?)?
            };
            ensure!(root == self.root(), t("Vault changed."));
            let next = self
                .review_dialog(proposals, history, protected.as_deref(), &root)
                .await;
            if !next {
                // A page hears what became of the changes it proposed.
                self.notify_sheets().await;
                return Ok(());
            }
            history = !history;
        }
    }

    async fn review_dialog(
        &self,
        proposals: Vec<Proposal>,
        history: bool,
        protected: Option<&str>,
        root: &Path,
    ) -> bool {
        let dialog = gtk::Dialog::builder()
            .transient_for(&self.win)
            .modal(true)
            .title(if history {
                t("Approval history")
            } else {
                t("Suggested changes")
            })
            .default_width(940)
            .default_height(610)
            .build();
        let area = dialog.content_area();
        area.set_spacing(10);
        area.set_margin_top(14);
        area.set_margin_bottom(12);
        area.set_margin_start(16);
        area.set_margin_end(16);
        let summary = message("");
        summary.set_visible(false);
        area.append(&summary);
        let panels = gtk::Paned::new(Horizontal);
        let list = gtk::Box::new(Vertical, 5);
        panels.set_start_child(Some(&scroll(&list)));
        panels.set_position(350);
        panels.set_wide_handle(true);
        let preview = Preview {
            body: gtk::Box::new(Vertical, 8),
            request: Default::default(),
        };
        preview.body.set_margin_start(14);
        panels.set_end_child(Some(&preview.body));
        area.append(&panels);
        let total = caption(t("None selected"));
        area.append(&total);
        dialog.add_button(t("Close"), gtk::ResponseType::Cancel);
        dialog.add_button(
            if history {
                t("Back to suggested changes")
            } else {
                t("Approval history")
            },
            gtk::ResponseType::Help,
        );
        dialog.add_button(
            if history {
                t("Save original as…")
            } else {
                t("Reject selected")
            },
            gtk::ResponseType::No,
        );
        dialog
            .add_button(
                if history {
                    t("Undo selected")
                } else {
                    t("Approve selected")
                },
                gtk::ResponseType::Accept,
            )
            .add_css_class("suggested-action");
        dialog.set_response_sensitive(gtk::ResponseType::Accept, false);
        dialog.set_response_sensitive(gtk::ResponseType::No, false);
        let nothing = if history {
            t("Nothing to undo. Changes that you approve appear here.")
        } else {
            t("No suggested changes. They wait here for your approval.")
        };
        let mut groups = BTreeMap::<String, Vec<usize>>::new();
        let mut rows = Vec::new();
        let selected = Rc::new(Cell::new(0usize));
        // The change on the right stands out in the list.
        let open: Rc<RefCell<Option<gtk::Button>>> = Default::default();
        let mark = |open: &RefCell<Option<gtk::Button>>, button: &gtk::Button| {
            button.add_css_class("shown");
            let before = open.replace(Some(button.clone()));
            if let Some(before) = before.filter(|before| before != button) {
                before.remove_css_class("shown");
            }
        };
        for item in proposals {
            groups
                .entry(item.source.clone())
                .or_default()
                .push(rows.len());
            let item = Rc::new(item);
            let check = gtk::CheckButton::new();
            let choice = tr!("Select {0}", item.path);
            check.set_tooltip_text(Some(&choice));
            speak_as(&check, &choice);
            let inspect = button(&format!("{:.32}", item.path), &item.path);
            inspect.set_halign(gtk::Align::Start);
            let pane = preview.clone();
            let ui = self.clone();
            let target = item.clone();
            let shown = open.clone();
            inspect.connect_clicked(move |button| {
                mark(&shown, button);
                pane.show(&ui, target.clone(), history);
            });
            let counter = selected.clone();
            let count = total.clone();
            let weak = dialog.downgrade();
            check.connect_toggled(move |button| {
                let n = if button.is_active() {
                    counter.get() + 1
                } else {
                    counter.get().saturating_sub(1)
                };
                counter.set(n);
                count.set_text(&tr!("{0} selected", n));
                if let Some(dialog) = weak.upgrade() {
                    dialog.set_response_sensitive(gtk::ResponseType::Accept, n > 0);
                    dialog.set_response_sensitive(gtk::ResponseType::No, n > 0);
                }
            });
            let status = message(if protected == Some(item.path.as_str()) {
                t("Editing · Pending")
            } else if history {
                t("Approved")
            } else {
                t("Pending review")
            });
            status.set_margin_start(32);
            status.set_max_width_chars(35);
            rows.push(Row {
                item,
                check,
                inspect,
                status,
            });
        }
        let mut first = None;
        for (source, indices) in groups {
            let title = message(&source);
            title.add_css_class("section");
            title.set_max_width_chars(34);
            title.set_hexpand(true);
            let group = button(t("Select all"), t("Select all"));
            group.set_has_tooltip(false);
            group.set_valign(gtk::Align::Center);
            let head = gtk::Box::new(Horizontal, 5);
            head.append(&title);
            head.append(&group);
            list.append(&head);
            let checks: Vec<_> = indices.iter().map(|&i| rows[i].check.clone()).collect();
            // The button says what it does next.
            for check in &checks {
                let (all, label) = (checks.clone(), group.downgrade());
                check.connect_toggled(move |_| {
                    // The whole window cannot be used while the chosen ones are carried out.
                    let mut open = all.iter().filter(|c| c.get_sensitive()).peekable();
                    if let Some(group) = label.upgrade() {
                        group.set_sensitive(open.peek().is_some());
                        let left = open.any(|c| !c.is_active());
                        group.set_label(if left {
                            t("Select all")
                        } else {
                            t("Deselect all")
                        });
                    }
                });
            }
            group.connect_clicked(move |_| {
                let enabled = || checks.iter().filter(|c| c.is_sensitive());
                let select = enabled().any(|c| !c.is_active());
                for c in enabled() {
                    c.set_active(select)
                }
            });
            first.get_or_insert(group);
            for i in indices {
                let row = &rows[i];
                let line = gtk::Box::new(Horizontal, 5);
                line.append(&row.check);
                line.append(&row.inspect);
                list.append(&line);
                list.append(&row.status);
            }
        }
        if let Some(row) = rows.first() {
            mark(&open, &row.inspect);
            preview.show(self, row.item.clone(), history);
        } else {
            // There is nothing to compare, choose or approve.
            for part in [panels.upcast_ref::<gtk::Widget>(), total.upcast_ref()] {
                part.set_visible(false);
            }
            for answer in [gtk::ResponseType::Accept, gtk::ResponseType::No] {
                if let Some(button) = dialog.widget_for_response(answer) {
                    button.set_visible(false);
                }
            }
            dialog.set_default_size(520, 230);
            area.append(&crate::commands::nothing(nothing));
        }
        // GTK 4.14 starts a dialog on its first text and GTK 4.8 on its first button. The
        // keyboard starts on the first choice of the list under both.
        if let Some(group) = &first {
            gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(group));
        }
        let mut changed = false;
        let switch = loop {
            let action = match dialog.run_future().await {
                gtk::ResponseType::Help => break true,
                gtk::ResponseType::Accept if history => "undo",
                gtk::ResponseType::Accept => "approve",
                gtk::ResponseType::No if history => "copy",
                gtk::ResponseType::No => "reject",
                _ => break false,
            };
            dialog.set_deletable(false);
            dialog.set_sensitive(false);
            let mut done = 0;
            let mut pending = 0;
            // Preserve newest-first core order even though the UI groups sources.
            let mut last = 0;
            for (index, row) in rows.iter().enumerate() {
                if !row.check.is_active() {
                    continue;
                }
                last = index;
                if root != self.root() {
                    break;
                }
                row.status.set_text(t("Working…"));
                match self.process_proposal(&row.item, action, protected).await {
                    Ok(status) => {
                        changed |= action != "reject";
                        done += 1;
                        row.status.set_text(&status);
                        row.check.set_sensitive(action == "copy");
                        row.check.set_active(false);
                        row.inspect.set_sensitive(action == "copy");
                    }
                    Err(error) => {
                        pending += 1;
                        row.status.set_text(&tr!("Pending · {0}", error));
                    }
                }
            }
            dialog.set_sensitive(true);
            dialog.set_deletable(true);
            summary.set_visible(true);
            if let Some(row) = rows.iter().find(|r| r.check.is_active()) {
                summary.set_text(&tr!("Completed: {0} · Pending: {1}", done, pending));
                mark(&open, &row.inspect);
                preview.show(self, row.item.clone(), history);
            } else {
                summary.set_text(&tr!("Completed: {0}", done));
                // The next one that waits, from the place of the last.
                let next = (rows.iter().cycle().skip(last).take(rows.len()))
                    .find(|row| row.check.get_sensitive());
                // The keyboard goes on with it.
                let focus = match next {
                    Some(row) => Some(row.check.clone().upcast()),
                    None => dialog.widget_for_response(gtk::ResponseType::Cancel),
                };
                gtk::prelude::GtkWindowExt::set_focus(&dialog, focus.as_ref());
                if let Some(row) = next {
                    mark(&open, &row.inspect);
                    preview.show(self, row.item.clone(), history);
                } else {
                    preview.request.set(preview.request.get() + 1);
                    clear(&preview.body);
                    let words = crate::commands::nothing(nothing);
                    preview.body.append(&words);
                }
            }
        };
        preview.request.set(preview.request.get() + 1);
        dialog.close();
        self.spawn(|ui| async move { ui.count_proposals().await });
        if changed && root == self.root() {
            self.show_filenames();
            if let Err(error) = self.remember() {
                self.report(&error.to_string())
            }
            let owner = self.root();
            self.spawn(move |ui| async move {
                if owner == ui.root() {
                    ui.search().await?
                }
                if owner == ui.root() {
                    ui.backlinks().await?
                }
                if owner == ui.root() {
                    ui.synchronize().await?
                }
                Ok(())
            });
        }
        switch
    }
}
