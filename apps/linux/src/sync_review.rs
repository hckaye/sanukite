use super::*;
use crate::commands::{message, text_list, text_rows, viewer};

pub(crate) const REVIEW: &str = "Review sync";

fn size(value: &Value) -> String {
    value
        .as_u64()
        .map(|n| glib::format_size(n).to_string())
        .unwrap_or_else(|| "—".into())
}

fn item_row(item: &Value) -> (&str, String) {
    let reason = match item["reason"].as_str() {
        Some(_) if item["operation"] == "held" => {
            let note = item["note"].as_str().unwrap_or(t("Needs attention"));
            return (item["path"].as_str().unwrap_or("—"), note.to_owned());
        }
        Some("draft") => t("Draft"),
        Some("conflict") => t("Conflict"),
        _ => t("Waiting to send"),
    };
    let action = match item["operation"].as_str() {
        Some("create") => t("Create"),
        Some("update") => t("Update"),
        Some("delete") => t("Delete"),
        Some("download") => t("Download"),
        _ => t("Review"),
    };
    let detail = format!("{reason}   ·   {action}   ·   {}", size(&item["bytes"]));
    (item["path"].as_str().unwrap_or("—"), detail)
}

/// What somebody chose in the state of the sync.
pub(crate) enum Way {
    Close,
    Settings,
    Sync,
    Preview,
    /// All of them, or the one of a path.
    Conflicts(Option<String>),
    Drafts,
}

impl Ui {
    fn destination(&self, peer: &str) -> String {
        let config = self.config.borrow();
        if config.peer_target.is_empty() {
            return peer.to_owned();
        }
        format!("{peer}   ·   {}", config.peer_target)
    }

    /// The queue is device-local. Opening it never requires a working
    /// provider, a secret-service prompt or a new network request.
    pub async fn sync_details(&self, peer: &str, state: &Value) -> Way {
        let form = gtk::Box::new(Vertical, 10);
        form.append(&message(&self.destination(peer)));
        form.append(&message(&self.root().display().to_string()));
        let items = state["items"].as_array();
        let waits = |reason: &str| {
            let mut items = items.into_iter().flatten();
            items.any(|item| item["reason"] == reason && item["operation"] != "held")
        };
        // What somebody has to decide comes before another attempt.
        let (primary, way) = if state["review"] == true {
            self.cancel_watch();
            self.set_sync_status(t(REVIEW));
            form.append(&message(t("Waiting for initial approval")));
            (t(REVIEW), Way::Preview)
        } else if waits("conflict") {
            (t("Review conflicts"), Way::Conflicts(None))
        } else if waits("draft") {
            (t("Review drafts"), Way::Drafts)
        } else {
            (t("Sync now"), Way::Sync)
        };
        if let Some(reason) = self.sync_failure.borrow().as_deref() {
            form.append(&message(reason));
        }
        let total = state["total"].as_u64().unwrap_or_default();
        let summary = caption(&tr!(
            "Pending: {0} · Conflicts: {1} · Total: {2}",
            state["pending"],
            state["conflicts"],
            total
        ));
        summary.add_css_class("heading");
        form.append(&summary);
        let chosen: Rc<Cell<Option<usize>>> = Default::default();
        if let Some(items) = items.filter(|v| !v.is_empty()) {
            let (view, list) =
                text_rows(t("Files to sync"), items.iter().take(50).map(item_row), 224);
            // A conflict or a draft leads to where it is solved.
            for (index, item) in items.iter().take(50).enumerate() {
                let reason = item["reason"].as_str().unwrap_or_default();
                let leads = item["operation"] != "held" && ["conflict", "draft"].contains(&reason);
                if let Some(row) = list.row_at_index(index as i32).filter(|_| leads) {
                    row.set_activatable(true);
                    row.add_css_class("leads");
                    // A press on the words is one on the row.
                    let mut words = row.child().and_then(|lines| lines.first_child());
                    while let Some(line) = words {
                        words = line.next_sibling();
                        if let Ok(line) = line.downcast::<gtk::Label>() {
                            line.set_selectable(false);
                        }
                    }
                }
            }
            let chosen = chosen.clone();
            list.connect_row_activated(move |list, row| {
                chosen.set(Some(row.index() as usize));
                let dialog = list.root().and_downcast::<gtk::Dialog>();
                if let Some(dialog) = dialog {
                    dialog.response(gtk::ResponseType::Accept);
                }
            });
            form.append(&view);
            if total > items.len() as u64 {
                form.append(&caption(&tr!("Showing first {0}", items.len())));
            }
        }
        let outside = &state["outside"];
        if outside["total"].as_u64().is_some_and(|n| n > 0) {
            let text = |key: &str| outside[key].as_str().unwrap_or_default();
            let content = gtk::Box::new(Vertical, 6);
            content.append(&message(text("about")));
            content.append(&message(text("summary")));
            content.append(&text_list(
                text("title"),
                outside["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        let path = item["path"].as_str().unwrap_or("—");
                        (path, item["note"].as_str().unwrap_or_default().to_owned())
                    }),
                160,
            ));
            form.append(
                &gtk::Expander::builder()
                    .label(text("title"))
                    .child(&content)
                    .build(),
            );
        }
        form.add_css_class("to-answer");
        let dialog = self.dialog(t("Sync status"), &form);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog.add_button(t("Settings"), gtk::ResponseType::No);
        if matches!(way, Way::Conflicts(_) | Way::Drafts) {
            dialog.add_button(t("Sync now"), gtk::ResponseType::Apply);
        }
        let accept = dialog.add_button(primary, gtk::ResponseType::Accept);
        accept.add_css_class("suggested-action");
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&accept));
        let answer = dialog.run_future().await;
        dialog.close();
        match answer {
            gtk::ResponseType::No => Way::Settings,
            gtk::ResponseType::Apply => Way::Sync,
            gtk::ResponseType::Accept => {
                let item = chosen.get().and_then(|index| items?.get(index));
                match item {
                    Some(item) if item["reason"] == "draft" => Way::Drafts,
                    Some(item) => Way::Conflicts(item["path"].as_str().map(str::to_owned)),
                    None => way,
                }
            }
            _ => Way::Close,
        }
    }

    pub async fn preview_sync(&self, peer: &str) -> Result<bool> {
        self.cancel_watch();
        self.save().await?;
        self.set_sync_status(t(REVIEW));
        let root = self.root();
        let generation = self.generation.get();
        let current = || {
            !self.close.get()
                && !self.dirty.get()
                && !self.composing.get()
                && !self.busy.get()
                && self.root() == root
                && self.generation.get() == generation
        };
        let credentials = self.sync_credentials().await?;
        self.state.set_label(t("Checking files"));
        let result = self
            .call("syncPreview", json!({"credentials":credentials}))
            .await;
        self.set_sync_status(t(REVIEW));
        let preview = result?;
        ensure!(current(), t("Files changed. Review sync again."));
        let action = match preview["action"].as_str() {
            Some("create") => t("Upload files to the empty destination."),
            Some("open") => t("Download files to this empty vault."),
            Some("merge") => t("Merge local and remote files."),
            _ => bail!(t("Could not verify the initial sync.")),
        };
        let form = gtk::Box::new(Vertical, 10);
        form.append(&message(action));
        for (title, target, count, bytes) in [
            (
                t("This device"),
                root.display().to_string(),
                &preview["localCount"],
                &preview["localBytes"],
            ),
            (
                t("Sync destination"),
                self.destination(peer),
                &preview["remoteCount"],
                &preview["remoteBytes"],
            ),
        ] {
            let block = gtk::Box::new(Vertical, 4);
            block.add_css_class("sync-summary");
            let heading = caption(&tr!("{0} · Files: {1} · {2}", title, count, size(bytes)));
            heading.add_css_class("heading");
            block.append(&heading);
            block.append(&message(&target));
            form.append(&block);
        }
        if peer == managed::OFFICIAL {
            form.append(&message(t(
                "Remote totals include encrypted data and deletion records.",
            )));
        }
        form.append(&message(&tr!(
            "Matching paths: {0}. Different versions will be held for review.",
            preview["overlap"]
        )));
        if let Some(paths) = preview["samples"].as_array().filter(|v| !v.is_empty()) {
            let samples = paths
                .iter()
                .take(10)
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            let list = viewer(t("Sample files"), &samples, false);
            list.set_height_request(100);
            form.append(&list);
        }
        form.append(&message(t(
            "Edits and deletions will sync to other devices.",
        )));
        form.add_css_class("to-read");
        if self.ask(t(REVIEW), &form, t("Start sync"), "").await != gtk::ResponseType::Accept {
            return Ok(false);
        }
        ensure!(current(), t("Files changed. Review sync again."));
        let token = preview["token"].as_str().context(t("Approval expired."))?;
        self.call("approveSync", json!({"token":token})).await?;
        self.set_sync_status(t("Starting sync"));
        Ok(true)
    }

    pub async fn confirm_disconnect(&self, peer: &str, state: &Value) -> bool {
        let mut body = tr!(
            "{0}\nUnsent changes: {1}. Disconnecting leaves local and remote files intact. Revoke access at the provider as well.",
            self.destination(peer),
            state["pending"]
        );
        if peer == managed::OFFICIAL {
            body.push_str(t("\n\nDisconnecting does not cancel billing. Stop renewals where you subscribed. Export within 30 days of expiration."));
        }
        self.confirm(t("Disconnect"), &body, t("Disconnect")).await
    }
}
