use super::*;
use std::{fs, sync::Arc};

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub(crate) struct Session {
    pub root: PathBuf,
    pub active: String,
    pub caret: i32,
    pub offset: f64,
    pub tabs: Vec<String>,
    pub peer: Option<String>,
    pub peer_target: String,
    pub extensions: Vec<Value>,
}

#[derive(Default, Serialize, Deserialize)]
struct SavedSessions {
    last: PathBuf,
    by_path: std::collections::BTreeMap<PathBuf, Session>,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub(crate) struct Page {
    pub path: String,
    pub text: String,
    pub version: String,
}

/// The number of folders that are watched. The kernel limits how many a user can watch.
const FOLDERS: usize = 1024;
/// The folders whose files are listed, the Vault itself first.
fn folders(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![root.to_owned()];
    let mut next = 0;
    while next < found.len() && found.len() < FOLDERS {
        for entry in fs::read_dir(&found[next]).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !entry.file_name().to_string_lossy().starts_with('.')
            {
                found.push(entry.path());
            }
        }
        next += 1;
    }
    found.truncate(FOLDERS);
    found
}

#[derive(Clone)]
pub(crate) struct ReturnPoint {
    pub path: String,
    blank: bool,
    caret: i32,
    scroll: f64,
    query: String,
    pub result: Option<String>,
    position: search::Position,
    list_scroll: f64,
}

impl Session {
    fn path() -> Result<PathBuf> {
        Ok(sanukite::state_home()?.join("desktop.json"))
    }
    fn sessions() -> SavedSessions {
        Self::path()
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    pub fn load() -> Self {
        let mut saved = Self::sessions();
        saved.by_path.remove(&saved.last).unwrap_or_default()
    }
    fn select(root: PathBuf) -> Self {
        Self::sessions()
            .by_path
            .remove(&root)
            .filter(|s| s.root == root)
            .unwrap_or_else(|| Self {
                root,
                ..Self::default()
            })
    }
    fn store(&self) -> Result<()> {
        let path = Self::path()?;
        let folder = path.parent().context("設定フォルダーがありません")?;
        fs::create_dir_all(folder)?;
        let tmp = tempfile::NamedTempFile::new_in(folder)?;
        let mut saved = Self::sessions();
        saved.last = self.root.clone();
        saved.by_path.insert(self.root.clone(), self.clone());
        serde_json::to_writer(&tmp, &saved)?;
        tmp.persist(path)?;
        Ok(())
    }
}
impl Page {
    pub fn blank() -> Self {
        let date = glib::DateTime::now_local()
            .unwrap()
            .format("%Y-%m-%d %H%M%S-%f")
            .unwrap();
        Self {
            path: format!("メモ {date}.md"),
            ..Default::default()
        }
    }
}

impl Ui {
    pub async fn startup(&self) -> Result<()> {
        let arg = std::env::args_os().nth(1).map(PathBuf::from);
        let mut path = arg.unwrap_or_else(|| self.root());
        if !path.is_dir() {
            if !path.as_os_str().is_empty() {
                self.report("前回の Vault に接続できません。ローカルのメモへ切り替えます。")
            }
            path = glib::home_dir().join("Sanukite");
            fs::create_dir_all(&path)?;
        }
        self.open_root(path).await
    }
    pub async fn open_root(&self, path: PathBuf) -> Result<()> {
        ensure!(!self.syncing.get(), "同期の終了をお待ちください");
        ensure!(
            !self.sending.get(),
            "AI の応答を停止してから切り替えてください"
        );
        self.stop_agent().await?;
        ensure!(!self.syncing.get(), "同期の終了をお待ちください");
        // Pages, grants in use and note references belong to the Vault they were opened in.
        ensure!(
            self.close_sheets().await,
            "保存していないソースがあります。"
        );
        self.sources.borrow_mut().clear();
        self.cancel_watch();
        self.reset_chat();
        self.chat.set_visible(false);
        let root = path.canonicalize()?;
        if root != self.root() {
            *self.config.borrow_mut() = Session::select(root.clone());
        }
        self.vault_button.set_label(&format!(
            "{:.17}  ▾",
            root.file_name().unwrap_or_default().to_string_lossy()
        ));
        self.previous.borrow_mut().clear();
        self.query.set_text("");
        self.reset_results(search::Position::default());
        self.filenames.borrow_mut().clear();
        *self.status.borrow_mut() = if self.config.borrow().peer.is_some() {
            "同期を確認中"
        } else {
            "端末に保存済み"
        }
        .into();
        let (path, pos, offset) = {
            let conf = self.config.borrow();
            (conf.active.clone(), conf.caret, conf.offset)
        };
        let page = if path.is_empty() {
            Page::blank()
        } else {
            match self.read(&path).await {
                Ok(p) => p,
                Err(e) => {
                    self.report(&e.to_string());
                    Page::blank()
                }
            }
        };
        self.load(page, pos);
        self.set_editable(self.mode.get() != Mode::Read);
        self.focus_document();
        self.restore_scroll(offset);
        if let Some(measurement) = measure::Measurement::begin(self) {
            self.spawn(|ui| measurement.finish(ui));
            return Ok(());
        }
        self.spawn(|ui| async move {
            let home = ui.root();
            ui.refresh().await?;
            if home == ui.root() {
                if !ui
                    .call("drafts", json!({}))
                    .await?
                    .as_array()
                    .unwrap()
                    .is_empty()
                {
                    ui.report("未保存の下書きがあります。「下書き・履歴」で確認してください。");
                }
                ui.synchronize().await?;
            }
            Ok(())
        });
        Ok(())
    }

    pub fn remember(&self) -> Result<()> {
        let mut cfg = self.config.borrow_mut();
        let page = self.page.borrow();
        cfg.active = if page.version.is_empty() {
            String::new()
        } else {
            page.path.clone()
        };
        cfg.caret = self.text.cursor_position();
        cfg.offset = self.scroll_position().value();
        cfg.store()
    }
    // GTK text is only accessed on the main thread. All consumers of one
    // revision share the same immutable snapshot, including manual saves.
    pub fn snapshot(&self) -> Arc<glib::GString> {
        self.snapshot
            .borrow_mut()
            .get_or_insert_with(|| {
                Arc::new(
                    self.text
                        .text(&self.text.start_iter(), &self.text.end_iter(), true),
                )
            })
            .clone()
    }
    pub fn contents(&self) -> String {
        self.snapshot().as_str().to_owned()
    }
    pub async fn read(&self, path: &str) -> Result<Page> {
        Ok(serde_json::from_value(
            self.call("read", json!({"path":path})).await?,
        )?)
    }
    // The file a proposal changes: a note, or a source file that may not exist yet.
    pub async fn target(&self, path: &str) -> Result<Page> {
        Ok(serde_json::from_value(
            self.call("proposalTarget", json!({"path":path})).await?,
        )?)
    }
    fn remember_location(&self, result: Option<String>) {
        let here = self.page.borrow();
        self.previous.borrow_mut().push(ReturnPoint {
            path: here.path.clone(),
            blank: here.version.is_empty() && !self.dirty.get(),
            caret: self.text.cursor_position(),
            scroll: self.scroll_position().value(),
            query: self.query.text().to_string(),
            position: self.pager.position.borrow().clone(),
            list_scroll: self.pager.scroller.vadjustment().value(),
            result: result.or_else(|| self.selected_path()),
        });
    }
    pub fn outline_jump(&self, pos: i32) {
        if self.text.cursor_position() != pos {
            self.remember_location(None);
            self.jump(pos);
        }
    }
    pub async fn navigate(&self, path: &str, query: &str, heading: Option<&str>) -> Result<()> {
        let page = self.read(path).await?;
        let (page, pos) = if let Some(heading) = heading {
            let key = sanukite::markdown::key(heading);
            gio::spawn_blocking(move || {
                let doc = sanukite::markdown::parse_at(&page.text, Some(&page.path));
                let pos = doc
                    .headings
                    .iter()
                    .find(|h| sanukite::markdown::key(&h.title) == key)
                    .map(|h| page.text[..h.start].chars().count() as i32);
                (page, pos)
            })
            .await
            .map_err(|_| anyhow::anyhow!("見出しを読み取れません"))?
        } else {
            (page, Some(0))
        };
        let same = *self.page.borrow() == page;
        if (!same && !self.page.borrow().version.is_empty())
            || !query.is_empty()
            || heading.is_some()
        {
            self.remember_location((!query.is_empty()).then(|| path.to_owned()));
        }
        self.return_result.take();
        if same {
            if let Some(pos) = pos {
                self.jump(pos);
            }
        } else {
            self.load(page, pos.unwrap_or_default());
        }
        if pos.is_none() {
            self.report("見出しが見つかりません");
        }
        if !query.trim().is_empty()
            && let Some((start, end)) = self.text.start_iter().forward_search(
                query.trim(),
                gtk::TextSearchFlags::CASE_INSENSITIVE,
                None,
            )
        {
            self.jump(start.offset());
            self.text.select_range(&start, &end);
        }
        self.remember()
    }
    fn scroll_position(&self) -> gtk::Adjustment {
        if self.mode.get() == Mode::Read {
            self.read_pane.vadjustment()
        } else {
            self.source_pane.vadjustment()
        }
    }
    fn restore_scroll(&self, value: f64) {
        let generation = self.generation.get();
        let ui = self.clone();
        glib::idle_add_local_once(move || {
            if generation == ui.generation.get() {
                ui.scroll_position().set_value(value);
            }
        });
    }
    /// Whether the folder shows its files and this one is not among them.
    pub async fn lacks(&self, path: &str) -> bool {
        let root = self.root();
        let file = root.join(path);
        gio::spawn_blocking(move || {
            fs::read_dir(root).is_ok_and(|mut names| names.next().is_some())
                && matches!(file.try_exists(), Ok(false))
        })
        .await
        .unwrap_or(false)
    }
    pub async fn go_back(&self) -> Result<()> {
        if self.previous.borrow().is_empty() {
            return Ok(());
        }
        let point = loop {
            let last = self.previous.borrow().last().cloned();
            let Some(point) = last else {
                self.report("前に開いていたノートは削除されています。");
                return Ok(());
            };
            // Another program or device may have deleted a note since.
            if point.blank || !self.lacks(&point.path).await {
                break point;
            }
            self.previous.borrow_mut().pop();
        };
        let page = if point.blank {
            Page {
                path: point.path.clone(),
                ..Default::default()
            }
        } else {
            self.read(&point.path).await?
        };
        self.previous.borrow_mut().pop();
        self.query.set_text(&point.query);
        self.reset_results(point.position);
        self.return_result.replace(point.result);
        if *self.page.borrow() == page {
            self.jump(point.caret);
        } else {
            self.load(page, point.caret);
        }
        self.restore_scroll(point.scroll);
        if !point.query.is_empty() {
            self.rail.set_visible(true);
        }
        self.search().await?;
        self.restore_result_scroll(point.list_scroll);
        Ok(())
    }
    pub fn jump(&self, pos: i32) {
        let mut iter = self
            .text
            .iter_at_offset(pos.clamp(0, self.text.char_count()));
        self.text.place_cursor(&iter);
        self.edit.scroll_to_iter(&mut iter, 0.15, false, 0.0, 0.0);
        if self.mode.get() == Mode::Read {
            self.reader.scroll_to_iter(
                &mut self
                    .reader
                    .buffer()
                    .iter_at_offset(pos.clamp(0, self.reader.buffer().char_count())),
                0.15,
                false,
                0.0,
                0.0,
            );
        }
        self.focus_document();
    }
    pub fn load(&self, page: Page, caret: i32) {
        self.injecting.set(true);
        for timer in [self.debounce.take(), self.external_check.take()]
            .into_iter()
            .flatten()
        {
            timer.remove();
        }
        self.snapshot.take();
        self.generation.set(self.generation.get() + 1);
        self.reset_display();
        self.text.set_enable_undo(false);
        self.text.set_text(&page.text);
        self.text.set_enable_undo(true);
        self.dirty.set(false);
        self.injecting.set(false);
        *self.page.borrow_mut() = page;
        self.update_tabs();
        self.jump(caret);
        self.state.set_label(&self.status.borrow());
        if let Some(m) = self.monitor.take() {
            m.cancel();
        }
        let path = self.page.borrow().path.clone();
        let file = gio::File::for_path(self.root().join(&path));
        if let Ok(monitor) =
            file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        {
            let ui = self.clone();
            monitor.connect_changed(move |_, _, _, _| ui.defer_check());
            self.monitor.replace(Some(monitor));
        }
        self.spawn(|ui| async move {
            ui.render().await?;
            ui.backlinks().await
        });
    }
    pub fn update_tabs(&self) {
        let page = self.page.borrow();
        let title = if page.version.is_empty() {
            "無題のメモ"
        } else {
            &page.path
        };
        self.path_label.set_text(title);
        self.win.set_title(Some(&format!("{title}  ·  Sanukite")));
        clear(&self.tabs);
        let mut cfg = self.config.borrow_mut();
        if !page.version.is_empty() && !cfg.tabs.contains(&page.path) {
            cfg.tabs.push(page.path.clone());
        }
        for path in cfg.tabs.iter().cloned() {
            let label = Path::new(&path).file_stem().unwrap().to_string_lossy();
            let b = button(&format!("{label:.24}"), &path);
            if path == page.path {
                b.add_css_class("active");
            }
            let ui = self.clone();
            b.connect_clicked(move |_| ui.go(path.clone(), String::new()));
            self.tabs.append(&b);
        }
        if page.version.is_empty() {
            self.tabs.append(&caption("無題のメモ"))
        }
        self.select_path(self.return_result.borrow().as_deref().unwrap_or(&page.path));
    }
    /// Notices what other programs add to the folders of the Vault and take out of them.
    async fn watch_folders(&self) {
        let root = self.root();
        let home = root.clone();
        let found = gio::spawn_blocking(move || folders(&home))
            .await
            .unwrap_or_default();
        if root != self.root() {
            return;
        }
        let mut watched = self.folders.borrow_mut();
        watched.retain(|path, monitor| {
            let kept = found.contains(path);
            if !kept {
                monitor.cancel();
            }
            kept
        });
        for path in found {
            if watched.contains_key(&path) {
                continue;
            }
            let Ok(monitor) = gio::File::for_path(&path)
                .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            let ui = self.clone();
            monitor.connect_changed(move |_, file, other, event| {
                use gio::FileMonitorEvent::{Created, Deleted, MovedIn, MovedOut, Renamed};
                if matches!(event, Created | Deleted | MovedIn | MovedOut | Renamed) {
                    let names = [Some(file), other];
                    ui.arrivals
                        .borrow_mut()
                        .extend(names.into_iter().flatten().filter_map(|file| file.path()));
                    ui.defer_listing();
                }
            });
            watched.insert(path, monitor);
        }
    }
    fn defer_listing(&self) {
        if let Some(old) = self.listing.take() {
            old.remove();
        }
        let ui = self.clone();
        self.listing.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(600),
            move || {
                ui.listing.take();
                // The client's own saves and renames are in the list by now.
                if ui.list_is_old(&ui.arrivals.take()) {
                    ui.spawn(|ui| async move { ui.refresh().await });
                }
            },
        )));
    }
    fn list_is_old(&self, changed: &[PathBuf]) -> bool {
        let root = self.root();
        let page = self.page.borrow();
        let notes = self.filenames.borrow();
        let sources = self.sources.borrow();
        let mut listed: std::collections::HashSet<&str> = notes
            .iter()
            .chain(sources.iter())
            .map(String::as_str)
            .collect();
        listed.insert(&page.path);
        let folders = self.folders.borrow();
        changed.iter().any(|path| {
            let Some(name) = path.strip_prefix(&root).ok().and_then(Path::to_str) else {
                return false;
            };
            if name.split('/').any(|part| part.starts_with('.')) {
                return false;
            }
            let kind = fs::symlink_metadata(path).map(|data| data.file_type());
            if name.to_lowercase().ends_with(".md") || apps::is_source(name) {
                listed.contains(name) != kind.is_ok_and(|kind| kind.is_file())
            } else {
                folders.contains_key(path) != kind.is_ok_and(|kind| kind.is_dir())
            }
        })
    }
    fn defer_check(&self) {
        if let Some(old) = self.external_check.take() {
            old.remove();
        }
        let ui = self.clone();
        self.external_check
            .replace(Some(glib::timeout_add_local_once(
                Duration::from_millis(350),
                move || {
                    ui.external_check.take();
                    ui.spawn(|ui| async move { ui.check_external().await })
                },
            )));
    }
    pub async fn check_external(&self) -> Result<()> {
        let (path, version) = {
            let page = self.page.borrow();
            (page.path.clone(), page.version.clone())
        };
        if version.is_empty() {
            return Ok(());
        }
        if self.busy.get() || self.saving.get() || self.composing.get() {
            self.defer_check();
            return Ok(());
        }
        let root = self.root();
        let page: Option<Page> =
            serde_json::from_value(self.call("readCurrent", json!({"path":path})).await?)?;
        if self.root() != root
            || self.page.borrow().path != path
            || self.page.borrow().version != version
            || page.as_ref().is_some_and(|p| p.version == version)
        {
            return Ok(());
        }
        if self.dirty.get() || self.composing.get() || self.busy.get() {
            self.state.set_label("要確認");
            self.report("外部で変更されました。下書きから両方の内容を回収できます。");
            return Ok(());
        }
        if let Some(page) = page {
            self.load(page, self.text.cursor_position());
            self.report("外部の変更を読み込みました。");
        } else {
            self.config.borrow_mut().tabs.retain(|p| p != &path);
            self.load(Page::blank(), 0);
            self.remember()?;
            self.report(&format!(
                "{path} は削除されました。「削除・移動前のノートを復元」から確認できます。"
            ));
        }
        Ok(())
    }
    pub async fn save(&self) -> Result<()> {
        while self.saving.get() {
            glib::timeout_future(Duration::from_millis(18)).await;
        }
        if !self.dirty.get() {
            return Ok(());
        }
        ensure!(
            !self.composing.get(),
            "入力を確定してから保存してください。"
        );
        let (path, version) = {
            let page = self.page.borrow();
            (page.path.clone(), page.version.clone())
        };
        let first = version.is_empty();
        let root = self.root();
        let source = self.snapshot();
        let generation = self.generation.get();
        self.saving.set(true);
        // Use the same core draft + version-checked commit, without cloning
        // the previous body and serializing the new one on GTK's main loop.
        let result = gio::spawn_blocking(move || {
            sanukite::Vault::open(&json!({"root":root}))?.save(&path, &version, source.as_str())
        })
        .await;
        self.saving.set(false);
        match result.map_err(|_| anyhow::anyhow!("保存処理が停止しました"))? {
            Ok(data) => {
                *self.page.borrow_mut() = serde_json::from_value(data)?;
                self.dirty.set(generation != self.generation.get());
                if first {
                    self.update_tabs();
                    self.filenames
                        .borrow_mut()
                        .push(self.page.borrow().path.clone());
                    self.show_filenames();
                    self.remember()?;
                }
                if self.config.borrow().peer.is_some() {
                    *self.status.borrow_mut() = "送信待ち".into();
                    self.spawn(|ui| async move { ui.synchronize().await });
                }
                if !self.dirty.get() {
                    self.state.set_label(&self.status.borrow());
                }
                Ok(())
            }
            Err(e) => {
                self.state.set_label("要確認");
                Err(e)
            }
        }
    }
    pub fn show_filenames(&self) {
        if !self.query.text().trim().is_empty() {
            return;
        }
        // Notes first, then HTML apps and their sources with the file extension.
        let names = self.filenames.borrow();
        let sources = self.sources.borrow();
        let items: Vec<_> = names
            .iter()
            .map(|p| p.strip_suffix(".md").unwrap_or(p))
            .chain(sources.iter().map(String::as_str))
            .collect();
        self.results.splice(0, self.results.n_items(), &items);
        self.paths
            .replace(names.iter().chain(sources.iter()).cloned().collect());
        self.select_path(&self.page.borrow().path);
    }
    pub async fn refresh(&self) -> Result<()> {
        let root = self.root();
        // Before the list is read, so that a file that arrives in between is not missed.
        self.watch_folders().await;
        if root != self.root() {
            return Ok(());
        }
        let files = self.call("list", json!({})).await?;
        if root != self.root() {
            return Ok(());
        }
        self.filenames.replace(serde_json::from_value(files)?);
        let sources = self.call("sourceList", json!({})).await?;
        if root != self.root() {
            return Ok(());
        }
        self.sources.replace(serde_json::from_value(sources)?);
        self.show_filenames();
        self.update_tabs();
        self.call("index", json!({})).await?;
        if root == self.root() {
            self.search().await?;
            self.backlinks().await?;
        }
        Ok(())
    }

    pub fn can_edit(&self) -> bool {
        !self.composing.get()
            && !self.injecting.get()
            && !self.busy.get()
            && self.mode.get() != Mode::Read
            && self.edit.is_editable()
    }
    pub fn insert(&self, value: &str) {
        if !self.can_edit() {
            return;
        }
        self.text.begin_user_action();
        self.text.delete_selection(true, true);
        self.text.insert_at_cursor(value);
        self.text.end_user_action();
        self.edit.grab_focus();
    }
    fn schedule_edit(&self) {
        if let Some(old) = self.debounce.take() {
            old.remove()
        }
        let ui = self.clone();
        self.debounce.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(320),
            move || {
                ui.debounce.take();
                // An input method that commits its text and reports nothing more about
                // the composition has ended it.
                if ui.committed.take() {
                    ui.composing.set(false);
                }
                if !ui.composing.get() {
                    ui.spawn(|ui| async move { ui.render().await });
                    ui.spawn(|ui| async move { ui.save().await });
                }
            },
        )));
    }
    pub fn wire_editor(&self) {
        self.text.set_implicit_trailing_newline(false);
        self.wire_display();
        let ui = self.clone();
        self.text.connect_changed(move |_| {
            ui.snapshot.take();
            if ui.injecting.get() {
                return;
            }
            // Text that arrives during a composition is what the input method commits.
            if ui.composing.get() {
                ui.committed.set(true);
            }
            ui.generation.set(ui.generation.get() + 1);
            if !ui.dirty.replace(true) {
                ui.state.set_label("編集中");
            }
            ui.schedule_edit();
        });
        let ui = self.clone();
        self.edit.connect_preedit_changed(move |_, s| {
            ui.committed.set(false);
            ui.composing.set(!s.is_empty());
            if s.is_empty() && ui.dirty.get() {
                ui.schedule_edit()
            } else if s.is_empty() {
                ui.schedule_styles();
            }
        });
        self.wire_search();
        let ui = self.clone();
        self.win.connect_close_request(move |_| {
            if ui.close.get() {
                return glib::Propagation::Proceed;
            }
            ui.dispatch("close");
            glib::Propagation::Stop
        });
        let ui = self.clone();
        self.win.connect_is_active_notify(move |win| {
            if win.is_active() && !ui.page.borrow().path.is_empty() {
                ui.defer_check()
            }
        });
    }
    pub(crate) fn section(&self, panel: &gtk::Box, title: &str, action: impl Fn(Ui) + 'static) {
        let b = button(&format!("{title:.22}"), title);
        b.set_halign(gtk::Align::Start);
        let ui = self.clone();
        b.connect_clicked(move |_| action(ui.clone()));
        panel.append(&b);
    }
    pub async fn backlinks(&self) -> Result<()> {
        clear(&self.back_refs);
        let path = self.page.borrow().path.clone();
        if path.is_empty() {
            return Ok(());
        }
        let links = self.call("backlinks", json!({"path":path})).await?;
        if self.page.borrow().path != path {
            return Ok(());
        }
        clear(&self.back_refs);
        for value in links.as_array().unwrap().iter().take(60) {
            let dest = value.as_str().unwrap().to_string();
            self.section(&self.back_refs, &dest.clone(), move |ui| {
                ui.go(dest.clone(), String::new())
            });
        }
        Ok(())
    }
    pub async fn render(&self) -> Result<()> {
        if self.composing.get() {
            return Ok(());
        }
        let generation = self.generation.get();
        let source = self.snapshot();
        let path = self.page.borrow().path.clone();
        let view =
            gio::spawn_blocking(move || Presentation::parse(source.as_str(), &path, generation))
                .await
                .map_err(|_| anyhow::anyhow!("Markdown を解析できません"))?;
        if self.generation.get() != generation || self.composing.get() || self.close.get() {
            return Ok(());
        }
        self.stats.set_label(&format!(
            "{} 行    ·    {} 文字",
            self.text.line_count(),
            self.text.char_count()
        ));
        self.present_source(view);
        self.suggest(generation).await
    }
    pub fn hide_suggestions(&self) -> bool {
        clear(&self.suggestions);
        self.completion.take().is_some()
    }
    // The core ranks notes, aliases and headings of any note identically on every OS.
    async fn suggest(&self, generation: u64) -> Result<()> {
        self.hide_suggestions();
        let caret = self.text.cursor_position();
        let mut prior = self.text.iter_at_offset(caret);
        prior.backward_chars(140);
        let prefix = self
            .text
            .text(&prior, &self.text.iter_at_offset(caret), false);
        let Some((_, value)) = prefix.rsplit_once("[[") else {
            return Ok(());
        };
        if self.mode.get() == Mode::Read || value.contains([']', '[', '\n', '|']) {
            return Ok(());
        }
        let source = self.snapshot();
        let mut request = json!({"query":value,"path":self.page.borrow().path,"limit":8});
        // Headings of the edited note come from unsaved text. A very long note uses its saved copy.
        if source.len() <= 600_000 {
            request["text"] = json!(source.as_str());
        }
        let found = self.call("linkCandidates", request).await?;
        if self.generation.get() != generation
            || self.text.cursor_position() != caret
            || self.composing.get()
        {
            return Ok(());
        }
        clear(&self.suggestions);
        let typed = value.chars().count() as i32;
        for item in found.as_array().into_iter().flatten() {
            let (Some(insert), Some(label)) = (item["insert"].as_str(), item["label"].as_str())
            else {
                continue;
            };
            let title = match item["detail"].as_str() {
                Some(detail) if !detail.is_empty() => format!("{label}    ·    {detail}"),
                _ => label.to_owned(),
            };
            let choice = Completion {
                generation,
                caret,
                typed,
                insert: insert.to_owned(),
            };
            let first = self.suggestions.first_child().is_none();
            let b = button(
                &format!("{title:.60}"),
                if first { "Tab で挿入" } else { insert },
            );
            b.set_halign(gtk::Align::Start);
            if first {
                self.completion.replace(Some(choice.clone()));
            }
            let ui = self.clone();
            b.connect_clicked(move |_| {
                ui.complete(&choice);
            });
            self.suggestions.append(&b);
        }
        Ok(())
    }
    // False when the text or the caret moved after the candidates were computed.
    pub fn complete(&self, choice: &Completion) -> bool {
        if self.generation.get() != choice.generation
            || self.text.cursor_position() != choice.caret
            || !self.can_edit()
        {
            return false;
        }
        self.text.select_range(
            &self.text.iter_at_offset(choice.caret - choice.typed),
            &self.text.iter_at_offset(choice.caret),
        );
        self.insert(&format!("{}]]", choice.insert));
        true
    }
}

// The first candidate of the suggestion row, accepted with Tab while it is still current.
#[derive(Clone)]
pub(crate) struct Completion {
    generation: u64,
    caret: i32,
    typed: i32,
    insert: String,
}
