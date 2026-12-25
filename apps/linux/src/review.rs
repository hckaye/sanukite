use super::*;
use commands::{message, viewer};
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

// Show the replaced block, excluding unchanged leading and trailing lines.
// split('\n') keeps the last empty line so a final newline is visible too.
fn replacement(before: &str, after: &str) -> String {
    let old: Vec<_> = before.split('\n').collect();
    let new: Vec<_> = after.split('\n').collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = format!("{} 行目からの置換\n\n", start + 1);
    for (mark, lines) in [
        ("− ", &old[start..old.len() - tail]),
        ("+ ", &new[start..new.len() - tail]),
    ] {
        for line in lines {
            result.push_str(mark);
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

#[derive(Clone)]
struct Preview {
    body: gtk::Box,
    request: Rc<Cell<u64>>,
}

impl Preview {
    fn show(&self, ui: &Ui, item: Rc<Proposal>, history: bool) {
        let request = self.request.get() + 1;
        self.request.set(request);
        let pane = self.clone();
        clear(&pane.body);
        pane.body.append(&message(&item.path));
        pane.body.append(&message("現在の版を確認中…"));
        ui.spawn(move |ui| async move {
            let current = ui.target(&item.path).await;
            if pane.request.get() != request {
                return Ok(());
            }
            clear(&pane.body);
            pane.body.append(&message(&item.path));
            let dirty = ui.unfinished(&item.path);
            let status = match &current {
                _ if dirty => "編集中です。保存してから開き直してください。",
                Err(_) => "原本を読み込めません。ファイルと権限を確認してください。",
                Ok(page) if history && page.text != item.after => {
                    "承認後に更新されています。元の版は別名で保存できます。"
                }
                Ok(page) if !history && page.version != item.version => {
                    "提案時から更新されています。最新の版で提案を作り直してください。"
                }
                _ if history => "取り消すと、変更前の内容に戻ります。",
                _ => "提案時と同じ版です。",
            };
            pane.body.append(&message(status));
            let tabs = named(gtk::Notebook::new(), "変更の内容");
            tabs.set_scrollable(true);
            tabs.set_vexpand(true);
            let add = |title: &str, text: &str| {
                tabs.append_page(
                    &viewer(title, text, false),
                    Some(&gtk::Label::new(Some(title))),
                );
            };
            add("差分", &replacement(&item.before, &item.after));
            add("変更前", &item.before);
            add(if history { "承認後" } else { "提案" }, &item.after);
            if let Ok(page) = current {
                add("現在", &page.text)
            }
            if dirty && ui.page.borrow().path == item.path {
                add("編集中", &ui.contents())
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
            let path = Page::blank().path;
            self.call("save", json!({"path":path,"text":item.before,"version":""}))
                .await?;
            self.filenames.borrow_mut().push(path.clone());
            return Ok(format!("別名保存済み  {path}"));
        }
        if action != "reject" {
            ensure!(
                protected != Some(item.path.as_str()) && !self.unfinished(&item.path),
                "編集中です。保存後に開き直してください。"
            );
        }
        // The core locks the file and verifies drafts, conflicts and the
        // expected revision (including the post-approval hash for undo).
        let result = self.call(action, json!({"id":item.id})).await?;
        if action == "reject" {
            return Ok("却下済み".into());
        }
        if self.page.borrow().path == item.path && !self.unfinished(&item.path) {
            self.load(serde_json::from_value(result)?, self.text.cursor_position());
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
            "取り消し済み"
        } else {
            "承認済み"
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
            ensure!(root == self.root(), "Vault が変更されました");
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
                "承認の取り消し"
            } else {
                "提案と変更"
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
        let summary = message(if history {
            "承認済みの提案を新しい順に最大 50 件表示します。後から編集した版は保護されます。"
        } else {
            "ノート名を押して差分を確認し、処理する提案にチェックを入れてください。"
        });
        area.append(&summary);
        let panels = gtk::Paned::new(Horizontal);
        let list = gtk::Box::new(Vertical, 5);
        panels.set_start_child(Some(&scroll(&list)));
        panels.set_position(350);
        let preview = Preview {
            body: gtk::Box::new(Vertical, 8),
            request: Default::default(),
        };
        preview.body.set_margin_start(14);
        panels.set_end_child(Some(&preview.body));
        area.append(&panels);
        let total = caption("選択なし");
        area.append(&total);
        dialog.add_button("閉じる", gtk::ResponseType::Cancel);
        dialog.add_button(
            if history {
                "提案に戻る"
            } else {
                "承認履歴"
            },
            gtk::ResponseType::Help,
        );
        dialog.add_button(
            if history {
                "元の版を別名で保存"
            } else {
                "選択分を却下"
            },
            gtk::ResponseType::No,
        );
        dialog
            .add_button(
                if history {
                    "選択分を取り消す"
                } else {
                    "選択分を承認"
                },
                gtk::ResponseType::Accept,
            )
            .add_css_class("suggested-action");
        dialog.set_response_sensitive(gtk::ResponseType::Accept, false);
        dialog.set_response_sensitive(gtk::ResponseType::No, false);
        let mut groups = BTreeMap::<String, Vec<usize>>::new();
        let mut rows = Vec::new();
        let selected = Rc::new(Cell::new(0usize));
        for item in proposals {
            groups
                .entry(item.source.clone())
                .or_default()
                .push(rows.len());
            let item = Rc::new(item);
            let check = gtk::CheckButton::new();
            let choice = format!("{} を選択", item.path);
            check.set_tooltip_text(Some(&choice));
            speak_as(&check, &choice);
            let inspect = button(&format!("{:.32}", item.path), &item.path);
            inspect.set_halign(gtk::Align::Start);
            let pane = preview.clone();
            let ui = self.clone();
            let target = item.clone();
            inspect.connect_clicked(move |_| pane.show(&ui, target.clone(), history));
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
                count.set_text(&format!("{n} 件を選択中"));
                if let Some(dialog) = weak.upgrade() {
                    dialog.set_response_sensitive(gtk::ResponseType::Accept, n > 0);
                    dialog.set_response_sensitive(gtk::ResponseType::No, n > 0);
                }
            });
            let status = message(if protected == Some(item.path.as_str()) {
                "編集中・変更を保留"
            } else if history {
                "承認済み"
            } else {
                "確認待ち"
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
            list.append(&title);
            let group = button("このグループを選択／解除", "未処理の項目だけをまとめて選択");
            let checks: Vec<_> = indices.iter().map(|&i| rows[i].check.clone()).collect();
            group.connect_clicked(move |_| {
                let enabled = || checks.iter().filter(|c| c.is_sensitive());
                let select = enabled().any(|c| !c.is_active());
                for c in enabled() {
                    c.set_active(select)
                }
            });
            list.append(&group);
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
            preview.show(self, row.item.clone(), history);
        } else {
            list.append(&message(if history {
                "取り消せる承認はありません。"
            } else {
                "確認待ちの提案はありません。"
            }));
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
            for row in rows.iter().filter(|r| r.check.is_active()) {
                if root != self.root() {
                    break;
                }
                row.status.set_text("処理中…");
                match self.process_proposal(&row.item, action, protected).await {
                    Ok(status) => {
                        changed |= action != "reject";
                        done += 1;
                        row.status.set_text(&status);
                        row.check.set_active(false);
                        row.check.set_sensitive(action == "copy");
                        row.inspect.set_sensitive(action == "copy");
                    }
                    Err(error) => {
                        pending += 1;
                        row.status.set_text(&format!("保留  {error}"));
                    }
                }
            }
            dialog.set_sensitive(true);
            dialog.set_deletable(true);
            if let Some(row) = rows.iter().find(|r| r.check.is_active()) {
                summary.set_text(&format!(
                    "完了 {done} 件   保留 {pending} 件。保留分は選択を残しています。"
                ));
                preview.show(self, row.item.clone(), history);
            } else {
                summary.set_text(&format!("{done} 件の処理が完了しました。"));
                preview.request.set(preview.request.get() + 1);
                clear(&preview.body);
                preview
                    .body
                    .append(&message("ほかのノート名を押すと差分を確認できます。"));
            }
        };
        preview.request.set(preview.request.get() + 1);
        dialog.close();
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
