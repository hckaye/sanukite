use super::*;
use base64::Engine;

/// The name of a command in the program, what it is called and the keys it comes with. Every client
/// has the same list in the same order.
pub(crate) const COMMANDS: &[(&str, &str, &str)] = &[
    ("new", "New note", "<Ctrl>n"),
    ("new-tab", "New tab", "<Ctrl>t"),
    ("new-folder", "New folder", "<Ctrl><Shift>n"),
    ("open", "Open note", "<Ctrl>o"),
    ("search", "Search notes", "<Ctrl><Shift>f"),
    ("daily-note", "Open today’s note", ""),
    ("bookmarks", "Bookmarks", ""),
    ("bookmark", "Add bookmark", ""),
    ("template", "Insert template…", ""),
    ("properties", "Properties", "<Ctrl>semicolon"),
    ("tags", "Tags", ""),
    ("graph", "Graph", ""),
    ("mentions", "Unlinked mentions", ""),
    ("find", "Find in note", "<Ctrl>f"),
    ("replace", "Replace", "<Ctrl>h"),
    ("find-next", "Next match", "F3"),
    ("find-previous", "Previous match", "<Shift>F3"),
    ("paste-plain", "Paste as plain text", "<Ctrl><Shift>v"),
    ("bold", "Bold", "<Ctrl>b"),
    ("italic", "Italic", "<Ctrl>i"),
    ("strike", "Strikethrough", "<Ctrl><Shift>x"),
    ("inline-code", "Inline code", "<Ctrl><Shift>c"),
    ("text", "Plain text", "<Ctrl><Alt>0"),
    ("heading1", "Heading 1", "<Ctrl><Alt>1"),
    ("heading2", "Heading 2", "<Ctrl><Alt>2"),
    ("heading3", "Heading 3", "<Ctrl><Alt>3"),
    ("numbers", "Numbered list", "<Ctrl><Shift>7"),
    ("bullets", "Bulleted list", "<Ctrl><Shift>8"),
    ("tasks", "Insert task", "<Ctrl><Shift>9"),
    ("quote", "Quote", ""),
    ("codeblock", "Code block", ""),
    ("table", "Table", ""),
    ("rule", "Horizontal line", ""),
    ("weblink", "Web link", "<Ctrl><Shift>k"),
    ("link", "Insert link", "<Ctrl>k"),
    ("attach", "Attach file…", ""),
    ("toggle-task", "Toggle task", "<Ctrl>l"),
    ("save", "Save", "<Ctrl>s"),
    ("rename", "Rename…", "F2"),
    ("move", "Move to…", ""),
    ("duplicate", "Duplicate", ""),
    ("copy-link", "Copy link", ""),
    ("copy-path", "Copy path", ""),
    ("reveal", "Show in file manager", ""),
    ("export-pdf", "Export as PDF…", ""),
    ("delete", "Delete…", ""),
    ("next-tab", "Next tab", "<Ctrl>Tab"),
    ("previous-tab", "Previous tab", "<Ctrl><Shift>Tab"),
    ("tab-left", "Move tab left", "<Ctrl><Shift>Page_Up"),
    ("tab-right", "Move tab right", "<Ctrl><Shift>Page_Down"),
    ("pin-tab", "Pin tab", ""),
    ("close-others", "Close other tabs", ""),
    ("tabs", "All open tabs", ""),
    ("close-tab", "Close tab", "<Ctrl>w"),
    ("reopen-tab", "Reopen closed tab", "<Ctrl><Shift>t"),
    ("back", "Back", "<Alt>Left"),
    ("forward", "Forward", "<Alt>Right"),
    ("live", "Live preview", ""),
    ("source", "Source", ""),
    ("split", "Split view", "<Ctrl><Shift>e"),
    ("read", "Reading view", ""),
    ("mode", "Toggle reading view", "<Ctrl>e"),
    ("focus", "Focus mode", "F11"),
    ("rail", "Sidebar", "<Ctrl><Shift>b"),
    ("details", "Outline and links", ""),
    ("collapse", "Collapse all", ""),
    ("expand", "Expand all", ""),
    ("larger", "Larger text", "<Ctrl>plus"),
    ("smaller", "Smaller text", "<Ctrl>minus"),
    ("default-size", "Default text size", "<Ctrl>0"),
    ("vault", "Switch vault…", "<Ctrl><Shift>o"),
    ("open-folder", "Open folder…", ""),
    ("new-vault", "New vault…", ""),
    ("export-vault", "Export vault…", ""),
    ("apps", "HTML apps and source", ""),
    ("sync", "Sync and conflicts", ""),
    ("recovery", "Drafts and history", ""),
    ("missing", "Restore deleted notes", ""),
    ("changes", "Suggested changes", ""),
    ("undo", "Approval history", ""),
    ("task-list", "Open tasks in selection", ""),
    ("list", "Convert bullets to a Markdown list", ""),
    ("line-up", "Move line up", "<Alt>Up"),
    ("line-down", "Move line down", "<Alt>Down"),
    ("row-above", "Insert row above", ""),
    ("row-below", "Insert row below", ""),
    ("row-delete", "Delete row", ""),
    ("column-before", "Insert column before", ""),
    ("column-after", "Insert column after", ""),
    ("column-delete", "Delete column", ""),
    ("align-left", "Align left", ""),
    ("align-center", "Align center", ""),
    ("align-right", "Align right", ""),
    ("extensions", "Plugins", ""),
    ("agent", "AI panel", "<Ctrl>grave"),
    ("ai-settings", "AI settings", ""),
    ("settings", "Settings", "<Ctrl>comma"),
    ("shortcuts", "Keyboard shortcuts", "<Ctrl>slash"),
    ("help", "Manual", "F1"),
    ("about", "About Sanukite", ""),
    ("refresh", "Refresh index", "F5"),
    ("close", "Quit", "<Ctrl>q"),
    ("commands", "Commands", "<Ctrl>p"),
];

/// What other programs call some of them, for whoever looks for that.
const ALSO: &[(&str, &str)] = &[
    ("open", "quick switcher クイックスイッチャー"),
    ("graph", "open graph view グラフビュー"),
    ("mode", "edit preview 編集 プレビュー"),
    ("rail", "toggle left sidebar 左"),
    (
        "details",
        "toggle right sidebar backlinks 右 サイドバー バックリンク",
    ),
    ("focus", "zen distraction 全画面"),
    ("recovery", "file recovery versions ファイル復元 版"),
    ("missing", "trash ゴミ箱 ごみ箱"),
    ("table", "insert table 表を挿入"),
    ("quote", "insert quote blockquote 引用を挿入"),
    ("codeblock", "insert code block コードを挿入"),
    ("rule", "insert line divider 区切り線を挿入"),
    ("weblink", "insert web link url リンクを挿入"),
    ("attach", "insert picture image file 画像を挿入"),
    ("numbers", "insert numbered list 番号リスト"),
    ("bullets", "insert bulleted list リストを挿入"),
    ("toggle-task", "checkbox チェックボックス"),
    ("find", "search current file ファイル内検索"),
    ("search", "search in all files 全文検索"),
    ("commands", "command palette コマンドパレット"),
    ("settings", "preferences options 環境設定"),
    (
        "sync",
        "set up sync 同期を設定 sync status 同期の状態 conflicts 競合",
    ),
    ("help", "help ヘルプ 使い方"),
];

/// The commands that wait for what is under way. The others can go on beside it.
fn takes_turns(name: &str) -> bool {
    !matches!(
        name,
        "search"
            | "tags"
            | "mentions"
            | "properties"
            | "vault"
            | "collapse"
            | "expand"
            | "rail"
            | "details"
            | "focus"
            | "larger"
            | "smaller"
            | "default-size"
            | "stop"
            | "reset"
            | "agent"
            | "apps"
            | "sync"
            | "help"
            | "about"
            | "commands"
            | "find-next"
            | "find-previous"
            | "paste-plain"
    )
}

/// How well a row of a picker fits what was typed: its whole name, the start of it or a part.
fn fit(shown: &str, whole: &str) -> u8 {
    let name = shown.split("    ").next().unwrap_or_default().trim();
    match name.find(whole) {
        _ if whole.is_empty() => 0,
        Some(0) if name.len() == whole.len() => 3,
        Some(0) => 2,
        Some(_) => 1,
        None => 0,
    }
}

impl Ui {
    pub fn install_commands(&self) {
        self.wire_text_size();
        // The menu of views marks the one that is shown.
        let view = gio::SimpleAction::new_stateful(
            "view",
            Some(glib::VariantTy::STRING),
            &self.mode.get().action().to_variant(),
        );
        let ui = self.clone();
        view.connect_activate(move |_, target| {
            let modes = [Mode::Live, Mode::Source, Mode::Split, Mode::Read];
            let wanted = target.and_then(|name| name.str());
            if let Some(mode) = modes.iter().find(|m| Some(m.action()) == wanted) {
                ui.dispatch(mode.action());
            }
        });
        self.win.add_action(&view);
        let sort = gio::SimpleAction::new_stateful(
            "sort",
            Some(glib::VariantTy::STRING),
            &"name".to_variant(),
        );
        let ui = self.clone();
        sort.connect_activate(move |action, value| {
            let Some(value) = value.and_then(|v| v.get::<String>()) else {
                return;
            };
            action.set_state(&value.to_variant());
            ui.config.borrow_mut().sort = value;
            ui.spawn(|ui| async move {
                ui.remember()?;
                ui.refresh().await
            });
        });
        self.win.add_action(&sort);
        let attachments = gio::SimpleAction::new_stateful("attachments", None, &false.to_variant());
        let ui = self.clone();
        attachments.connect_activate(move |_, _| {
            let shown = ui.config.borrow().show_attachments;
            ui.show_attachments(!shown);
        });
        self.win.add_action(&attachments);
        let emoji = gio::SimpleAction::new("emoji", None);
        let ui = self.clone();
        emoji.connect_activate(move |_, _| {
            if ui.can_edit() {
                ui.edit.grab_focus();
                ui.edit.emit_by_name::<()>("insert-emoji", &[]);
            }
        });
        self.win.add_action(&emoji);
        for &(name, ..) in COMMANDS {
            let action = gio::SimpleAction::new(name, None);
            let ui = self.clone();
            action.connect_activate(move |_, _| ui.dispatch(name));
            self.win.add_action(&action);
        }
        self.wire_keys();
    }
    pub fn dispatch(&self, name: &'static str) {
        if self.composing.get() {
            return;
        }
        if self.busy.get() && takes_turns(name) {
            self.choose_later(name);
            return;
        }
        match name {
            // A save does not change the active page. Keep the user's focus
            // if they open Search before the asynchronous write finishes.
            "save" => {
                if !self.busy.get() {
                    self.spawn(|ui| async move {
                        if ui.save_or_tell(true).await {
                            ui.remember()?;
                        }
                        Ok(())
                    });
                }
            }
            "close" => self.lock_editor(false, |ui| async move {
                let again = ui.restart.take();
                if ui.save_to_close().await? {
                    // The tabs are forgotten when they cannot be written. The window still closes.
                    let _ = ui.remember();
                    ui.command("close").await?;
                    if again {
                        std::process::Command::new(std::env::current_exe()?)
                            .arg(ui.root())
                            .spawn()?;
                    }
                }
                Ok(())
            }),
            "open" if !self.busy.get() => self.spawn(|ui| async move { ui.open_note().await }),
            "search" => self.search_selection(),
            "tags" => self.spawn(|ui| async move { ui.browse_tags().await }),
            "mentions" if self.page.borrow().version.is_empty() => {
                self.inform(t("Save the note first."))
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
            "vault" => {
                self.rail.set_visible(true);
                self.show_vaults();
            }
            "collapse" | "expand" => self.entry_action(name, String::new(), true),
            // The keys of the window come before those of the list.
            "rename" if self.in_list() && self.selected_path().is_some() => {
                let path = self.selected_path().unwrap_or_default();
                let folder = self.directories.borrow().contains(&path);
                if folder || explorer::can_change(&path) {
                    self.entry_action("rename", path, folder);
                }
            }
            // The tree has these for every note. Here they are for the open one.
            "move" | "duplicate" | "copy-link" | "copy-path" | "reveal" => {
                let path = self.page.borrow().path.clone();
                if self.page.borrow().version.is_empty() {
                    self.inform(t("Save the note first."));
                    return;
                }
                let action = match name {
                    "copy-link" => "link",
                    "copy-path" => "copy",
                    _ => name,
                };
                self.entry_action(action, path, false);
            }
            "link" if self.text().has_selection() => self.wrap_link(),
            "link" => self.insert("[["),
            "find" | "replace" => self.show_find(name == "replace"),
            "find-next" | "find-previous" => self.find_next(name == "find-next"),
            "bold" | "italic" | "strike" | "text" | "heading1" | "heading2" | "heading3"
            | "numbers" | "bullets" | "tasks" | "quote" | "codeblock" | "table" | "rule"
            | "weblink" => {
                self.format(name);
            }
            // Keys that are pressed in the list of notes are not meant for the text.
            "line-up" | "line-down" if self.in_list() => {}
            "row-above" | "row-below" | "row-delete" | "column-before" | "column-after"
            | "column-delete" | "align-left" | "align-center" | "align-right" | "line-up"
            | "line-down" => {
                if !self.format(name) && self.in_table() {
                    match name {
                        "row-delete" => self.inform(t("The heading row cannot be deleted.")),
                        "column-delete" => self.inform(t("The last column cannot be deleted.")),
                        _ => {}
                    }
                }
            }
            "paste-plain" => self.paste_plain(),
            "inline-code" => {
                self.format("code");
            }
            "larger" => self.resize_text(1),
            "smaller" => self.resize_text(-1),
            "default-size" => self.resize_text(0),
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
            "rail" => self.show_panel(&self.rail, !self.rail.is_visible()),
            "details" => self.show_panel(&self.summary, !self.summary.is_visible()),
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
                    self.show_panel(&self.rail, false);
                    self.show_panel(&self.summary, false);
                    self.show_panel(&self.chat, false);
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
            "ai-settings" if !self.busy.get() => {
                self.spawn(|ui| async move { ui.preferences_dialog("ai").await })
            }
            "settings" if !self.busy.get() => {
                self.spawn(|ui| async move { ui.preferences_dialog("appearance").await })
            }
            // Opening the queue should not commit an unrelated, unfinished edit.
            "help" => self.open_manual(),
            "shortcuts" if !self.busy.get() => {
                self.spawn(|ui| async move { ui.preferences_dialog("keys").await })
            }
            "about" => self.spawn(|ui| async move { ui.show_about().await }),
            "changes" | "undo" => self.lock_editor(false, move |ui| async move {
                ui.review_changes(name == "undo", None).await
            }),
            "commands" => self.spawn(|ui| async move {
                let keys = ui.key_names();
                if let Some(i) = ui
                    .pick(
                        t("Commands"),
                        COMMANDS
                            .iter()
                            .map(|&(id, name, _)| {
                                let path = &ui.page.borrow().path;
                                let title = match id {
                                    "bookmark" => ui.bookmark_label(path),
                                    "pin-tab" => ui.pin_label(path),
                                    _ => t(name),
                                };
                                match keys.get(id) {
                                    Some(keys) => format!("{title}    {keys}"),
                                    None => title.to_owned(),
                                }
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
    /// A key that is pressed while a note opens or is saved waits for its turn. A window over this
    /// one has the keyboard, so what is chosen below it is not meant.
    fn choose_later(&self, name: &'static str) {
        let covered = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::Window>().ok())
            .any(|window| window != self.win && window.is_modal() && window.is_visible());
        let mut chosen = self.chosen.borrow_mut();
        if !covered && chosen.len() < 8 {
            chosen.push_back((name, std::time::Instant::now()));
        }
    }
    fn go_on(&self) {
        while !self.busy.get() {
            let Some((name, at)) = self.chosen.borrow_mut().pop_front() else {
                return;
            };
            // After a long wait nobody expects it any more.
            if at.elapsed() < std::time::Duration::from_secs(5) {
                self.dispatch(name);
            }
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
        let place = self.place();
        self.edit.set_editable(false);
        self.spawn(move |ui| async move {
            let result = async {
                if !save_first || ui.page.borrow().path.is_empty() {
                    return action(ui.clone()).await;
                }
                let Err(error) = ui.save().await else {
                    ui.remember()?;
                    return action(ui.clone()).await;
                };
                // A text that has no place now holds nobody. It waits as a draft.
                let Some(kept) = ui.keep_draft().await else {
                    ui.tell_unsaved(&error);
                    ui.mark_open();
                    return Ok(());
                };
                ui.dirty.set(false);
                let _ = ui.remember();
                let result = action(ui.clone()).await;
                ui.after_draft(kept, &error).await?;
                result
            }
            .await;
            ui.busy.set(false);
            if result.is_err() {
                // A click on a row of the list marks it before its note is there.
                ui.mark_open();
            }
            ui.set_editable(ui.mode.get() != Mode::Read);
            if !ui.close.get() {
                ui.return_to(place);
                ui.go_on();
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
        self.close_over();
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
            _ => self.pick(t("Link target"), explorer::titles(&paths)).await,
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
        self.asked.set(self.asked.get() + 1);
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
        let accept = dialog.add_button(ok, gtk::ResponseType::Accept);
        accept.add_css_class(if [t("Delete"), t("Erase")].contains(&ok) {
            "destructive-action"
        } else {
            "suggested-action"
        });
        // A text to read takes no caret. Enter does what the question is about, unless that is final.
        if widget.is::<gtk::Label>() || widget.has_css_class("to-answer") {
            let first = if ok == t("Erase") {
                dialog.widget_for_response(gtk::ResponseType::Cancel)
            } else {
                Some(accept)
            };
            gtk::prelude::GtkWindowExt::set_focus(&dialog, first.as_ref());
        } else if widget.has_css_class("to-read") {
            // The keyboard starts on the button that changes nothing.
            let cancel = dialog.widget_for_response(gtk::ResponseType::Cancel);
            gtk::prelude::GtkWindowExt::set_focus(&dialog, cancel.as_ref());
        } else if let Some(first) = focus::first_control(widget.upcast_ref()) {
            gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&first));
        }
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
        self.pick_or_do(parent, title, options, None).await
    }
    /// The first rows can have a button that says what happens at once when one is chosen.
    async fn pick_or_do(
        &self,
        parent: &impl IsA<gtk::Window>,
        title: &str,
        options: Vec<String>,
        does: Option<(usize, &str)>,
    ) -> Option<usize> {
        if options.is_empty() {
            self.inform(t("No results"));
            return None;
        }
        let dialog = gtk::Dialog::builder()
            .title(title)
            .transient_for(parent)
            .modal(true)
            .default_width(530)
            .default_height(360)
            .build();
        self.asked.set(self.asked.get() + 1);
        dialog.add_button(t("Close"), gtk::ResponseType::Cancel);
        let body = dialog.content_area();
        let query = named(gtk::SearchEntry::new(), &tr!("Search {0}", title));
        query.set_placeholder_text(Some(t("Search")));
        body.set_spacing(8);
        body.add_css_class("picker");
        body.append(&query);
        let menu = named(gtk::ListBox::new(), title);
        for (index, entry) in options.iter().enumerate() {
            // What follows a gap, like the keys of a command or a count, stands at the other edge.
            let (name, detail) = entry.split_once("    ").unwrap_or((entry, ""));
            let line = open::line(name, detail.trim(), entry);
            menu.append(&line);
            // The keyboard is on the row around the text.
            if let Some(row) = line.parent() {
                speak_as(&row, entry);
                if let Some((_, word)) = does.filter(|(count, _)| index < *count) {
                    speak_as(&row, &format!("{entry}, {word}"));
                    let act = gtk::Button::with_label(word);
                    act.set_focusable(false);
                    act.set_valign(gtk::Align::Center);
                    act.connect_clicked(move |_| _ = row.activate());
                    line.append(&act);
                }
            }
        }
        let commands = title == t("Commands");
        // As they are compared: what a row says, and what a command is called elsewhere.
        let known: Rc<Vec<(String, String)>> = Rc::new(
            options
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let shown = open::key(entry);
                    let other = match COMMANDS.get(index).filter(|_| commands) {
                        Some((id, title, _)) => {
                            let also = ALSO.iter().find(|(name, _)| name == id);
                            let also = also.map_or("", |(_, words)| words);
                            open::key(&format!("{shown} {title} {} {also}", id.replace('-', "")))
                        }
                        None => String::new(),
                    };
                    (shown, other)
                })
                .collect(),
        );
        let (filter, rows) = (query.clone(), known.clone());
        menu.set_filter_func(move |row| {
            let (shown, other) = &rows[row.index() as usize];
            let words = open::words(&filter.text());
            open::has_all(shown, &words) || open::has_all(other, &words)
        });
        let search = menu.downgrade();
        query.connect_search_changed(move |query| {
            if let Some(list) = search.upgrade() {
                list.invalidate_filter();
                let whole = open::key(query.text().trim());
                open::choose_best(&list, |index| fit(&known[index as usize].0, &whole));
            }
        });
        open::steer(&query, &menu);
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
        let choices = scroll(&menu);
        choices.add_css_class("boxed");
        body.append(&choices);
        open::choose_first(&menu);
        dialog.run_future().await;
        dialog.close();
        answer.get()
    }
    pub async fn choose(&self, folder: bool) -> Option<PathBuf> {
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
            "new" | "new-tab" => {
                self.open_blank();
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
                    self.inform(t("No bookmarks."));
                } else if let Some(index) =
                    self.pick(t("Bookmarks"), explorer::titles(&paths)).await
                {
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
                let options = self.call("noteOptions", json!({})).await?;
                let usual = |path: &String| {
                    path.split_once('/').is_some_and(|(folder, _)| {
                        folder.eq_ignore_ascii_case("Templates") || folder == "テンプレート"
                    })
                };
                if options["templateFolder"] == ""
                    && (templates.is_empty() || !templates.iter().all(usual))
                {
                    // Without a folder every note would stand here.
                    self.inform_with(
                        t("No template folder is set."),
                        t("Choose a folder…"),
                        |ui| ui.spawn(|ui| async move { ui.preferences_dialog("daily").await }),
                    );
                } else if templates.is_empty() {
                    self.inform(t("No templates."));
                } else if let Some(index) = self
                    .pick(t("Insert template"), explorer::titles(&templates))
                    .await
                {
                    let now = glib::DateTime::now_local()?;
                    // A note without a name has none to give, though its file will.
                    let title = if self.page.borrow().version.is_empty() {
                        Default::default()
                    } else {
                        Path::new(&path)
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                    };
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
                let _ = self.flush_options();
                self.close.set(true);
                self.win.close();
            }
            "export-pdf" => self.export_pdf(None).await?,
            "export-vault" => self.export_vault().await?,
            "new-vault" => self.new_vault().await?,
            "open-folder" | "synced-folder" => {
                if let Some(path) = self.choose(true).await {
                    self.open_root(path, name == "synced-folder").await?;
                }
            }
            "back" | "forward" => self.go_history(name == "forward").await?,
            "refresh" => self.refresh().await?,
            "new-folder" => self.edit_entry(name, "", true, None).await?,
            "rename" | "delete" => self.edit_entry(name, &path, false, None).await?,
            "close-tab" => self.close_tab(&path, true).await?,
            "pin-tab" | "close-others" if self.page.borrow().version.is_empty() => {
                self.inform(t("Save the note first."))
            }
            "pin-tab" => self.pin_tab(&path)?,
            "close-others" => self.close_others(&path).await?,
            "tabs" => {
                let tabs = self.config.borrow().tabs.clone();
                let names = tabs
                    .iter()
                    .map(|tab| explorer::note_title(tab).to_owned())
                    .collect();
                if let Some(i) = self.pick(t("All open tabs"), names).await {
                    self.navigate(&tabs[i], "", None).await?;
                }
            }
            "tab-left" | "tab-right" => self.move_tab(name == "tab-right")?,
            "reopen-tab" => self.reopen_tab().await?,
            "next-tab" | "previous-tab" => self.switch_tab(name == "next-tab").await?,
            "attach" if self.mode.get() == Mode::Read => {
                self.inform(t("Switch to edit mode to attach a file."))
            }
            "attach" => self.attach_chosen().await?,
            "recovery" => self.recovery().await?,
            "missing" => {
                let folders = self.call("deletedFolders", json!({})).await?;
                let folders = folders.as_array().cloned().unwrap_or_default();
                let wanted = json!({"includeAttachments":true});
                let mut paths: Vec<String> =
                    serde_json::from_value(self.call("missingNotes", wanted).await?)?;
                // What went with a folder comes back with it.
                paths.retain(|path| !folders.iter().any(|folder| holds(folder, path)));
                let mut rows: Vec<_> = folders.iter().map(deleted_folder).collect();
                rows.extend(explorer::titles(&paths));
                let title = t("Restore deleted notes");
                let does = Some((folders.len(), t("Restore")));
                if rows.is_empty() {
                    self.inform(t(
                        "No deleted notes. The notes that you delete can be restored here.",
                    ));
                } else if let Some(i) = self.pick_or_do(&self.win, title, rows, does).await {
                    let Some(i) = i.checked_sub(folders.len()) else {
                        return self.restore_folder(&folders[i]["id"], &[], None).await;
                    };
                    let path = &paths[i];
                    let preview = self.call("missingNote", json!({"path":path})).await?;
                    let body = gtk::Box::new(Vertical, 10);
                    body.add_css_class("to-answer");
                    // An attachment has no text to show and none to save in a new note.
                    let text = preview["text"].as_str();
                    match text {
                        Some(text) => body.append(&viewer(t("Local copy"), text, false)),
                        None => {
                            let size = preview["size"].as_u64().unwrap_or_default();
                            body.append(&message(&glib::format_size(size)));
                        }
                    }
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
                        .ask(
                            path,
                            &body,
                            t("Restore to original location"),
                            text.map_or("", |_| t("Save as new note")),
                        )
                        .await;
                    if erasing.get() {
                        return self.erase_missing(path, &preview["version"]).await;
                    }
                    let saved = match answer {
                        gtk::ResponseType::Accept => self.call("restoreMissing",
                            json!({"path":path,"version":preview["version"]})).await?,
                        gtk::ResponseType::No => self.call("saveNew",
                            json!({"path":self.blank().path,"finished":true,"text":preview["text"]})).await?,
                        _ => return Ok(()),
                    };
                    // The word that it was deleted is no longer true.
                    self.notice.hide();
                    if text.is_none() {
                        self.reload_entries(Some(path.clone()));
                        return Ok(());
                    }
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
        let mut items = vec![t("Add plugin folder…").into()];
        for p in &plugins {
            items.push(p["id"].as_str().unwrap().to_string())
        }
        let Some(i) = self.pick(t("Plugins"), items).await else {
            return Ok(());
        };
        if i == 0 {
            let Some(directory) = self.choose(true).await else {
                return Ok(());
            };
            let info = self.call("install", json!({"directory":directory})).await?;
            if self
                .confirm(
                    t("Plugin permissions for this vault"),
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
            .text()
            .selection_bounds()
            .context(t("Select some text."))?;
        let to_byte = |i: &gtk::TextIter| {
            self.text()
                .text(&self.text().start_iter(), i, true)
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
                panel.append(&message(t("No results")));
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
                t("Open tasks in selection")
            } else {
                t("Plugin results")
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
    text_rows(name, items, height).0
}
pub(crate) fn text_rows<'a>(
    name: &str,
    items: impl Iterator<Item = (&'a str, String)>,
    height: i32,
) -> (gtk::ScrolledWindow, gtk::ListBox) {
    let list = named(gtk::ListBox::new(), name);
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_show_separators(true);
    open::pass_with_tab(&list);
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
    (view, list)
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
/// What stands in the place of a list that is empty.
pub(crate) fn nothing(text: &str) -> gtk::Label {
    // Japanese may break anywhere, so each sentence gets a line.
    let label = message(&text.replacen('。', "。\n", 1));
    label.set_selectable(false);
    label.add_css_class("dim-label");
    label.set_justify(gtk::Justification::Center);
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);
    label.set_vexpand(true);
    label.set_max_width_chars(48);
    label
}
/// When a version of the history was replaced. Versions of earlier releases have no time.
pub fn until(version: &Value) -> Option<String> {
    let time = glib::DateTime::from_unix_local(version["until"].as_i64()?).ok()?;
    Some(tr!("Until {0}", time.format("%Y-%m-%d %H:%M").ok()?))
}

/// Whether this was in the folder when it was deleted.
fn holds(folder: &Value, path: &str) -> bool {
    let folder = folder["path"].as_str().unwrap_or_default();
    Path::new(path).starts_with(folder)
}
/// The name of a deleted folder, how many files it had and when it went.
fn deleted_folder(folder: &Value) -> String {
    let files = match folder["files"].as_u64().unwrap_or_default() {
        1 => t("1 file").to_owned(),
        count => tr!("{0} files", count),
    };
    let time = glib::DateTime::from_unix_local(folder["deleted"].as_i64().unwrap_or_default());
    let time = time.and_then(|time| time.format("%Y-%m-%d %H:%M"));
    let path = folder["path"].as_str().unwrap_or_default();
    format!("{path}    {files} · {}", time.unwrap_or_default())
}

/// The rows of a conflict. The marks say which side a line is from, and the colours repeat it.
pub(crate) fn differences(rows: &[Value]) -> gtk::ScrolledWindow {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .editable(false)
        .build();
    pad(&view);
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

fn pad(view: &gtk::TextView) {
    view.set_top_margin(8);
    view.set_bottom_margin(8);
    view.set_left_margin(10);
    view.set_right_margin(10);
}

pub(crate) fn viewer(name: &str, text: &str, edit: bool) -> gtk::ScrolledWindow {
    let v = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .editable(edit)
        .build();
    pad(&v);
    v.buffer().set_text(text);
    speak_as(&v, name);
    let out = scroll(&v);
    out.set_height_request(164);
    out
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_whole_name_of_a_command_fits_best() {
        let rows = ["ai 設定", "設定    ctrl+,", "設定を検索", "同期"];
        assert_eq!(rows.map(|row| fit(row, "設定")), [1, 3, 2, 0]);
        assert_eq!(fit("設定", ""), 0);
    }
}
