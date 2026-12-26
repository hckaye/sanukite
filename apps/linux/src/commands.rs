use super::*;
use base64::Engine;

const COMMANDS: &[(&str, &str, &str)] = &[
    ("new", "新規ノート", "<Ctrl>n"),
    ("search", "検索", "<Ctrl>o"),
    ("save", "保存", "<Ctrl>s"),
    ("close-tab", "タブを閉じる", "<Ctrl>w"),
    ("vault", "フォルダーを開く", "<Ctrl><Shift>o"),
    ("rename", "名前や場所を変更", "F2"),
    ("delete", "削除", ""),
    ("attach", "添付", ""),
    ("apps", "HTML アプリとソースを開く", ""),
    ("link", "リンクを挿入", "<Ctrl>k"),
    ("task", "タスクを挿入", ""),
    ("toggle-task", "タスクの状態を切り替え   Ctrl+Enter", ""),
    ("back", "戻る", "<Alt>Left"),
    ("focus", "集中モード", "F11"),
    ("mode", "編集と閲覧を切り替え", "<Ctrl>e"),
    ("source", "原文を編集", ""),
    ("live", "ライブプレビュー", ""),
    ("split", "左右に分割してプレビュー", "<Ctrl><Shift>e"),
    ("read", "閲覧モード", ""),
    ("rail", "サイドバー", "<Ctrl>b"),
    ("details", "アウトライン", ""),
    ("refresh", "索引を更新", "F5"),
    ("recovery", "下書き・履歴", ""),
    ("missing", "削除・移動前のノートを復元", ""),
    ("sync", "同期先と競合", ""),
    ("agent", "AI エージェント", "<Ctrl>grave"),
    ("changes", "提案を確認", ""),
    ("undo", "承認の取り消し", ""),
    ("list", "中黒を Markdown の箇条書きに変換", ""),
    ("task-list", "選択した未完了タスクの一覧   ·   taskList", ""),
    ("extensions", "JavaScript 拡張", ""),
    ("commands", "コマンド", "<Ctrl>p"),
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
        "Left" => "←".to_owned(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => key.to_owned(),
    };
    format!("{}{key}", modifiers.replace('<', "").replace('>', "+"))
}

impl Ui {
    pub fn install_commands(&self, app: &gtk::Application) {
        for &(name, _, keys) in COMMANDS {
            if keys.is_empty() && Mode::for_action(name).is_none() {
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
            "search" => {
                self.rail.set_visible(true);
                self.query.grab_focus();
                self.query.select_region(0, -1);
            }
            "link" => self.insert("[["),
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
            // Opening the queue should not commit an unrelated, unfinished edit.
            "changes" | "undo" => self.lock_editor(false, move |ui| async move {
                ui.review_changes(name == "undo", None).await
            }),
            "recovery" if self.dirty.get() && !self.busy.get() => self.spawn(|ui| async move {
                let copy = ui.contents();
                let page = ui.page.borrow().clone();
                if !ui
                    .confirm(
                        "手元の原稿を保護",
                        "編集中の内容を別のノートに保存しますか？",
                        "別名で保存",
                    )
                    .await
                {
                    return Ok(());
                }
                let saved = ui
                    .call(
                        "save",
                        json!({"path":Page::blank().path,"version":"","text":copy}),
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
                        "コマンド",
                        COMMANDS
                            .iter()
                            .map(|(_, name, key)| format!("{name}    {}", key_label(key)))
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
                    .context("リンク先を開けません");
            }
            0 => bail!("対象のノートがありません"),
            1 => Some(0),
            _ => self.pick("リンク先", paths.clone()).await,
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
        dialog.add_button("キャンセル", gtk::ResponseType::Cancel);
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
        let cancel = dialog.add_button("キャンセル", gtk::ResponseType::Cancel);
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
            self.report("該当する項目はありません。");
            return None;
        }
        let dialog = gtk::Dialog::builder()
            .title(title)
            .transient_for(parent)
            .modal(true)
            .default_width(530)
            .default_height(360)
            .build();
        dialog.add_button("閉じる", gtk::ResponseType::Cancel);
        let body = dialog.content_area();
        let query = named(gtk::SearchEntry::new(), &format!("{title}を検索"));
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
        menu.set_filter_func(move |row| {
            options[row.index() as usize]
                .to_lowercase()
                .contains(&filter.text().to_lowercase())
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
        // The filter takes Escape for itself and tells of it here, so the dialog never sees the key.
        let target = dialog.downgrade();
        query.connect_stop_search(move |_| {
            if let Some(d) = target.upgrade() {
                d.response(gtk::ResponseType::Cancel);
            }
        });
        let list = menu.clone();
        query.connect_activate(move |_| {
            if let Some(row) = list.first_child().and_downcast::<gtk::ListBoxRow>() {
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
        let dlg = gtk::FileChooserNative::new(
            Some("開く"),
            Some(&self.win),
            if folder {
                gtk::FileChooserAction::SelectFolder
            } else {
                gtk::FileChooserAction::Open
            },
            Some("開く"),
            Some("キャンセル"),
        );
        if dlg.run_future().await == gtk::ResponseType::Accept {
            dlg.file()?.path()
        } else {
            None
        }
    }
    async fn command(&self, name: &str) -> Result<()> {
        let page = self.page.borrow().clone();
        let pos = self.text.cursor_position();
        match name {
            "new" => {
                self.set_mode(Mode::Live);
                self.load(Page::blank(), 0);
            }
            "close" => {
                ensure!(
                    self.close_sheets().await,
                    "保存していないソースがあります。"
                );
                self.stop_agent().await?;
                self.close.set(true);
                self.win.close();
            }
            "vault" => {
                if let Some(path) = self.choose(true).await {
                    self.open_root(path).await?;
                }
            }
            "back" => self.go_back().await?,
            "refresh" => self.refresh().await?,
            "rename" => {
                let input = gtk::Entry::builder().text(&page.path).build();
                speak_as(&input, "名前と場所");
                let layout = gtk::Box::new(Vertical, 8);
                layout.append(&input);
                let refs: Vec<String> = serde_json::from_value(
                    self.call("backlinks", json!({"path":page.path})).await?,
                )?;
                if !refs.is_empty() {
                    layout.append(&message(&format!(
                        "改名後、リンクの更新案を確認できます。参照元 {} 件\n{}",
                        refs.len(),
                        refs.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
                    )));
                }
                if self.ask("名前・場所を変更", &layout, "保存", "").await
                    != gtk::ResponseType::Accept
                {
                    return Ok(());
                }
                let mut to = input.text().trim().to_owned();
                if !to.ends_with(".md") {
                    to.push_str(".md")
                }
                if to == page.path {
                    return Ok(());
                }
                let mut saved = if page.version.is_empty() {
                    self.call("save", json!({"path":to,"text":page.text,"version":""}))
                        .await?
                } else {
                    self.call(
                        "rename",
                        json!({"path":page.path,"version":page.version,"to":to,"suggestLinks":true}),
                    )
                    .await?
                };
                self.config.borrow_mut().tabs.retain(|p| p != &page.path);
                for point in self.previous.borrow_mut().iter_mut() {
                    if point.path == page.path {
                        point.path.clone_from(&to);
                    }
                    if point.result.as_deref() == Some(&page.path) {
                        point.result = Some(to.clone());
                    }
                }
                let proposals = saved["proposals"].take();
                let skipped = saved["skipped"].as_array().map_or(0, Vec::len);
                self.load(serde_json::from_value(saved)?, pos);
                self.remember()?;
                if proposals.as_array().is_some_and(|items| !items.is_empty()) {
                    self.review_changes(false, Some(proposals)).await?;
                }
                if skipped > 0 {
                    self.report(&format!(
                        "更新できない参照元が {skipped} 件あります。リンクを確認してください。"
                    ));
                }
                self.spawn(|ui| async move { ui.refresh().await });
            }
            "delete" | "close-tab" => {
                if name == "delete" && !page.version.is_empty() {
                    if !self
                        .confirm("他の端末にも削除を反映します", &page.path, "削除")
                        .await
                    {
                        return Ok(());
                    }
                    self.call("delete", json!({"path":page.path,"version":page.version}))
                        .await?;
                    self.spawn(|ui| async move { ui.refresh().await });
                }
                self.config.borrow_mut().tabs.retain(|p| p != &page.path);
                let tabs = self.config.borrow().tabs.clone();
                let mut next = None;
                for path in tabs.into_iter().rev() {
                    if !self.lacks(&path).await {
                        next = Some(path);
                        break;
                    }
                }
                match next {
                    Some(path) => self.load(self.read(&path).await?, 0),
                    None => self.load(Page::blank(), 0),
                }
            }
            "attach" if self.mode.get() == Mode::Read => {
                self.report("編集に切り替えてから添付してください。")
            }
            "attach" => {
                if let Some(path) = self.choose(false).await {
                    let filename = path
                        .file_name()
                        .context("ファイル名がありません")?
                        .to_string_lossy()
                        .to_string();
                    let body = gio::spawn_blocking(move || -> Result<String> {
                        ensure!(
                            path.metadata()?.len() <= 50 * 1024 * 1024,
                            "50 MiB 以下のファイルを選んでください"
                        );
                        Ok(base64::engine::general_purpose::STANDARD.encode(std::fs::read(path)?))
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!("添付を読み込めません"))??;
                    let dest = format!("添付/{filename}");
                    self.call("attach", json!({"path":dest,"base64":body}))
                        .await?;
                    self.text.insert_at_cursor(&format!("![[{dest}]]"));
                }
            }
            "recovery" => self.recovery().await?,
            "missing" => {
                let paths: Vec<String> =
                    serde_json::from_value(self.call("missingNotes", json!({})).await?)?;
                if let Some(i) = self.pick("削除・移動前のノートを復元", paths.clone()).await
                {
                    let path = &paths[i];
                    let preview = self.call("missingNote", json!({"path":path})).await?;
                    let body = viewer("この端末に残る版", preview["text"].as_str().unwrap(), false);
                    let saved = match self.ask(path, &body, "元の場所に復元", "新規メモに保存").await {
                        gtk::ResponseType::Accept => self.call("restoreMissing",
                            json!({"path":path,"version":preview["version"]})).await?,
                        gtk::ResponseType::No => self.call("save",
                            json!({"path":Page::blank().path,"version":"","text":preview["text"]})).await?,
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

    pub async fn recovery(&self) -> Result<()> {
        let page = self.page.borrow().clone();
        let mut options = Vec::new();
        for kind in ["drafts", "history"] {
            let data = self.call(kind, json!({"path":page.path})).await?;
            for d in data.as_array().unwrap() {
                options.push((kind, d.clone()));
            }
        }
        let mut titles: Vec<String> = options
            .iter()
            .map(|(k, d)| {
                format!(
                    "{}   {}   {:.32}",
                    if *k == "drafts" {
                        "下書き"
                    } else {
                        "履歴"
                    },
                    d["path"].as_str().unwrap_or(&page.path),
                    d["text"].as_str().unwrap().replace('\n', " ")
                )
            })
            .collect();
        if self.config.borrow().peer.as_deref() == Some(managed::OFFICIAL) && !page.path.is_empty()
        {
            titles.push(format!("Sanukite Sync   {} の暗号化履歴を表示", page.path));
        }
        if let Some(i) = self.pick("下書き・履歴", titles).await {
            let (kind, value) = if i == options.len() {
                let Some(revision) = self.managed_revision(&page.path).await? else {
                    return Ok(());
                };
                ("official", revision)
            } else {
                options.swap_remove(i)
            };
            let body = viewer("内容", value["text"].as_str().unwrap(), false);
            if self.ask("別のノートを作成", &body, "復元", "").await == gtk::ResponseType::Accept
            {
                let saved = self
                    .call(
                        "save",
                        json!({"path":Page::blank().path,"version":"","text":value["text"]}),
                    )
                    .await?;
                if kind == "drafts" {
                    self.call("discard", json!({"id":value["id"]})).await?;
                }
                self.load(serde_json::from_value(saved)?, 0);
                self.spawn(|ui| async move { ui.refresh().await });
            }
        }
        Ok(())
    }
    async fn extensions(&self) -> Result<()> {
        let plugins = self.config.borrow().extensions.clone();
        let mut items = vec!["外部拡張フォルダーを追加".into()];
        for p in &plugins {
            items.push(p["id"].as_str().unwrap().to_string())
        }
        let Some(i) = self.pick("拡張", items).await else {
            return Ok(());
        };
        if i == 0 {
            let Some(directory) = self.choose(true).await else {
                return Ok(());
            };
            let info = self.call("install", json!({"directory":directory})).await?;
            if self
                .confirm(
                    "この Vault で拡張に権限を許可",
                    &format!(
                        "{}\n{}\n{}",
                        directory.display(),
                        info["id"],
                        info["permissions"]
                    ),
                    "許可",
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
            labels.push("無効にする".to_string());
            if let Some(index) = self.pick("コマンド", labels).await {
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
            .context("対象の範囲を選択してください。")?;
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
            let source = item["source"].as_str().context("コマンド名がありません")?;
            let panel = gtk::Box::new(Vertical, 8);
            panel.append(&message(&format!("{source}   ·   読み取り専用")));
            if items.is_empty() {
                panel.append(&message("該当する項目はありません。"));
            } else {
                let rows = items.iter().take(100).map(|row| {
                    (
                        row["title"].as_str().unwrap_or_default(),
                        row["description"].as_str().unwrap_or_default().to_owned(),
                    )
                });
                panel.append(&text_list("結果", rows, 320));
            }
            let title = if plugin.is_none() && command == "taskList" {
                "未完了タスクの一覧"
            } else {
                "拡張の結果"
            };
            let dialog = self.dialog(&format!("{title}  ·  {} 件", items.len().min(100)), &panel);
            dialog.add_button("閉じる", gtk::ResponseType::Close);
            dialog.run_future().await;
            dialog.close();
            return Ok(());
        }
        self.review_changes(false, Some(item)).await
    }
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
