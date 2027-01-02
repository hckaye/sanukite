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
    pub positions: std::collections::BTreeMap<String, TabPosition>,
    pub collapsed: std::collections::BTreeSet<String>,
    pub attachment_folder: Option<String>,
    pub edit_mode: String,
    pub os_folder: bool,
    pub peer: Option<String>,
    pub peer_target: String,
    pub extensions: Vec<Value>,
    /// Taken off the list of vaults. The rest stays for the next time it is opened.
    pub hidden: bool,
    /// It is open because the folder of the last vault is missing. The next start looks for that
    /// one again.
    #[serde(skip)]
    pub standin: bool,
    pub pinned: std::collections::BTreeSet<String>,
    /// The order of the notes, as the core names it. Empty is by name.
    pub sort: String,
    /// The list has the attachments among the notes.
    pub show_attachments: bool,
    /// New notes go beside the open one. Otherwise they go to the top of the vault.
    pub new_note_in_folder: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub(crate) struct TabPosition {
    caret: i32,
    anchor: i32,
    offset: f64,
    /// Older versions kept only the distance from the start of the note.
    #[serde(default)]
    place: Option<Spot>,
}

#[derive(Clone)]
pub(crate) struct ClosedTab {
    pub path: String,
    index: usize,
    position: Option<TabPosition>,
    pinned: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct SavedSessions {
    last: PathBuf,
    by_path: std::collections::BTreeMap<PathBuf, Session>,
    #[serde(default)]
    preferences: settings::Preferences,
    #[serde(default)]
    assistant: agents::AgentSettings,
}

impl SavedSessions {
    fn persist(&self) -> Result<()> {
        let path = Session::path()?;
        let folder = path.parent().context(t("Settings folder not found."))?;
        fs::create_dir_all(folder)?;
        let tmp = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&tmp, self)?;
        tmp.persist(path)?;
        Ok(())
    }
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

/// The pause in typing after which the text is laid out again, in milliseconds.
const RENDER: u64 = 300;
/// The least time between a key and the looks of what it wrote.
const QUICK: Duration = Duration::from_millis(12);

/// What the core says when a file is not the one that was read.
/// How long a file can be missing before its note counts as deleted.
const GONE: Duration = Duration::from_secs(2);
const CHANGED: &str = "The file changed. Compare the two versions.";

#[derive(Clone)]
pub(crate) struct ReturnPoint {
    pub path: String,
    blank: bool,
    caret: i32,
    scroll: f64,
    place: Option<Spot>,
    query: String,
    pub result: Option<String>,
    position: search::Position,
    list_scroll: f64,
}

impl Session {
    pub fn attachment_path(&self, note: &str, filename: &str) -> String {
        let folder = match self.attachment_folder.as_deref() {
            Some(".") => note.rsplit_once('/').map_or("", |(parent, _)| parent),
            Some(folder) => folder,
            None => t("Attachments"),
        };
        if folder.is_empty() {
            filename.to_string()
        } else {
            format!("{folder}/{filename}")
        }
    }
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
    pub fn load() -> (Self, settings::Preferences, agents::AgentSettings) {
        let mut saved = Self::sessions();
        let session = saved.by_path.remove(&saved.last).unwrap_or_default();
        (session, saved.preferences, saved.assistant)
    }
    pub fn save_assistant(assistant: agents::AgentSettings) -> Result<()> {
        let mut saved = Self::sessions();
        saved.assistant = assistant;
        saved.persist()
    }
    pub fn save_preferences(preferences: settings::Preferences) -> Result<()> {
        let mut saved = Self::sessions();
        saved.preferences = preferences;
        saved.persist()
    }
    /// The vaults that were opened on this device, by name.
    pub fn known() -> Vec<PathBuf> {
        let mut roots: Vec<_> = Self::sessions()
            .by_path
            .into_iter()
            .filter(|(root, session)| !session.hidden && !root.as_os_str().is_empty())
            .map(|(root, _)| root)
            .collect();
        roots.sort_by_cached_key(|root| {
            let name = root.file_name().unwrap_or_default();
            name.to_string_lossy().to_lowercase()
        });
        roots
    }
    pub fn hide(root: &Path) -> Result<()> {
        let mut saved = Self::sessions();
        if let Some(session) = saved.by_path.get_mut(root) {
            session.hidden = true;
        }
        saved.persist()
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
    /// A folder that was renamed or moved keeps its tabs, settings and sync connection.
    async fn follow(root: PathBuf) -> Result<Self> {
        if !Self::sessions().by_path.contains_key(&root) {
            for old in Ui::earlier_roots(&root).await {
                let mut saved = Self::sessions();
                if let Some(session) = saved.by_path.remove(&old) {
                    let session = Self {
                        root: root.clone(),
                        ..session
                    };
                    saved.by_path.insert(root.clone(), session);
                    saved.persist()?;
                    break;
                }
            }
        }
        Ok(Self::select(root))
    }
    fn store(&self, sidebar_widths: [i32; 2]) -> Result<()> {
        let mut saved = Self::sessions();
        saved.preferences.sidebar_widths = sidebar_widths;
        if !self.standin {
            saved.last = self.root.clone();
        }
        saved.by_path.insert(self.root.clone(), self.clone());
        saved.persist()
    }
}
impl Page {
    pub fn blank() -> Self {
        let date = glib::DateTime::now_local()
            .unwrap()
            .format("%Y-%m-%d %H%M%S-%f")
            .unwrap();
        Self {
            path: tr!("Note {0}.md", date),
            ..Default::default()
        }
    }
}

/// Whether code inside a line begins in these words and does not end there yet.
fn begins_code(line: &str) -> bool {
    let (mut open, mut rest, mut before) = (0, line, ' ');
    while let Some(at) = rest.find('`') {
        before = rest[..at].chars().next_back().unwrap_or(before);
        let tail = rest[at..].trim_start_matches('`');
        let count = rest.len() - at - tail.len();
        if open == count {
            open = 0;
        } else if open == 0 && !before.is_alphanumeric() && before != '\\' {
            open = count;
        }
        (rest, before) = (tail, '`');
    }
    open > 0
}

type Written = [Option<(std::time::SystemTime, u64)>; 2];
/// When the database of a vault was written last, and how long it is.
fn written(home: &Path) -> Written {
    ["state.sqlite", "state.sqlite-wal"].map(|name| {
        let data = fs::metadata(home.join(name)).ok()?;
        Some((data.modified().ok()?, data.len()))
    })
}

impl Ui {
    /// A note that has no file yet, at the place this vault has for new notes.
    pub fn blank(&self) -> Page {
        let mut page = Page::blank();
        let open = self.page.borrow();
        let folder = explorer::split(&open.path).0;
        if self.config.borrow().new_note_in_folder && !folder.is_empty() {
            page.path = format!("{folder}/{}", page.path);
        }
        page
    }
    pub async fn startup(&self) -> Result<()> {
        let arg = std::env::args_os().nth(1).map(PathBuf::from);
        let path = arg.unwrap_or_else(|| self.root());
        if path.is_dir() {
            return self.open_root(path, false).await;
        }
        let local = glib::home_dir().join("Sanukite");
        if !path.as_os_str().is_empty() {
            // Nothing is open meanwhile, and what is known of the missing vault stays as it is.
            self.config.replace(Session::default());
            if let Some(path) = self.find_vault(&path, &local).await {
                return self.open_root(path, false).await;
            }
        }
        fs::create_dir_all(&local)?;
        self.open_root(local.clone(), false).await?;
        self.config.borrow_mut().standin = !path.as_os_str().is_empty() && path != local;
        Ok(())
    }
    /// What someone asks for waits for a sync that began by itself.
    pub async fn after_sync(&self) -> Result<()> {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while self.syncing.get() {
            ensure!(std::time::Instant::now() < end, t("Sync in progress."));
            glib::timeout_future(Duration::from_millis(50)).await;
        }
        Ok(())
    }
    pub async fn open_root(&self, path: PathBuf, os_folder: bool) -> Result<()> {
        self.after_sync().await?;
        ensure!(
            !self.sending.get(),
            t("Stop the assistant before switching vaults.")
        );
        let root = path.canonicalize()?;
        let next = if root == self.root() {
            self.config.borrow().clone()
        } else {
            Session::follow(root.clone()).await?
        };
        // Check the local sync record before tearing down the current session.
        if os_folder {
            ensure!(
                next.peer.is_none()
                    && Self::call_at(&root, "status", json!({})).await?["linked"] == false,
                t("Disconnect this vault from its sync service first.")
            );
        }
        self.stop_agent().await?;
        self.after_sync().await?;
        // Pages, grants in use and note references belong to the Vault they were opened in.
        ensure!(
            self.close_sheets().await,
            t("A source file has unsaved changes.")
        );
        self.sources.borrow_mut().clear();
        self.directories.borrow_mut().clear();
        self.bookmarks.borrow_mut().clear();
        self.cancel_watch();
        self.reset_chat();
        self.prompt.buffer().set_text("");
        self.chat.set_visible(false);
        self.config.replace(Session {
            os_folder: os_folder || next.os_folder,
            hidden: false,
            ..next
        });
        let sort = self.config.borrow().sort.clone();
        let sort = if sort.is_empty() { "name" } else { &sort };
        self.win.change_action_state("sort", &sort.to_variant());
        let shown = self.config.borrow().show_attachments;
        self.win
            .change_action_state("attachments", &shown.to_variant());
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        self.vault_name.set_text(&name);
        speak_as(&self.vault_button, &tr!("Vault: {0}", name));
        self.previous.borrow_mut().clear();
        self.forward.borrow_mut().clear();
        self.closed.borrow_mut().clear();
        self.unread.borrow_mut().clear();
        // The note on the screen is one of the other vault.
        self.pasts.borrow_mut().clear();
        self.page.take();
        self.query.set_text("");
        self.reset_results(search::Position::default());
        self.listed.set(false);
        self.notice.hide();
        self.filenames.borrow_mut().clear();
        self.entries.borrow_mut().clear();
        *self.status.borrow_mut() = if self.config.borrow().os_folder {
            t("Saved · OS sync folder")
        } else if self.config.borrow().peer.is_some() {
            t("Checking sync")
        } else {
            t("Saved")
        }
        .into();
        let (mut path, pos, offset) = {
            let conf = self.config.borrow();
            (conf.active.clone(), conf.caret, conf.offset)
        };
        let page = if path.is_empty() {
            self.blank()
        } else {
            match self.read(&path).await {
                Ok(p) => p,
                Err(_) if self.lacks(&path).await => {
                    let page = self.follow_while_away(&path).await;
                    path = page.path.clone();
                    page
                }
                Err(error) => {
                    self.report(&self.unread(&path, error).await);
                    self.blank()
                }
            }
        };
        let written = !page.version.is_empty();
        self.load(page, pos);
        let view = self.preferences.borrow().view();
        let own = Mode::for_action(&self.config.borrow().edit_mode);
        let own = own.filter(|mode| *mode != Mode::Read);
        // Reading starts from the view for writing, which is where it leads back to.
        let writing = if view == Mode::Read { Mode::Live } else { view };
        self.set_mode(own.unwrap_or(writing));
        if view == Mode::Read && written {
            self.set_mode(Mode::Read);
        }
        self.set_editable(self.mode.get() != Mode::Read);
        self.focus_document();
        let place = self
            .config
            .borrow()
            .positions
            .get(&path)
            .and_then(|p| p.place);
        self.restore_scroll(place, offset);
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
                    ui.report_with(
                        t("There is text that was not saved."),
                        t("Review drafts"),
                        |ui| ui.dispatch("recovery"),
                    );
                }
                ui.synchronize().await?;
            }
            Ok(())
        });
        Ok(())
    }

    pub fn remember(&self) -> Result<()> {
        let mut cfg = self.config.borrow_mut();
        if cfg.root.as_os_str().is_empty() {
            return Ok(());
        }
        let page = self.page.borrow();
        // A vault in the usual view has none of its own, and follows when another one is chosen.
        let view = self.edit_mode.get();
        cfg.edit_mode = if view == self.preferences.borrow().view() {
            String::new()
        } else {
            view.action().to_string()
        };
        cfg.active = if page.version.is_empty() {
            String::new()
        } else {
            page.path.clone()
        };
        cfg.caret = self.text().cursor_position();
        cfg.offset = self.scroll_position().value();
        if !page.version.is_empty() {
            let pos = TabPosition {
                caret: cfg.caret,
                anchor: self
                    .text()
                    .iter_at_mark(&self.text().selection_bound())
                    .offset(),
                offset: cfg.offset,
                place: self.resting_place(),
            };
            cfg.positions.insert(page.path.clone(), pos);
        }
        cfg.store(self.preferences.borrow().sidebar_widths)
    }
    // GTK text is only accessed on the main thread. All consumers of one
    // revision share the same immutable snapshot, including manual saves.
    pub fn snapshot(&self) -> Arc<glib::GString> {
        self.snapshot
            .borrow_mut()
            .get_or_insert_with(|| {
                Arc::new(
                    self.text()
                        .text(&self.text().start_iter(), &self.text().end_iter(), true),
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
    pub fn open_saved(&self, page: Page) {
        let same = *self.page.borrow() == page;
        if !same && !self.page.borrow().version.is_empty() {
            self.remember_location(None);
        }
        self.query.set_text("");
        self.return_result.take();
        if self.mode.get() == Mode::Read {
            self.set_mode(self.edit_mode.get());
        }
        if !same {
            self.restore_tab(page);
        }
    }
    fn remember_location(&self, result: Option<String>) {
        self.forward.borrow_mut().clear();
        self.previous.borrow_mut().push(self.location(result));
    }
    fn location(&self, result: Option<String>) -> ReturnPoint {
        let here = self.page.borrow();
        ReturnPoint {
            path: here.path.clone(),
            blank: here.version.is_empty() && !self.dirty.get(),
            caret: self.text().cursor_position(),
            scroll: self.scroll_position().value(),
            place: self.resting_place(),
            query: self.query.text().to_string(),
            position: self.pager.position.borrow().clone(),
            list_scroll: self.pager.scroller.vadjustment().value(),
            result: result.or_else(|| self.selected_path()),
        }
    }
    pub fn outline_jump(&self, pos: i32) {
        if self.text().cursor_position() != pos {
            self.remember_location(None);
            self.jump(pos);
        }
    }
    pub async fn navigate(&self, path: &str, query: &str, heading: Option<&str>) -> Result<()> {
        let page = match self.read(path).await {
            // A tab of an earlier day, whose note another program moved or deleted since.
            Err(_)
                if self.config.borrow().tabs.contains(&path.to_owned())
                    && self.lacks(path).await =>
            {
                let Some(now) = self.whereabouts(path).await else {
                    self.close_tab(path, true).await?;
                    return Err(anyhow::anyhow!(tr!(
                        "“{0}” was deleted.",
                        explorer::note_title(path)
                    )));
                };
                self.relocate(path, &now);
                self.follow_neighbours(path, &now).await;
                self.read(&now).await?
            }
            Err(error) => bail!(self.unread(path, error).await),
            Ok(page) => page,
        };
        let matched = self.search_match(query, &page);
        self.navigate_to(page, query, heading, matched).await
    }
    pub async fn navigate_to(
        &self,
        page: Page,
        query: &str,
        heading: Option<&str>,
        matched: Option<(i32, i32)>,
    ) -> Result<()> {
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
            .map_err(|_| anyhow::anyhow!(t("Could not read the heading.")))?
        } else {
            (page, Some(matched.map_or(0, |(start, _)| start)))
        };
        let same = *self.page.borrow() == page;
        if (!same && !self.page.borrow().version.is_empty())
            || !query.is_empty()
            || heading.is_some()
        {
            self.remember_location((!query.is_empty()).then(|| page.path.clone()));
        }
        self.return_result.take();
        // The list shows the notes again. Alt+Left brings the search back.
        if !same || !query.is_empty() {
            self.query.set_text("");
        }
        if heading.is_none() && query.is_empty() && matched.is_none() {
            if !same {
                self.restore_tab(page);
            }
        } else if same {
            if let Some(pos) = pos {
                self.jump(pos);
            }
        } else {
            self.load(page, pos.unwrap_or_default());
        }
        if pos.is_none() {
            self.inform(t("Heading not found."));
        }
        if let Some((start, end)) = matched {
            self.text().select_range(
                &self.text().iter_at_offset(start),
                &self.text().iter_at_offset(end),
            );
            self.show_read_selection();
        }
        self.remember()
    }
    pub fn restore_tab(&self, page: Page) {
        let pos = self.config.borrow().positions.get(&page.path).copied();
        self.load(page, pos.map_or(0, |p| p.caret));
        let Some(pos) = pos else { return };
        if pos.caret + pos.anchor > 0 {
            let endpoint = |n: i32| {
                self.text()
                    .iter_at_offset(n.clamp(0, self.text().char_count()))
            };
            self.text()
                .select_range(&endpoint(pos.caret), &endpoint(pos.anchor));
        }
        // Someone may have read on without touching the text.
        self.restore_scroll(pos.place, pos.offset);
    }
    pub async fn switch_tab(&self, next: bool) -> Result<()> {
        let others: Vec<_> = {
            let cfg = self.config.borrow();
            let here = (cfg.tabs.iter()).position(|path| *path == self.page.borrow().path);
            let (before, after) = cfg.tabs.split_at(here.unwrap_or(0));
            let after = after.iter().skip(usize::from(here.is_some()));
            let others = after.chain(before).cloned();
            if next {
                others.collect()
            } else {
                others.rev().collect()
            }
        };
        let mut trouble = None;
        for path in others {
            // A tab whose note is gone is closed on the way there, with a word.
            if let Err(error) = self.read(&path).await
                && !self.lacks(&path).await
            {
                let words = self.unread(&path, error).await;
                trouble.get_or_insert((path, words));
                continue;
            }
            self.navigate(&path, "", None).await?;
            self.tell_passed(trouble);
            return Ok(());
        }
        trouble.map_or(Ok(()), |(_, words)| Err(anyhow::anyhow!(words)))
    }
    /// Names a note that cannot be read. When the whole vault is away, that is what matters.
    async fn unread(&self, path: &str, error: anyhow::Error) -> String {
        let reason = error.to_string();
        if reason == t(notice::LOST) || self.lacks(path).await {
            return reason;
        }
        tr!(
            "“{0}” couldn’t be opened. {1}",
            explorer::note_title(path),
            reason
        )
    }
    /// A note that was passed is told once. Whoever wants to know more chooses it.
    fn tell_passed(&self, trouble: Option<(String, String)>) {
        if let Some((path, words)) = trouble
            && self.unread.borrow_mut().insert(path)
        {
            self.inform(&words);
        }
    }
    pub async fn close_tab(&self, path: &str, remember: bool) -> Result<()> {
        if self.page.borrow().path != path {
            self.drop_tab(path, remember);
            self.update_tabs();
            return Ok(());
        }
        let candidates: Vec<_> = {
            let cfg = self.config.borrow();
            let i = cfg.tabs.iter().position(|p| p == path);
            let (before, after) = cfg.tabs.split_at(i.unwrap_or(cfg.tabs.len()));
            let after = after.iter().skip(usize::from(i.is_some()));
            after.chain(before.iter().rev()).cloned().collect()
        };
        // The tab goes together with its page. A page without a tab would get a new one from
        // whatever draws the tabs until the next note is read. One that cannot be read keeps its
        // tab, and says why when somebody chooses it.
        for next in candidates {
            if let Ok(page) = self.read(&next).await {
                self.drop_tab(path, remember);
                self.restore_tab(page);
                return Ok(());
            }
        }
        self.drop_tab(path, remember);
        self.open_blank();
        Ok(())
    }
    fn drop_tab(&self, path: &str, remember: bool) {
        let mut cfg = self.config.borrow_mut();
        let mut closed = self.closed.borrow_mut();
        closed.retain(|tab| tab.path != path);
        self.pasts.borrow_mut().retain(|past| past.path != path);
        let position = cfg.positions.remove(path);
        if let Some(index) = cfg.tabs.iter().position(|p| p == path)
            && remember
        {
            if closed.len() >= 20 {
                closed.remove(0);
            }
            closed.push(ClosedTab {
                path: path.to_owned(),
                index,
                position,
                pinned: cfg.pinned.contains(path),
            });
        }
        cfg.tabs.retain(|p| p != path);
        cfg.pinned.remove(path);
    }
    /// A note that is back gets the place of its tab again, and the one on its page.
    pub fn take_back_place(&self, path: &str) {
        let mut closed = self.closed.borrow_mut();
        let Some(at) = closed.iter().rposition(|tab| tab.path == path) else {
            return;
        };
        self.put_back(closed.remove(at));
    }
    fn put_back(&self, tab: ClosedTab) {
        let mut cfg = self.config.borrow_mut();
        if !cfg.tabs.contains(&tab.path) {
            let index = tab.index.min(cfg.tabs.len());
            cfg.tabs.insert(index, tab.path.clone());
        }
        if tab.pinned {
            cfg.pinned.insert(tab.path.clone());
        }
        if let Some(position) = tab.position {
            cfg.positions.insert(tab.path, position);
        }
    }
    pub async fn reopen_tab(&self) -> Result<()> {
        // The tab of a note that is not there waits, as its file can come back.
        let tabs = self.closed.borrow().clone();
        for tab in tabs.into_iter().rev() {
            let opened = self.config.borrow().tabs.contains(&tab.path);
            if opened || self.lacks(&tab.path).await {
                continue;
            }
            self.closed.borrow_mut().retain(|t| t.path != tab.path);
            let page = match self.read(&tab.path).await {
                Ok(page) => page,
                Err(error) => bail!(self.unread(&tab.path, error).await),
            };
            if !self.page.borrow().version.is_empty() {
                self.remember_location(None);
            }
            self.put_back(tab);
            self.restore_tab(page);
            return Ok(());
        }
        Ok(())
    }
    fn scroll_position(&self) -> gtk::Adjustment {
        if self.mode.get() == Mode::Read {
            self.read_pane.vadjustment()
        } else {
            self.source_pane.vadjustment()
        }
    }
    fn restore_scroll(&self, place: Option<Spot>, value: f64) {
        if let Some(place) = place {
            self.go_to_spot(self.mode.get() == Mode::Read, place);
            return;
        }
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
    pub async fn go_history(&self, forward: bool) -> Result<()> {
        let (from, to) = if forward {
            (&self.forward, &self.previous)
        } else {
            (&self.previous, &self.forward)
        };
        if from.borrow().is_empty() {
            return Ok(());
        }
        let (mut unread, mut trouble) = (vec![], None::<(String, String)>);
        let (point, page) = loop {
            let last = from.borrow().last().cloned();
            let Some(point) = last else {
                // With none that can be read, the whole folder may be away for a while.
                unread.reverse();
                from.replace(unread);
                let Some((_, words)) = trouble else {
                    self.inform(t("Note deleted."));
                    return Ok(());
                };
                bail!(words)
            };
            if point.blank {
                let path = point.path.clone();
                let page = Page {
                    path,
                    ..Default::default()
                };
                break (point, page);
            }
            match self.read(&point.path).await {
                Ok(page) => break (point, page),
                // Another program or device may have deleted a note since.
                Err(_) if self.lacks(&point.path).await => (),
                // One note that cannot be read does not end the way to the others.
                Err(error) => {
                    if trouble.is_none() {
                        let words = self.unread(&point.path, error).await;
                        trouble = Some((point.path.clone(), words));
                    }
                    unread.push(point);
                }
            }
            from.borrow_mut().pop();
        };
        from.borrow_mut().pop();
        to.borrow_mut().push(self.location(None));
        self.query.set_text(&point.query);
        self.reset_results(point.position);
        self.return_result.replace(point.result);
        if *self.page.borrow() == page {
            self.jump(point.caret);
        } else {
            self.load(page, point.caret);
        }
        self.tell_passed(trouble);
        self.restore_scroll(point.place, point.scroll);
        if !point.query.is_empty() {
            self.rail.set_visible(true);
        }
        self.search().await?;
        self.restore_result_scroll(point.list_scroll);
        Ok(())
    }
    pub fn jump(&self, pos: i32) {
        let iter = self
            .text()
            .iter_at_offset(pos.clamp(0, self.text().char_count()));
        self.text().place_cursor(&iter);
        self.show_spot(pos, Aim::At(0.12));
        self.focus_document();
    }
    pub fn load(&self, page: Page, caret: i32) {
        // The properties at the top are drawn as such, and the caret is in the text below them.
        let below = if caret == 0 {
            presentation::body(&page.text)
        } else {
            0
        };
        self.hide_find();
        if self.page.borrow().path != page.path {
            self.keep_page(self.mode.get());
        }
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
        self.show_text(&page);
        self.dirty.set(false);
        self.injecting.set(false);
        if self.page.borrow().path != page.path {
            self.forget_folds();
        }
        *self.page.borrow_mut() = page;
        self.forget_problem();
        self.update_tabs();
        self.jump(caret.max(below));
        if below > 0 {
            let page = self.scroll_position().page_size();
            self.show_spot(0, Aim::Below(page));
        }
        self.state.set_label(&self.status.borrow());
        self.watch_page();
        self.spawn(|ui| async move {
            ui.render().await?;
            ui.backlinks().await
        });
    }
    /// A new note that can be written in at once.
    pub fn open_blank(&self) {
        if self.mode.get() == Mode::Read {
            self.set_mode(self.edit_mode.get());
        }
        self.load(self.blank(), 0);
    }
    pub(crate) fn watch_page(&self) {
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
    }
    pub fn update_tabs(&self) {
        let page = self.page.borrow();
        if page.version.is_empty() {
            self.mentions.expander.set_expanded(false);
        }
        self.mentions.expander.set_visible(!page.version.is_empty());
        let title = if page.version.is_empty() {
            t("Untitled")
        } else {
            &page.path
        };
        let (folder, name) = title.rsplit_once('/').unwrap_or(("", title));
        let mut line = String::new();
        for part in folder.split('/').filter(|part| !part.is_empty()) {
            line.push_str(part);
            line.push_str(" / ");
        }
        line.push_str(name.strip_suffix(".md").unwrap_or(name));
        self.path_label.set_text(&line);
        self.win.set_title(Some(&format!("{title}  ·  Sanukite")));
        clear(&self.tabs);
        let mut cfg = self.config.borrow_mut();
        if !page.version.is_empty() && !cfg.tabs.contains(&page.path) {
            cfg.tabs.push(page.path.clone());
        }
        Self::sort_tabs(&mut cfg);
        for path in cfg.tabs.iter().cloned() {
            let label = Path::new(&path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy();
            let open = path == page.path;
            let tab = gtk::Box::new(Horizontal, 0);
            tab.add_css_class("tab");
            let b = button("", &path);
            let title = caption(&label);
            title.set_max_width_chars(24);
            b.set_child(Some(&title));
            speak_as(&b, &label);
            tab.append(&b);
            let close = icon_button(Icon::Close, &tr!("Close {0}", label));
            let ui = self.clone();
            let to_close = path.clone();
            close.connect_clicked(move |_| {
                let path = to_close.clone();
                ui.transition(move |ui| async move {
                    ui.close_tab(&path, true).await?;
                    ui.remember()
                });
            });
            // A tab with a fixed place closes from its menu, not by a slip of the hand.
            if cfg.pinned.contains(&path) {
                tab.prepend(&icon(Icon::Pin));
                tab.add_css_class("pinned");
            } else {
                tab.append(&close);
            }
            self.tab_menu(&tab, &path);
            if open {
                tab.add_css_class("active");
                self.show_active_tab();
            }
            let middle = gtk::GestureClick::new();
            middle.set_button(gdk::BUTTON_MIDDLE);
            middle.set_propagation_phase(gtk::PropagationPhase::Capture);
            let ui = self.clone();
            let to_close = path.clone();
            middle.connect_pressed(move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let path = to_close.clone();
                ui.transition(move |ui| async move {
                    ui.close_tab(&path, true).await?;
                    ui.remember()
                });
            });
            tab.add_controller(middle);
            let ui = self.clone();
            b.connect_clicked(move |_| ui.go(path.clone(), String::new()));
            self.tabs.append(&tab);
            // More tabs than fit are scrolled, not squeezed to nothing.
            let least = match (self.spare[0].is_visible(), open) {
                (true, true) => 20,
                (true, false) => 12,
                (false, true) => 13,
                (false, false) => 8,
            };
            title.set_width_chars(least);
            let (narrow, whole, ..) = title.measure(Horizontal, -1);
            if whole <= narrow {
                title.set_width_chars(-1);
                title.set_ellipsize(gtk::pango::EllipsizeMode::None);
            }
        }
        if page.version.is_empty() {
            let tab = gtk::Box::new(Horizontal, 0);
            tab.add_css_class("tab");
            tab.add_css_class("active");
            let title = caption(t("Untitled"));
            title.add_css_class("untitled");
            title.set_ellipsize(gtk::pango::EllipsizeMode::None);
            tab.append(&title);
            if !cfg.tabs.is_empty() {
                let close = icon_button(Icon::Close, &tr!("Close {0}", t("Untitled")));
                let ui = self.clone();
                close.connect_clicked(move |_| ui.dispatch("close-tab"));
                tab.append(&close);
            }
            self.tabs.append(&tab);
            self.show_active_tab();
        }
        drop(cfg);
        drop(page);
        self.mark_open();
    }
    /// Marks the open note in the list.
    pub fn mark_open(&self) {
        let found = self.return_result.borrow().clone();
        let path = found.unwrap_or_else(|| self.page.borrow().path.clone());
        self.select_path(&path);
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
                use gio::FileMonitorEvent::{
                    ChangesDoneHint, Created, Deleted, MovedIn, MovedOut, Renamed,
                };
                let names = [Some(file), other];
                let shown = || {
                    let mut names = names.iter().copied().flatten();
                    names.any(|file| file.path().is_some_and(|path| ui.embeds(&path)))
                };
                if matches!(event, Created | Deleted | MovedIn | MovedOut | Renamed)
                    || event == ChangesDoneHint && shown()
                {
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
                let changed = ui.arrivals.take();
                if ui.list_is_old(&changed) {
                    ui.spawn(|ui| async move { ui.refresh().await });
                } else if changed.iter().any(|path| ui.embeds(path)) {
                    ui.refresh_embeds();
                    ui.renew_live();
                }
            },
        )));
    }
    /// Whether the open note shows this picture, or this note inside of it.
    fn embeds(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        let note = name.strip_suffix(".md").unwrap_or(name);
        let open = path.strip_prefix(self.root()).ok();
        if open.is_some_and(|open| open == Path::new(&self.page.borrow().path)) {
            return false;
        }
        self.display.borrow().links.iter().any(|link| {
            let target = link.target.split(['#', '|']).next().unwrap_or_default();
            let target = target.rsplit('/').next().unwrap_or_default();
            link.image && (target == name || target == note)
        })
    }
    fn list_is_old(&self, changed: &[PathBuf]) -> bool {
        let root = self.root();
        let page = self.page.borrow();
        let entries = self.entries.borrow();
        let sources = self.sources.borrow();
        let mut listed: std::collections::HashSet<&str> = entries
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
            let note = name.to_lowercase().ends_with(".md");
            if note || apps::is_source(name) || explorer::is_attachment(name) {
                listed.contains(name) != kind.is_ok_and(|kind| kind.is_file())
            } else {
                folders.contains_key(path) != kind.is_ok_and(|kind| kind.is_dir())
            }
        })
    }
    fn defer_check(&self) {
        self.check_after(Duration::from_millis(350));
    }
    fn check_after(&self, time: Duration) {
        if let Some(old) = self.external_check.take() {
            old.remove();
        }
        let ui = self.clone();
        self.external_check
            .replace(Some(glib::timeout_add_local_once(time, move || {
                ui.external_check.take();
                ui.spawn(|ui| async move { ui.check_external().await })
            })));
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
        let page: Option<Page> = match self.call("readCurrent", json!({"path":path})).await {
            Ok(found) => serde_json::from_value(found)?,
            // The core has never kept a version of it. The folder still tells that it is gone.
            Err(_) if self.lacks(&path).await => None,
            Err(error) => return Err(error),
        };
        if self.root() != root
            || self.page.borrow().path != path
            || self.page.borrow().version != version
            || page.as_ref().is_some_and(|p| p.version == version)
        {
            return Ok(());
        }
        if self.composing.get() || self.busy.get() {
            self.defer_check();
            return Ok(());
        }
        if page.is_some() {
            self.gone.take();
        } else if !self.surely_gone(&path, &version).await? {
            return Ok(());
        }
        if self.dirty.get() {
            // The save joins both texts where they differ in other lines.
            if page.is_some() && self.store(false).await.is_ok() {
                return Ok(());
            }
            self.state.set_label(t("Needs attention"));
            if page.is_some() {
                self.report_with(
                    t("Another program changed this note while you were writing. Both texts are kept."),
                    t("Review"),
                    Self::compare_versions,
                );
            } else {
                self.report_with(
                    &tr!("“{0}” was deleted.", explorer::note_title(&path)),
                    t("Save as another note…"),
                    Self::save_as_another,
                );
            }
            self.notice.unsaved.set(true);
            return Ok(());
        }
        if let Some(page) = page {
            self.renew(page);
            self.inform(t("Reloaded external changes."));
        } else {
            // Nobody asked for the note that comes now, so the next letters do not go into it.
            let wrote = self.edit.has_focus() || self.reader.has_focus();
            self.remember()?;
            self.close_tab(&path, true).await?;
            self.remember()?;
            if wrote {
                gtk::prelude::GtkWindowExt::set_focus(&self.win, gtk::Widget::NONE);
            }
            self.offer_undo(
                tr!("“{0}” was deleted.", explorer::note_title(&path)),
                "restoreMissing",
                json!({"path":path,"version":version}),
            );
            self.notice.waits_for_return();
        }
        Ok(())
    }
    /// Whether another program or device deleted the open note. A file can be gone for a moment
    /// while it is written anew, and one with another name takes the page with it.
    async fn surely_gone(&self, path: &str, version: &str) -> Result<bool> {
        let since = match &*self.gone.borrow() {
            Some((gone, since)) if gone == path => Some(since.elapsed()),
            _ => None,
        };
        if since.is_none() {
            let now = (path.to_owned(), std::time::Instant::now());
            self.gone.replace(Some(now));
        }
        if let Some(rest) = GONE.checked_sub(since.unwrap_or_default())
            && !rest.is_zero()
        {
            self.check_after(rest);
            return Ok(false);
        }
        let text = self.page.borrow().text.clone();
        let asked = json!({"path":path,"version":version,"text":text});
        let now = self.call("moved", asked).await?;
        if self.page.borrow().path != path || self.page.borrow().version != version {
            return Ok(false);
        }
        self.gone.take();
        let Some(now) = now.as_str() else {
            return Ok(true);
        };
        if now == path {
            self.defer_check();
            return Ok(false);
        }
        self.relocate(path, now);
        self.follow_neighbours(path, now).await;
        self.update_tabs();
        self.watch_page();
        self.remember()?;
        self.reload_entries(Some(now.to_owned()));
        self.inform_on_return(&tr!(
            "“{0}” is now “{1}”.",
            explorer::note_title(path),
            now.strip_suffix(".md").unwrap_or(now)
        ));
        if self.dirty.get() && self.store(false).await.is_ok() {
            // What a save that found no file left behind is in the note now.
            let drafts = self.call("drafts", json!({})).await?;
            let old = |draft: &&Value| draft["path"] == path && draft["version"] == version;
            for draft in drafts.as_array().into_iter().flatten().filter(old) {
                self.call("discard", json!({"id":draft["id"]})).await?;
            }
        }
        Ok(false)
    }
    /// Saves the note. When that fails, says why and offers to keep the text in another note.
    pub async fn save_or_tell(&self, finished: bool) -> bool {
        let Err(error) = self.store(finished).await else {
            return true;
        };
        // The check of the file tells it in better words, and follows a file with a new name.
        let page = self.page.borrow().clone();
        if !finished && !page.version.is_empty() && self.lacks(&page.path).await {
            self.defer_check();
            return false;
        }
        self.tell_unsaved(&error);
        false
    }
    pub fn tell_unsaved(&self, error: &anyhow::Error) {
        if self.composing.get() || !self.dirty.get() {
            return self.report(&error.to_string());
        }
        if error.to_string() == t(CHANGED) {
            self.report_with(&error.to_string(), t("Review"), Self::compare_versions);
            self.notice.unsaved.set(true);
        } else {
            self.report_unsaved(
                &tr!("Could not save: {0}", error),
                &error.to_string(),
                Self::save_as_another,
            );
        }
    }
    /// Shows the text that could not be saved beside the one in the file.
    fn compare_versions(&self) {
        self.lock_editor(false, |ui| async move {
            ui.keep_draft().await;
            ui.recovery().await
        });
    }
    /// Keeps the text on the screen among the drafts of this device. None where that fails too.
    pub async fn keep_draft(&self) -> Option<Page> {
        if self.composing.get() || !self.dirty.get() {
            return None;
        }
        let page = Page {
            text: self.contents(),
            ..self.page.borrow().clone()
        };
        let draft = json!({"path":page.path,"version":page.version,"text":page.text});
        self.call("draft", draft).await.ok().map(|_| page)
    }
    /// The drafts that hold this text.
    async fn drafts_of(&self, page: &Page) -> Result<Vec<Value>> {
        let drafts = self.call("drafts", json!({})).await?;
        let same = |draft: &&Value| {
            draft["path"] == page.path
                && draft["version"] == page.version
                && draft["text"] == page.text
        };
        let drafts = drafts.as_array().into_iter().flatten();
        Ok(drafts.filter(same).cloned().collect())
    }
    /// Whoever is still on a note that could not be saved goes on with text that is not saved.
    /// Whoever left it learns where the text is.
    pub async fn after_draft(&self, kept: Page, error: &anyhow::Error) -> Result<()> {
        let here = {
            let page = self.page.borrow();
            page.path == kept.path && page.version == kept.version
        };
        if here && self.contents() == kept.text {
            self.dirty.set(true);
            self.state.set_label(t("Needs attention"));
            self.tell_unsaved(error);
            return Ok(());
        }
        if self.lacks(&kept.path).await {
            self.config.borrow_mut().tabs.retain(|p| *p != kept.path);
            self.update_tabs();
        }
        // It may have become a note, or have been thrown away.
        if !self.drafts_of(&kept).await?.is_empty() {
            let words =
                t("Your text is kept as a draft on this device. It is under “Drafts and history”.");
            self.report_with(
                &format!("{}\n{words}", tr!("Could not save: {0}", error)),
                t("Review"),
                |ui| ui.dispatch("recovery"),
            );
        }
        Ok(())
    }
    /// The text on the screen becomes a note of its own.
    fn save_as_another(&self) {
        if self.busy.get() || self.composing.get() {
            return;
        }
        self.lock_editor(false, |ui| async move {
            let page = Page {
                text: ui.contents(),
                ..ui.page.borrow().clone()
            };
            let request = json!({"path":ui.blank().path,"finished":true,"text":page.text});
            let saved = ui.call("saveNew", request).await?;
            // The text is a note now. A draft of it would hold back the sync of the old note.
            for draft in ui.drafts_of(&page).await? {
                ui.call("discard", json!({"id":draft["id"]})).await?;
            }
            if ui.lacks(&page.path).await {
                ui.config.borrow_mut().tabs.retain(|p| *p != page.path);
            }
            ui.load(serde_json::from_value(saved)?, 0);
            ui.notice.hide();
            ui.refresh().await
        });
    }
    /// Saves before the window closes. Text that cannot be saved is kept as a draft or written
    /// to a folder the person chooses, so a full or lost disk does not hold the window open.
    pub async fn save_to_close(&self) -> Result<bool> {
        if self.page.borrow().path.is_empty() {
            return Ok(true);
        }
        let Err(error) = self.save().await else {
            return Ok(true);
        };
        if self.composing.get() || !self.dirty.get() {
            return Err(error);
        }
        let page = self.page.borrow().clone();
        let draft = json!({"path":page.path,"version":page.version,"text":self.contents()});
        if self.call("draft", draft).await.is_ok() {
            let kept = t(
                "Your text is kept as a draft on this device. Next time, it is under “Drafts and history”.",
            );
            return Ok(self
                .confirm(
                    t("The note could not be saved"),
                    &format!("{error}\n\n{kept}"),
                    t("Keep the draft and close"),
                )
                .await);
        }
        let lost =
            t("It could not be kept as a draft either. Choose a folder to save the text in.");
        if !self
            .confirm(
                t("The note could not be saved"),
                &format!("{error}\n\n{lost}"),
                t("Choose folder…"),
            )
            .await
        {
            return Ok(false);
        }
        let Some(folder) = self.choose(true).await else {
            return Ok(false);
        };
        let (_, name) = explorer::split(&page.path);
        let stem = name.strip_suffix(".md").unwrap_or(name);
        let mut place = folder.join(name);
        for number in 2.. {
            // An existing file is never replaced.
            match fs::File::create_new(&place) {
                Ok(mut file) => {
                    std::io::Write::write_all(&mut file, self.contents().as_bytes())?;
                    file.sync_all()?;
                    return Ok(true);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    place = folder.join(format!("{stem} {number}.md"));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(false)
    }
    pub async fn save(&self) -> Result<()> {
        self.store(true).await
    }
    /// Saves the page. A new note stays a draft until its first line is finished, which names
    /// the file. Leaving the note finishes it.
    async fn store(&self, finished: bool) -> Result<()> {
        while self.saving.get() {
            glib::timeout_future(Duration::from_millis(18)).await;
        }
        if !self.dirty.get() {
            return Ok(());
        }
        ensure!(
            !self.composing.get(),
            t("Finish composing text before saving.")
        );
        let Page {
            path,
            version,
            text: base,
        } = self.page.borrow().clone();
        let first = version.is_empty();
        let root = self.root();
        let source = self.snapshot();
        let saved = source.clone();
        let generation = self.generation.get();
        self.saving.set(true);
        // Use the same core draft + version-checked commit, without cloning
        // the previous body and serializing the new one on GTK's main loop.
        let save = move || {
            let vault = sanukite::Vault::open(&json!({"root":root}))?;
            let text = source.as_str();
            if version.is_empty() {
                return Ok((vault.save_new(&path, text, finished)?, false));
            }
            match vault.save(&path, &version, text) {
                // Another program or device wrote other lines meanwhile. Both changes stay.
                Err(error) if error.to_string() == t(CHANGED) => vault
                    .save_merged(&path, &version, &base, text)
                    .map(|saved| (saved, true))
                    .map_err(|_| error),
                saved => saved.map(|saved| (saved, false)),
            }
        };
        let result = gio::spawn_blocking(move || save().map_err(sanukite::plain)).await;
        self.saving.set(false);
        match result.map_err(|_| anyhow::anyhow!(t("Saving stopped.")))? {
            Ok((data, joined)) => {
                self.forget_problem();
                let page: Page = serde_json::from_value(data)?;
                let settled = generation == self.generation.get();
                if page.version.is_empty() {
                    let blank = page.text.trim().is_empty();
                    let status = self.status.borrow().clone();
                    self.dirty.set(!blank || !settled);
                    if settled {
                        self.state
                            .set_label(if blank { &status } else { t("Draft saved") });
                        self.finish_later();
                    }
                    return Ok(());
                }
                if joined && settled && !self.composing.get() {
                    self.renew(page);
                    self.inform(t("Reloaded external changes."));
                } else if joined {
                    // What was typed since belongs to the text that was saved. The next save joins
                    // it with the file as this one did.
                    self.page.borrow_mut().text = saved.as_str().to_owned();
                    self.schedule_edit();
                } else {
                    *self.page.borrow_mut() = page;
                    self.dirty.set(!settled);
                }
                if first {
                    self.watch_page();
                    self.update_tabs();
                    self.list_note();
                    self.show_filenames();
                    self.remember()?;
                } else if self.config.borrow().sort == "changed" {
                    self.list_note();
                    self.show_filenames();
                }
                if self.config.borrow().peer.is_some() {
                    *self.status.borrow_mut() = t("Waiting to send").into();
                    self.spawn(|ui| async move { ui.synchronize().await });
                }
                if !self.dirty.get() {
                    self.state.set_label(&self.status.borrow());
                }
                Ok(())
            }
            Err(e) => {
                self.state.set_label(t("Needs attention"));
                Err(e)
            }
        }
    }
    /// Puts the open note where it belongs among the others after it was saved.
    fn list_note(&self) {
        let path = self.page.borrow().path.clone();
        let config = self.config.borrow();
        for names in [&self.filenames, &self.entries] {
            let mut names = names.borrow_mut();
            names.retain(|name| *name != path);
            let place = match config.sort.as_str() {
                "changed" => 0,
                "nameDescending" => {
                    names.partition_point(|name| sanukite::order::compare(name, &path).is_gt())
                }
                _ => names.partition_point(|name| sanukite::order::compare(name, &path).is_lt()),
            };
            names.insert(place, path.clone());
        }
    }
    /// A new note whose first line rests gets its name without another key.
    fn finish_later(&self) {
        let ui = self.clone();
        let generation = self.generation.get();
        glib::timeout_add_local_once(Duration::from_secs(30), move || {
            if generation == ui.generation.get() && ui.dirty.get() && !ui.composing.get() {
                ui.spawn(|ui| async move {
                    ui.save_or_tell(true).await;
                    Ok(())
                });
            }
        });
    }
    pub async fn refresh(&self) -> Result<()> {
        let root = self.root();
        // Before the list is read, so that a file that arrives in between is not missed.
        self.watch_folders().await;
        if root != self.root() {
            return Ok(());
        }
        let sort = self.config.borrow().sort.clone();
        let sort = if sort.is_empty() { "name" } else { &sort };
        let wanted = json!({"sort":sort, "includeAttachments":true});
        let entries: Vec<String> = serde_json::from_value(self.call("list", wanted).await?)?;
        if root != self.root() {
            return Ok(());
        }
        let sources = self.call("sourceList", json!({})).await?;
        if root != self.root() {
            return Ok(());
        }
        let directories = self.call("folders", json!({"sort":sort})).await?;
        if root != self.root() {
            return Ok(());
        }
        let bookmarks = self.call("bookmarks", json!({})).await?;
        if root != self.root() {
            return Ok(());
        }
        self.bookmarks.replace(serde_json::from_value(bookmarks)?);
        let notes = entries.iter().filter(|path| !explorer::is_attachment(path));
        self.filenames.replace(notes.cloned().collect());
        self.entries.replace(entries);
        self.forget_lost_tabs();
        self.directories
            .replace(serde_json::from_value(directories)?);
        self.sources.replace(serde_json::from_value(sources)?);
        self.listed.set(true);
        self.show_filenames();
        self.update_tabs();
        self.call("index", json!({})).await?;
        if root == self.root() {
            self.refresh_embeds();
            self.renew_live();
            if !self.query.text().trim().is_empty() {
                self.search().await?;
            }
            self.backlinks().await?;
            self.check_links().await?;
            self.count_proposals().await?;
        }
        Ok(())
    }
    /// The tab of a note that another program or device deleted goes, and one that it moved goes
    /// along. Like the open note, which has a check of its own, each gets a moment to come back.
    fn forget_lost_tabs(&self) {
        let lost: Vec<String> = {
            let names = self.filenames.borrow();
            if names.is_empty() {
                return;
            }
            let known: std::collections::HashSet<&String> = names.iter().collect();
            let page = self.page.borrow();
            let open = &page.path;
            // Nothing tells of a file whose folder got another name.
            if !page.version.is_empty() && !known.contains(open) {
                self.defer_check();
            }
            let tabs = &self.config.borrow().tabs;
            let missing = |tab: &&String| {
                *tab != open && !known.contains(tab) && tab.to_lowercase().ends_with(".md")
            };
            tabs.iter().filter(missing).cloned().collect()
        };
        let mut since = self.missed.borrow_mut();
        since.retain(|path, _| lost.contains(path));
        let before = since.len();
        for path in lost {
            since.entry(path).or_insert_with(std::time::Instant::now);
        }
        if since.len() == before {
            return;
        }
        let ui = self.clone();
        // The open note goes first, as it tells where its folder went.
        glib::timeout_add_local_once(GONE * 2, move || {
            ui.spawn(|ui| async move { ui.settle_lost_tabs().await });
        });
    }
    async fn settle_lost_tabs(&self) -> Result<()> {
        let root = self.root();
        let due: Vec<String> = {
            let mut since = self.missed.borrow_mut();
            let due = since.iter().filter(|(_, at)| at.elapsed() >= GONE);
            let due: Vec<String> = due.map(|(path, _)| path.clone()).collect();
            since.retain(|path, _| !due.contains(path));
            due
        };
        for path in &due {
            if self.lacks(path).await
                && let Some(now) = self.whereabouts(path).await
                && self.root() == root
                && self.page.borrow().path != *path
            {
                self.relocate(path, &now);
                self.follow_neighbours(path, &now).await;
            }
        }
        for path in &due {
            let waits = self.config.borrow().tabs.contains(path);
            let open = self.page.borrow().path == *path;
            if waits && !open && self.lacks(path).await && self.root() == root {
                self.close_tab(path, true).await?;
            }
        }
        if self.root() != root {
            return Ok(());
        }
        self.update_tabs();
        self.remember()
    }
    /// Where a note is now that is missing at its path, by the last text that is known of it.
    async fn whereabouts(&self, path: &str) -> Option<String> {
        let mut asked = vec![];
        if let Ok(last) = self.call("missingNote", json!({"path":path})).await {
            asked.push(json!({"path":path,"version":last["version"],"text":last["text"]}));
        }
        // The index knows what a note held that was never changed here.
        asked.push(json!({"path":path,"version":""}));
        for asked in asked {
            let now = self.call("moved", asked).await.ok()?;
            if let Some(now) = now.as_str().filter(|now| *now != path) {
                return Some(now.to_owned());
            }
        }
        None
    }
    /// The last open note is not there at the start: the same note under its new name, or else the
    /// one in the next tab, or a blank one.
    async fn follow_while_away(&self, path: &str) -> Page {
        if let Some(now) = self.whereabouts(path).await
            && let Ok(page) = self.read(&now).await
        {
            self.relocate(path, &now);
            self.follow_neighbours(path, &now).await;
            self.inform_on_return(&tr!(
                "“{0}” is now “{1}”.",
                explorer::note_title(path),
                now.strip_suffix(".md").unwrap_or(&now)
            ));
            return page;
        }
        self.inform_on_return(&tr!("“{0}” was deleted.", explorer::note_title(path)));
        let tabs = self.config.borrow().tabs.clone();
        self.config.borrow_mut().tabs.retain(|tab| tab != path);
        for tab in tabs.iter().filter(|tab| *tab != path) {
            if let Ok(page) = self.read(tab).await {
                return page;
            }
        }
        self.blank()
    }
    /// A note went from one folder to another, as its folder got a new name. The tabs of the notes
    /// beside it go along when their files did.
    async fn follow_neighbours(&self, path: &str, to: &str) {
        let Some((from, _)) = explorer::folders_of_move(path, to) else {
            return;
        };
        let tabs = self.config.borrow().tabs.clone();
        for tab in tabs {
            let rest = tab
                .strip_prefix(&from)
                .filter(|rest| from.is_empty() || rest.starts_with('/'));
            if rest.is_some()
                && tab != to
                && self.lacks(&tab).await
                && let Some(next) = self.whereabouts(&tab).await
            {
                self.missed.borrow_mut().remove(&tab);
                self.relocate(&tab, &next);
            }
        }
    }
    /// An AI tool in a terminal proposes changes without a word to this window. Its database tells
    /// by the time of its files, so that nothing is read while nothing happens.
    pub fn watch_proposals(&self) {
        // Of which vault, where its database is, and its time.
        let seen: Rc<RefCell<(PathBuf, PathBuf, Written)>> = Default::default();
        let asking = Rc::new(Cell::new(false));
        let ui = self.clone();
        glib::timeout_add_seconds_local(3, move || {
            if ui.close.get() {
                return glib::ControlFlow::Break;
            }
            if asking.replace(true) {
                return glib::ControlFlow::Continue;
            }
            let (seen, asking) = (seen.clone(), asking.clone());
            ui.spawn(move |ui| async move {
                let (root, known) = (ui.root(), seen.borrow().clone());
                let home = if known.0 == root {
                    known.1
                } else {
                    let root = root.clone();
                    let open = move || sanukite::Vault::open(&json!({"root":root}));
                    let state = move || open().map(|vault| vault.state).unwrap_or_default();
                    gio::spawn_blocking(state).await.unwrap_or_default()
                };
                let written = || {
                    let home = home.clone();
                    async { gio::spawn_blocking(move || written(&home)).await }
                };
                let now = written().await.unwrap_or_default();
                if known.0 != root || known.2 != now {
                    let _ = ui.count_proposals().await;
                    // The count itself can touch the files.
                    let now = written().await.unwrap_or_default();
                    seen.replace((root, home, now));
                }
                asking.set(false);
                Ok(())
            });
            glib::ControlFlow::Continue
        });
    }
    /// How many proposals wait for a decision stands on their button.
    pub async fn count_proposals(&self) -> Result<()> {
        let root = self.root();
        let waiting = self.call("proposals", json!({})).await?;
        if root == self.root() {
            let count = waiting.as_array().map_or(0, Vec::len);
            self.badge.set_text(&count.to_string());
            self.badge.set_visible(count > 0);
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
        if self.can_edit() {
            self.replace_selection(value);
        }
    }
    pub fn replace_selection(&self, value: &str) {
        self.set_editable(true);
        self.text().begin_user_action();
        self.text().delete_selection(true, true);
        self.text().insert_at_cursor(value);
        self.text().end_user_action();
        self.edit.grab_focus();
    }
    /// Puts the brackets of a link around the selection, or takes them away.
    pub fn wrap_link(&self) {
        let (true, Some((start, end))) = (self.can_edit(), self.text().selection_bounds()) else {
            return;
        };
        let name = self.text().text(&start, &end, true);
        let (mut from, mut to) = (start, end);
        let linked = from.backward_chars(2)
            && to.forward_chars(2) | to.is_end()
            && self.text().text(&from, &start, true) == "[["
            && self.text().text(&end, &to, true) == "]]";
        if linked {
            self.text().select_range(&from, &to);
            self.replace_selection(&name);
        } else {
            self.replace_selection(&format!("[[{name}]]"));
        }
        // The caret is behind what was written.
        let caret = self.text().cursor_position() - if linked { 0 } else { 2 };
        let length = name.chars().count() as i32;
        self.text().select_range(
            &self.text().iter_at_offset(caret),
            &self.text().iter_at_offset(caret - length),
        );
    }
    /// Ctrl with 1 to 8 opens the tab of that number, and with 9 the last one.
    pub fn go_to_tab(&self, number: usize) {
        let path = {
            let config = self.config.borrow();
            match number {
                9 => config.tabs.last().cloned(),
                _ => config.tabs.get(number - 1).cloned(),
            }
        };
        if let Some(path) = path.filter(|path| *path != self.page.borrow().path) {
            self.go(path, String::new());
        }
    }
    /// Gives what is typed its look without waiting for a pause. One parse is under way at a time,
    /// and the longer the last one took, the longer the next one waits.
    fn style_soon(&self) {
        if self.mode.get() != Mode::Live || self.composing.get() || self.styling.replace(true) {
            return;
        }
        let ui = self.clone();
        let wait = self
            .styled_in
            .get()
            .clamp(QUICK, Duration::from_millis(RENDER));
        glib::timeout_add_local_once(wait, move || {
            ui.spawn(|ui| async move {
                let begin = std::time::Instant::now();
                let view = ui.parsed().await;
                if let Ok(Some(view)) = view {
                    ui.present_source(view);
                }
                ui.styled_in.set(begin.elapsed());
                ui.styling.set(false);
                if ui.display.borrow().generation() != ui.generation.get() && !ui.close.get() {
                    ui.style_soon();
                }
                Ok(())
            });
        });
    }
    /// The looks of the text as it is now, or nothing when it has changed in the meantime.
    async fn parsed(&self) -> Result<Option<Presentation>> {
        let generation = self.generation.get();
        let source = self.snapshot();
        let path = self.page.borrow().path.clone();
        let view =
            gio::spawn_blocking(move || Presentation::parse(source.as_str(), &path, generation))
                .await
                .map_err(|_| anyhow::anyhow!(t("Could not parse Markdown.")))?;
        let stale = self.generation.get() != generation || self.composing.get() || self.close.get();
        Ok((!stale).then_some(view))
    }
    fn schedule_edit(&self) {
        if let Some(old) = self.debounce.take() {
            old.remove()
        }
        let ui = self.clone();
        self.debounce.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(RENDER),
            move || {
                ui.debounce.take();
                // An input method that commits its text and reports nothing more about
                // the composition has ended it.
                if ui.committed.take() {
                    ui.composing.set(false);
                }
                if !ui.composing.get() {
                    ui.spawn(|ui| async move { ui.render().await });
                    ui.save_later();
                }
            },
        )));
    }
    /// Saves now, or after the rest of the time that someone chose.
    fn save_later(&self) {
        let save = |ui: &Ui| {
            ui.spawn(|ui| async move {
                ui.save_or_tell(false).await;
                Ok(())
            });
        };
        let rest = self.preferences.borrow().save_delay.saturating_sub(RENDER);
        if rest == 0 {
            return save(self);
        }
        let ui = self.clone();
        let timer = glib::timeout_add_local_once(Duration::from_millis(rest), move || {
            ui.debounce.take();
            save(&ui);
        });
        self.debounce.replace(Some(timer));
    }
    pub fn text_changed(&self) {
        self.snapshot.take();
        if self.injecting.get() {
            return;
        }
        // Text that arrives during a composition is what the input method commits.
        if self.composing.get() {
            self.committed.set(true);
        }
        self.generation.set(self.generation.get() + 1);
        if !self.dirty.replace(true) {
            self.state.set_label(t("Editing"));
        }
        self.spell_typed();
        self.schedule_edit();
        self.style_soon();
    }
    pub fn wire_editor(&self) {
        self.wire_display();
        self.wire_buffer(&self.text());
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
        let focus = gtk::EventControllerFocus::new();
        let ui = self.clone();
        focus.connect_leave(move |_| {
            ui.hide_suggestions();
        });
        self.edit.add_controller(focus);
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
        let b = button("", title);
        b.set_child(Some(&caption(title)));
        let ui = self.clone();
        b.connect_clicked(move |_| action(ui.clone()));
        panel.append(&b);
    }
    pub async fn render(&self) -> Result<()> {
        if self.composing.get() {
            return Ok(());
        }
        let generation = self.generation.get();
        if self.display.borrow().generation() != generation {
            let Some(view) = self.parsed().await? else {
                return Ok(());
            };
            self.present_source(view);
        }
        self.spell_rested();
        self.count_soon();
        self.spawn(|ui| async move { ui.check_links().await });
        self.suggest(generation).await
    }
    /// Escape closes the list for as long as the same link or tag is typed.
    pub fn decline_suggestions(&self) -> bool {
        let begins = |choices: &Completion| choices.caret - choices.typed;
        let begins = self.completion.borrow().as_ref().map(begins);
        self.declined.set(begins);
        self.hide_suggestions()
    }
    pub fn hide_suggestions(&self) -> bool {
        self.candidates.popdown();
        clear(&self.suggestions);
        self.completion.take().is_some()
    }
    // The core ranks notes, aliases and headings of any note identically on every OS.
    async fn suggest(&self, generation: u64) -> Result<()> {
        // The candidates of the letters before stay until the next ones are there.
        let caret = self.text().cursor_position();
        let mut prior = self.text().iter_at_offset(caret);
        prior.backward_chars(140);
        let prefix = self
            .text()
            .text(&prior, &self.text().iter_at_offset(caret), false);
        let mut line = self.text().iter_at_offset(caret);
        line.set_line_offset(0);
        while matches!(line.char(), ' ' | '>') && line.forward_char() {}
        let table = line.char() == '|' || self.in_table();
        let words = prefix.rsplit('\n').next().unwrap_or_default();
        let link = (words.rsplit_once("[["))
            .filter(|(_, value)| !value.contains([']', '[', '|']))
            .map(|(_, value)| value);
        let next = self.text().iter_at_offset(caret).char();
        let tag = words
            .rsplit_once('#')
            .map(|(_, value)| value)
            .filter(|tag| {
                let inside = next.is_alphanumeric() || matches!(next, '_' | '-' | '/');
                link.is_none() && !inside && !tag.is_empty() && !tag.contains(char::is_whitespace)
            });
        let Some(value) = link.or(tag) else {
            self.declined.take();
            self.hide_suggestions();
            return Ok(());
        };
        let begins = caret - value.chars().count() as i32;
        let declined = self.declined.get() == Some(begins);
        if !declined {
            self.declined.take();
        }
        if declined
            || self.mode.get() == Mode::Read
            || self.text().has_selection()
            || self.in_code()
            || begins_code(words)
        {
            self.hide_suggestions();
            return Ok(());
        }
        let path = self.page.borrow().path.clone();
        let source = self.snapshot();
        let found = if link.is_some() {
            let mut request = json!({"query":value,"path":path,"limit":8,"table":table});
            // Headings of the edited note come from unsaved text. A very long note uses its saved
            // copy.
            if source.len() <= 600_000 {
                request["text"] = json!(source.as_str());
            }
            self.call("linkCandidates", request).await?
        } else {
            let mut request = json!({"line":words,"path":path,"limit":8});
            if source.len() <= 600_000 {
                request["text"] = json!(source.as_str());
            }
            let found = self.call("tagCandidates", request).await?;
            let tags = found["tags"].as_array().into_iter().flatten();
            let row = |found: &Value| {
                let tag = found["tag"].as_str()?;
                let count = found["count"].as_i64()?.to_string();
                Some(json!({"insert":tag,"label":format!("#{tag}"),"detail":count}))
            };
            tags.filter_map(row).collect()
        };
        if self.generation.get() != generation
            || self.text().cursor_position() != caret
            || self.composing.get()
            || self.text().has_selection()
            || self.mode.get() == Mode::Read
            || self.declined.get() == Some(begins)
        {
            // Another key asks again.
            return Ok(());
        }
        self.completion.take();
        clear(&self.suggestions);
        let mut choices = Completion {
            generation,
            caret,
            typed: caret - begins,
            link: link.is_some(),
            entries: Vec::new(),
            selected: 0,
        };
        let mut found: Vec<Value> = serde_json::from_value(found)?;
        let typed = value.trim();
        if link.is_some() && found.is_empty() && !typed.is_empty() && !typed.contains('#') {
            // A link can come before its note. A click on it makes the note.
            let label = tr!("Link to a new note: {0}", typed);
            found.push(json!({"insert":typed, "label":label}));
        }
        for item in &found {
            let (Some(insert), Some(label)) = (item["insert"].as_str(), item["label"].as_str())
            else {
                continue;
            };
            let index = choices.entries.len();
            let spoken = if link.is_some() { insert } else { label };
            let b = button("", spoken);
            speak_as(&b, spoken);
            b.set_focusable(false);
            let row = gtk::Box::new(Horizontal, 14);
            let name = caption(label);
            name.set_hexpand(true);
            name.set_max_width_chars(34);
            row.append(&name);
            // The folder or the note tells candidates of the same name apart.
            if let Some(detail) = item["detail"].as_str().filter(|s| !s.is_empty()) {
                let place = caption(detail);
                place.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                place.set_max_width_chars(24);
                place.add_css_class("dim-label");
                row.append(&place);
            }
            b.set_child(Some(&row));
            let ui = self.clone();
            b.connect_clicked(move |_| {
                ui.complete(Some(index));
            });
            self.suggestions.append(&b);
            choices.entries.push((b, insert.to_string()));
        }
        if let Some((first, _)) = choices.entries.first() {
            first.add_css_class("completion-active");
            notice::announce(first, &choices.entries[0].1, false);
            self.completion.replace(Some(choices));
            self.place_suggestions();
        } else {
            self.candidates.popdown();
        }
        Ok(())
    }

    // Below the brackets, so that the list stays in place while the name is typed.
    pub fn place_suggestions(&self) {
        let Some(at) = self
            .completion
            .borrow()
            .as_ref()
            .map(|choices| choices.caret - choices.typed)
        else {
            return;
        };
        let line = |offset| self.edit.iter_location(&self.text().iter_at_offset(offset));
        let (start, caret) = (line(at), line(self.text().cursor_position()));
        // A name that wrapped continues at the start of the next line.
        let x = if start.y() == caret.y() {
            start.x()
        } else {
            caret.x()
        };
        let (x, y) = self
            .edit
            .buffer_to_window_coords(gtk::TextWindowType::Widget, x, caret.y());
        if y + caret.height() < 0 || y > self.edit.height() {
            self.candidates.popdown();
            return;
        }
        self.candidates
            .set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, caret.height())));
        self.candidates.popup();
        self.candidates.present();
    }

    pub fn step_completion(&self, down: bool) -> bool {
        let mut selection = self.completion.borrow_mut();
        let Some(choices) = selection.as_mut().filter(|c| c.current(self)) else {
            return false;
        };
        choices.entries[choices.selected]
            .0
            .remove_css_class("completion-active");
        let len = choices.entries.len();
        choices.selected = (choices.selected + if down { 1 } else { len - 1 }) % len;
        choices.entries[choices.selected]
            .0
            .add_css_class("completion-active");
        let (row, name) = &choices.entries[choices.selected];
        notice::announce(row, name, true);
        true
    }
    // False when the text or the caret moved after the candidates were computed.
    pub fn complete(&self, index: Option<usize>) -> bool {
        let Some(choice) = self.completion.take() else {
            return false;
        };
        self.candidates.popdown();
        clear(&self.suggestions);
        if !choice.current(self) {
            return false;
        }
        let insert = &choice.entries[index.unwrap_or(choice.selected)].1;
        let mut end = self.text().iter_at_offset(choice.caret);
        let suffix = if !choice.link || matches!(end.char(), '|' | '#') {
            ""
        } else {
            for _ in 0..2 {
                if end.char() == ']' {
                    end.forward_char();
                }
            }
            "]]"
        };
        self.text().select_range(
            &self.text().iter_at_offset(choice.caret - choice.typed),
            &end,
        );
        self.insert(&format!("{insert}{suffix}"));
        true
    }
}

pub(crate) struct Completion {
    generation: u64,
    caret: i32,
    typed: i32,
    /// Names after brackets, which close behind the name. The others are tags.
    link: bool,
    entries: Vec<(gtk::Button, String)>,
    selected: usize,
}

impl Completion {
    /// Whether they are for the text as it is.
    pub fn belongs(&self, ui: &Ui) -> bool {
        ui.generation.get() == self.generation
    }
    pub fn current(&self, ui: &Ui) -> bool {
        self.belongs(ui)
            && ui.text().cursor_position() == self.caret
            && !ui.text().has_selection()
            && ui.can_edit()
    }
}

#[cfg(test)]
mod tests {
    use super::begins_code;

    #[test]
    fn brackets_after_an_open_backtick_are_code() {
        for (line, code) in [
            ("a `m = [[", true),
            ("a `b` [[", false),
            ("``x ` [[", true),
            ("don`t [[", false),
            ("\\`a [[", false),
            ("`海`と`[[", false),
            ("`", true),
            ("", false),
        ] {
            assert_eq!(begins_code(line), code, "{line}");
        }
    }
}
