use super::*;
use std::collections::{BTreeSet, HashMap};

pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Stands between the parts of a search result in the list.
pub(crate) const FOUND: &str = "\u{1}";

/// Ends the path of the line that stands for the attachments of a folder with nothing else in it
/// while the list leaves them out.
const HIDDEN: &str = "/\u{2}";

/// The icon of an attachment, by the types that the core keeps in a vault.
fn kind_icon(path: &str) -> Option<Icon> {
    let (_, kind) = split(path).1.rsplit_once('.')?;
    match kind.to_ascii_lowercase().as_str() {
        "png" | "jpeg" | "jpg" | "gif" | "webp" | "heic" | "avif" | "svg" | "bmp" => {
            Some(Icon::Picture)
        }
        "mp3" | "wav" | "ogg" | "m4a" | "flac" => Some(Icon::Sound),
        "webm" | "mp4" | "mov" | "mkv" => Some(Icon::Film),
        "pdf" => Some(Icon::Document),
        _ => None,
    }
}

pub(crate) fn is_attachment(path: &str) -> bool {
    kind_icon(path).is_some()
}

/// Notes and attachments get another name, move and go. The files of an app do not.
pub(crate) fn can_change(path: &str) -> bool {
    !apps::is_source(path) && !path.ends_with(HIDDEN)
}

/// What the link to an entry of the list looks like in a note.
fn link_to(path: &str) -> String {
    if is_attachment(path) {
        format!("![[{path}]]")
    } else {
        wiki_link(path)
    }
}

pub(crate) fn note_title(name: &str) -> &str {
    if let Some((title, ext)) = name.rsplit_once('.')
        && ext.eq_ignore_ascii_case("md")
    {
        title
    } else {
        name
    }
}

/// Notes as a person reads them in a list, each with its folder.
pub(crate) fn titles(paths: &[String]) -> Vec<String> {
    let title = |path: &String| note_title(path).to_owned();
    paths.iter().map(title).collect()
}

pub(crate) fn wiki_link(path: &str) -> String {
    format!("[[./{}]]", note_title(path))
}

// A private, in-process GTK value. External drops must never move a vault entry.
#[derive(Clone)]
struct DragEntry {
    root: PathBuf,
    path: String,
    folder: bool,
}

// The same virtualized ListView shows the tree and the current search page.
// Keep each visible row's full path, including the extension, separate from its label.
// The entries are the notes, with the attachments among them when the list shows those.
fn visible_rows(
    directories: &BTreeSet<String>,
    collapsed: &BTreeSet<String>,
    entries: &[String],
    shown: bool,
    sources: &[String],
) -> Vec<String> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    // The core sorts each group. Within each folder show folders, notes, then app files.
    let notes = entries.iter().filter(|path| shown || !is_attachment(path));
    for path in directories.iter().chain(notes).chain(sources) {
        let (parent, _) = split(path);
        if !collapsed.contains(parent) {
            children.entry(parent).or_default().push(path);
        }
    }
    // A folder that would look empty tells that it is not.
    let hidden: BTreeSet<&str> = entries
        .iter()
        .map(|path| split(path).0)
        .filter(|folder| !folder.is_empty() && !collapsed.contains(*folder))
        .filter(|folder| !children.contains_key(folder))
        .collect();
    let mut pending = children.remove("").unwrap_or_default();
    pending.reverse();
    let mut rows = Vec::with_capacity(entries.len() + sources.len() + directories.len());
    while let Some(path) = pending.pop() {
        rows.push(path.to_owned());
        if let Some(items) = children.remove(path) {
            pending.extend(items.into_iter().rev());
        } else if hidden.contains(path) {
            rows.push(format!("{path}{HIDDEN}"));
        }
    }
    rows
}

impl Ui {
    /// How many notes there are, or how many a search found.
    pub fn show_count(&self, found: Option<&str>) {
        let all = tr!("Notes ({0})", self.filenames.borrow().len());
        self.count.set_label(found.unwrap_or(&all));
    }
    pub fn show_filenames(&self) {
        if !self.query.text().trim().is_empty() {
            return;
        }
        let paths = visible_rows(
            &self.directories.borrow(),
            &self.config.borrow().collapsed,
            &self.entries.borrow(),
            self.config.borrow().show_attachments,
            &self.sources.borrow(),
        );
        // The rows are made again, and the keyboard stays on its entry.
        let held = self.selection().filter(|_| self.in_list());
        let held = held.map(|now| (now.selected() as usize, self.selected_path()));
        self.paths.replace(paths);
        let paths = self.paths.borrow();
        let folders = self.directories.borrow();
        let labels: Vec<_> = paths
            .iter()
            .map(|path| {
                let (_, name) = split(path);
                if folders.contains(path) {
                    name.to_owned()
                } else if let Some(folder) = path.strip_suffix(HIDDEN) {
                    let entries = self.entries.borrow();
                    match entries.iter().filter(|p| split(p).0 == folder).count() {
                        1 => t("1 attachment").to_owned(),
                        count => tr!("{0} attachments", count),
                    }
                } else {
                    note_title(name).to_owned()
                }
            })
            .collect();
        let labels: Vec<_> = labels.iter().map(String::as_str).collect();
        let nothing = paths.is_empty() && self.listed.get();
        self.say_empty(
            nothing.then_some(t(
                "Write on the right to make the first note of this vault.",
            )),
            true,
        );
        self.show_count(None);
        self.results.splice(0, self.results.n_items(), &labels);
        let held = held.and_then(|(index, path)| {
            let there = path.filter(|path| paths.contains(path));
            there.or_else(|| paths.get(index.min(paths.len().max(1) - 1)).cloned())
        });
        match held {
            Some(path) => self.focus_entry(&path),
            None => self.select_path(&self.page.borrow().path),
        }
    }

    pub fn activate_entry(&self, path: String) {
        if self.directories.borrow().contains(&path) {
            let collapsed = self.config.borrow().collapsed.contains(&path);
            self.expand(&path, collapsed);
        } else if path.ends_with(HIDDEN) {
            self.show_attachments(true);
        } else if is_attachment(&path) {
            self.spawn(move |ui| async move { ui.open_attachment(format!("./{path}")).await });
        } else {
            self.go(path, self.query.text().to_string());
        }
    }

    /// The menu of the list, the settings and the line in a folder change the same choice.
    pub fn show_attachments(&self, shown: bool) {
        let before = std::mem::replace(&mut self.config.borrow_mut().show_attachments, shown);
        if before == shown {
            return;
        }
        self.win
            .change_action_state("attachments", &shown.to_variant());
        self.show_filenames();
        if let Err(error) = self.remember() {
            self.report(&error.to_string());
        }
    }

    fn expand(&self, path: &str, expanded: bool) {
        let held = self.in_list();
        if expanded {
            self.config.borrow_mut().collapsed.remove(path);
        } else {
            self.config.borrow_mut().collapsed.insert(path.to_owned());
        }
        self.show_filenames();
        if held {
            // The arrow keys go on from the folder.
            self.focus_entry(path);
        } else {
            self.select_path(path);
        }
    }

    fn scroll_to_entry(&self, path: &str) {
        if self.in_list() {
            return self.focus_entry(path);
        }
        self.select_path(path);
        self.show_selected();
    }

    pub fn show_selected(&self) {
        if let Some(selection) = self.selection() {
            let _ = self.list.activate_action(
                "list.scroll-to-item",
                Some(&selection.selected().to_variant()),
            );
        }
    }

    fn entry_at(&self, x: f64, y: f64) -> Option<String> {
        self.tree_location(x, y).filter(|path| !path.is_empty())
    }

    fn tree_location(&self, x: f64, y: f64) -> Option<String> {
        let mut child = self.pager.scroller.pick(x, y, gtk::PickFlags::DEFAULT)?;
        // Empty list space means the vault root. A scrollbar is not a drop site.
        if child == self.list || child == self.pager.scroller {
            return Some(String::new());
        }
        // Include the padding surrounding the row's content.
        while let Some(parent) = child.parent() {
            if parent == self.list {
                let position: usize = child
                    .first_child()?
                    .widget_name()
                    .strip_prefix("entry-")?
                    .parse()
                    .ok()?;
                return self.paths.borrow().get(position).cloned();
            }
            if parent == self.pager.scroller {
                break;
            }
            child = parent;
        }
        None
    }

    pub fn wire_explorer(&self, factory: &gtk::SignalListItemFactory) {
        self.wire_drag();
        self.wire_attachments();
        self.wire_tab_order();
        factory.connect_setup(|_, item| {
            let row = gtk::Box::new(Horizontal, 5);
            let arrow = icon(Icon::Note);
            size_icon(&arrow, 16);
            let label = caption("");
            label.set_max_width_chars(24);
            let found = caption("");
            found.set_max_width_chars(24);
            found.set_wrap(true);
            found.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            found.set_lines(2);
            let lines = gtk::Box::new(Vertical, 1);
            lines.set_hexpand(true);
            lines.append(&label);
            lines.append(&found);
            row.append(&arrow);
            row.append(&lines);
            item.downcast_ref::<gtk::ListItem>()
                .unwrap()
                .set_child(Some(&row));
        });
        let ui = self.clone();
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let row = item.child().and_downcast::<gtk::Box>().unwrap();
            let arrow = row
                .first_child()
                .and_downcast::<gtk::DrawingArea>()
                .unwrap();
            let lines = row.last_child().unwrap();
            let label = lines.first_child().and_downcast::<gtk::Label>().unwrap();
            let around = lines.last_child().and_downcast::<gtk::Label>().unwrap();
            let value = item
                .item()
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string();
            let paths = ui.paths.borrow();
            let Some(path) = paths.get(item.position() as usize) else {
                return;
            };
            let tree = ui.query.text().trim().is_empty();
            let folder = tree && ui.directories.borrow().contains(path);
            let depth = if tree {
                path.matches('/').count().min(9) as i32
            } else {
                0
            };
            row.set_widget_name(&format!("entry-{}", item.position()));
            row.set_margin_start(12 * depth);
            arrow.set_visible(tree);
            arrow.set_opacity(if folder { 1.0 } else { 0.6 });
            // A long name ends in an ellipsis here and is whole in the tooltip.
            // A result has its note on the first line and the text around the match below it.
            around.set_visible(!tree);
            let margin = if tree { 3 } else { 7 };
            row.set_margin_top(margin);
            row.set_margin_bottom(margin);
            if tree {
                label.set_text(&value);
            } else {
                let mut found = value.split(FOUND).skip(1);
                let mut next = || glib::markup_escape_text(found.next().unwrap_or_default());
                around.set_markup(&format!("{}<b>{}</b>{}", next(), next(), next()));
                let (folder, name) = split(path);
                let part = |text: &str| glib::markup_escape_text(text);
                label.set_markup(&format!(
                    "<b>{}</b>  <span size=\"small\">{}</span>",
                    part(note_title(name)),
                    part(folder)
                ));
            }
            // The end of the name of a file tells what it is.
            let file = !folder && is_attachment(path);
            label.set_ellipsize(if file {
                gtk::pango::EllipsizeMode::Middle
            } else {
                gtk::pango::EllipsizeMode::End
            });
            label.remove_css_class("dim-label");
            if path.ends_with(HIDDEN) {
                label.add_css_class("dim-label");
                arrow.set_opacity(0.45);
                show_icon(&arrow, Icon::Attach);
                row.set_tooltip_text(Some(t("Show attachments")));
                speak_row(&row, &format!("{value}, {}", t("Show attachments")));
                return;
            }
            row.set_tooltip_text(Some(path));
            if folder {
                if ui.config.borrow().collapsed.contains(path) {
                    show_icon(&arrow, Icon::Fold);
                    speak_row(&row, &tr!("{0}, collapsed", value));
                } else {
                    show_icon(&arrow, Icon::Unfold);
                    speak_row(&row, &tr!("{0}, expanded", value));
                }
            } else if ui.is_bookmarked(path) {
                arrow.set_opacity(1.0);
                show_icon(&arrow, Icon::Star);
                speak_row(&row, &tr!("{0}, bookmarked", value));
            } else {
                show_icon(
                    &arrow,
                    match kind_icon(path) {
                        Some(icon) => icon,
                        None if apps::is_source(path) => Icon::App,
                        None => Icon::Note,
                    },
                );
                speak_row(&row, &value);
            }
        });

        let gesture = gtk::GestureClick::new();
        gesture.set_button(gdk::BUTTON_SECONDARY);
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        gesture.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let path = ui.entry_at(x, y);
            if let Some(path) = &path {
                ui.select_path(path);
            } else if let Some(selection) = ui.selection() {
                selection.unselect_all();
            }
            ui.entry_menu(path.unwrap_or_default(), x, y);
        });
        self.pager.scroller.add_controller(gesture);

        // One click opens an entry. The list can do this by itself, but its selection then
        // follows the pointer and no longer shows which note is open.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        click.connect_released(move |_, count, x, y| {
            if count == 1
                && let Some(path) = ui.entry_at(x, y)
            {
                ui.activate_entry(path);
            }
        });
        self.pager.scroller.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
            if key == gdk::Key::Menu
                || (key == gdk::Key::F10 && modifiers == gdk::ModifierType::SHIFT_MASK)
            {
                let path = ui.selected_path().unwrap_or_default();
                let origin = gtk::graphene::Point::new(10., 12.);
                let pos = gtk::prelude::GtkWindowExt::focus(&ui.win)
                    .and_then(|w| w.compute_point(&ui.pager.scroller, &origin))
                    .unwrap_or(origin);
                ui.entry_menu(path, f64::from(pos.x()), f64::from(pos.y()));
                return glib::Propagation::Stop;
            }
            let Some(path) = ui.selected_path() else {
                return glib::Propagation::Proceed;
            };
            if !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            let folder = ui.directories.borrow().contains(&path);
            let collapsed = ui.config.borrow().collapsed.contains(&path);
            match key {
                gdk::Key::Right if folder && collapsed => ui.expand(&path, true),
                gdk::Key::Right if folder => {
                    let child = ui
                        .paths
                        .borrow()
                        .iter()
                        .find(|s| split(s).0 == path)
                        .cloned();
                    if let Some(child) = child {
                        ui.scroll_to_entry(&child);
                    }
                }
                gdk::Key::Left if folder && !collapsed => ui.expand(&path, false),
                gdk::Key::Left if path.contains('/') && ui.query.text().is_empty() => {
                    ui.scroll_to_entry(split(&path).0)
                }
                gdk::Key::F2 | gdk::Key::Delete if folder || can_change(&path) => {
                    ui.entry_action(
                        if key == gdk::Key::F2 {
                            "rename"
                        } else {
                            "delete"
                        },
                        path,
                        folder,
                    );
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.list.add_controller(keys);
    }

    fn dragged(&self, value: &glib::Value) -> Option<DragEntry> {
        let object = value.get::<glib::BoxedAnyObject>().ok()?;
        let item = object.try_borrow::<DragEntry>().ok()?;
        if self.busy.get() || self.composing.get() || self.root() != item.root {
            return None;
        }
        Some(item.clone())
    }

    fn move_destination(&self, x: f64, y: f64, item: Option<&DragEntry>) -> Option<String> {
        let path = self.tree_location(x, y)?;
        if !path.is_empty() && !self.directories.borrow().contains(&path)
            || item.is_some_and(|entry| {
                Path::new(&path).starts_with(&entry.path) || split(&entry.path).0 == path
            })
        {
            return None;
        }
        Some(path)
    }

    fn wire_drag(&self) {
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE | gdk::DragAction::COPY);
        source.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        source.connect_prepare(move |_, x, y| {
            if ui.busy.get() || ui.composing.get() {
                return None;
            }
            let path = ui.entry_at(x, y)?;
            let folder = ui.directories.borrow().contains(&path);
            if !folder && !can_change(&path) {
                return None;
            }
            ui.select_path(&path);
            let item = glib::BoxedAnyObject::new(DragEntry {
                root: ui.root(),
                path,
                folder,
            });
            Some(gdk::ContentProvider::for_value(&item.to_value()))
        });
        self.pager.scroller.add_controller(source);

        let internal = glib::BoxedAnyObject::static_type();
        let tree = gtk::DropTarget::new(internal, gdk::DragAction::MOVE);
        tree.set_preload(true);
        let ui = self.clone();
        let preview = move |target: &gtk::DropTarget, x, y| {
            let destination = match target.value() {
                Some(value) => ui
                    .dragged(&value)
                    .and_then(|item| ui.move_destination(x, y, Some(&item))),
                None => ui.move_destination(x, y, None),
            };
            if let Some(path) = destination.as_deref().filter(|p| !p.is_empty()) {
                if ui.selected_path().as_deref() != Some(path) {
                    ui.select_path(path);
                }
            } else if let Some(selection) = ui.selection() {
                selection.unselect_all();
            }
            if destination.is_some() {
                gdk::DragAction::MOVE
            } else {
                gdk::DragAction::empty()
            }
        };
        tree.connect_enter(preview.clone());
        tree.connect_motion(preview);
        let ui = self.clone();
        tree.connect_leave(move |target| {
            if let Some(item) = target.value().and_then(|value| ui.dragged(&value)) {
                ui.select_path(&item.path);
            } else if let Some(selection) = ui.selection() {
                selection.unselect_all();
            }
        });
        let ui = self.clone();
        tree.connect_drop(move |_, value, x, y| {
            let Some(item) = ui.dragged(value) else {
                return false;
            };
            let Some(destination) = ui.move_destination(x, y, Some(&item)) else {
                return false;
            };
            let to = join(&destination, split(&item.path).1);
            ui.transition(move |ui| async move {
                ui.edit_entry("move", &item.path, item.folder, Some(to))
                    .await
            });
            true
        });
        self.pager.scroller.add_controller(tree);

        let editor = gtk::DropTarget::new(internal, gdk::DragAction::COPY);
        let ui = self.clone();
        editor.connect_drop(move |_, value, x, y| {
            let Some(item) = ui.dragged(value) else {
                return false;
            };
            if item.folder || !ui.can_edit() {
                return false;
            }
            ui.text().place_cursor(&ui.drop_place(x, y));
            ui.insert_links(&link_to(&item.path));
            true
        });
        self.edit.add_controller(editor);
    }

    fn entry_menu(&self, mut path: String, x: f64, y: f64) {
        if self.busy.get() || self.composing.get() {
            return;
        }
        // The line for the attachments of a folder has the menu of that folder.
        if let Some(folder) = path.strip_suffix(HIDDEN) {
            path = folder.to_owned();
        }
        let menu = gio::Menu::new();
        let actions = gio::SimpleActionGroup::new();
        let root = path.is_empty();
        let folder = root || self.directories.borrow().contains(&path);
        let file = !folder && is_attachment(&path);
        let note = !folder && !file && !apps::is_source(&path);
        let section = |commands: &[(&'static str, &str)]| {
            let items = gio::Menu::new();
            for &(id, label) in commands {
                let action = gio::SimpleAction::new(id, None);
                let ui = self.clone();
                let target = path.clone();
                action.connect_activate(move |_, _| ui.entry_action(id, target.clone(), folder));
                actions.add_action(&action);
                items.append(Some(label), Some(&format!("explorer.{id}")));
            }
            menu.append_section(None, &items);
        };
        if folder {
            section(&[("new-note", t("New note")), ("new-folder", t("New folder"))]);
            if root && !self.directories.borrow().is_empty() && self.query.text().is_empty() {
                section(&[("collapse", t("Collapse all")), ("expand", t("Expand all"))]);
            }
        } else {
            section(&[("open", t("Open"))]);
        }
        if note || file || (folder && !root) {
            let mut commands = vec![("rename", t("Rename…")), ("move", t("Move to…"))];
            if note {
                commands.push(("duplicate", t("Duplicate")));
                commands.push(("bookmark", self.bookmark_label(&path)));
                commands.push(("export-pdf", t("Export as PDF…")));
            }
            section(&commands);
        }
        let mut clipboard = Vec::new();
        if note || file {
            clipboard.push(("link", t("Copy link")));
        }
        if !root {
            clipboard.push(("copy", t("Copy path")));
        }
        clipboard.push(("reveal", t("Show in file manager")));
        section(&clipboard);
        if root {
            section(&[("export-vault", t("Export vault…"))]);
        }
        if note || file || (folder && !root) {
            section(&[("delete", t("Delete…"))]);
        }
        let popup = gtk::PopoverMenu::from_model(Some(&menu));
        popup.insert_action_group("explorer", Some(&actions));
        popup.set_has_arrow(false);
        popup.set_halign(gtk::Align::Start);
        popup.set_parent(&self.rail);
        let origin = gtk::graphene::Point::new(x as f32, y as f32);
        let point = self
            .pager
            .scroller
            .compute_point(&self.rail, &origin)
            .unwrap_or(origin);
        popup.set_pointing_to(Some(&gdk::Rectangle::new(
            point.x() as i32,
            point.y() as i32,
            1,
            1,
        )));
        if !self.in_list() {
            let ui = self.clone();
            // The tree marks the open note again.
            popup.connect_closed(move |_| ui.select_path(&ui.page.borrow().path));
        }
        self.lend_focus(&popup);
        popup.popup();
    }

    fn is_empty_folder(&self, path: &str) -> bool {
        let entries = std::fs::read_dir(self.root().join(path));
        entries.is_ok_and(|mut entries| entries.next().is_none())
    }

    pub fn entry_action(&self, id: &'static str, path: String, folder: bool) {
        match id {
            "open" => self.activate_entry(path),
            "bookmark" => self.transition(move |ui| async move { ui.toggle_bookmark(&path).await }),
            "link" => self.win.clipboard().set_text(&link_to(&path)),
            "copy" => self.win.clipboard().set_text(&path),
            "export-vault" => self.dispatch(id),
            "export-pdf" => {
                self.transition(move |ui| async move { ui.export_pdf(Some(path)).await });
            }
            "reveal" => {
                let dir = if folder { &path } else { split(&path).0 };
                self.show_folder(&self.root().join(dir));
            }
            "collapse" | "expand" => {
                self.config.borrow_mut().collapsed = if id == "collapse" {
                    self.directories.borrow().clone()
                } else {
                    BTreeSet::new()
                };
                self.show_filenames();
            }
            _ => self
                .transition(move |ui| async move { ui.edit_entry(id, &path, folder, None).await }),
        }
    }

    pub fn show_folder(&self, path: &Path) {
        let uri = gio::File::for_path(path).uri();
        if gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE).is_err() {
            self.report(t("Could not open the file manager."));
        }
    }

    async fn entry_destination(
        &self,
        id: &str,
        path: &str,
        folder: bool,
    ) -> Result<Option<String>> {
        if id == "move" {
            let mut options: Vec<String> = self
                .directories
                .borrow()
                .iter()
                .filter(|dir| !folder || !Path::new(dir).starts_with(path))
                .cloned()
                .collect();
            options.insert(0, t("Vault root").to_owned());
            return Ok(self
                .pick(t("Move to"), options.clone())
                .await
                .map(|i| join(if i == 0 { "" } else { &options[i] }, split(path).1)));
        }
        if id == "duplicate" {
            // The copy stands beside the note at once. Its name can be changed as any other.
            let (parent, name) = split(path);
            let copy = tr!("{0} copy", note_title(name));
            let taken = self.filenames.borrow();
            let free = (0..)
                .map(|n| match n {
                    0 => join(parent, &format!("{copy}.md")),
                    n => join(parent, &format!("{copy} {n}.md")),
                })
                .find(|to| !taken.iter().any(|path| path.eq_ignore_ascii_case(to)));
            return Ok(free);
        }
        let (title, initial, ok) = match id {
            "new-folder" => (t("New folder"), join(path, ""), t("Create")),
            "new-note" => (t("New note"), join(path, ""), t("Create")),
            _ => (
                t("Rename"),
                if folder {
                    path.to_owned()
                } else {
                    note_title(path).to_owned()
                },
                t("Save"),
            ),
        };
        let input = named(
            gtk::Entry::builder()
                .text(&initial)
                .activates_default(true)
                .build(),
            t("Name"),
        );
        let layout = gtk::Box::new(Vertical, 8);
        layout.append(&input);
        let problem = commands::message("");
        problem.set_selectable(false);
        problem.add_css_class("error");
        problem.set_visible(false);
        layout.append(&problem);
        if id == "rename"
            && !folder
            && (self.page.borrow().path != path || !self.page.borrow().version.is_empty())
        {
            let refs: Vec<String> =
                serde_json::from_value(self.call("backlinks", json!({"path":path})).await?)?;
            if !refs.is_empty() {
                layout.append(&commands::message(&tr!(
                    "Linked from ({0})\n{1}",
                    refs.len(),
                    refs.iter()
                        .take(8)
                        .map(|path| note_title(path))
                        .collect::<Vec<_>>()
                        .join("\n")
                )));
            }
        }
        let dialog = self.dialog(title, &layout);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        let accept = dialog.add_button(ok, gtk::ResponseType::Accept);
        accept.add_css_class("suggested-action");
        dialog.set_default_response(gtk::ResponseType::Accept);
        // The type stays, so whoever leaves it out or writes another one gets it back.
        let kind = Some(path)
            .filter(|path| id == "rename" && is_attachment(path))
            .and_then(|path| path.rsplit_once('.'))
            .map_or("md", |(_, kind)| kind)
            .to_owned();
        let stem = if folder || kind == "md" {
            initial.chars().count()
        } else {
            initial.chars().count() - kind.chars().count() - 1
        };
        let place = move |text: &str| {
            let mut name = text.trim().to_owned();
            let ends = |name: &str| {
                name.rsplit_once('.')
                    .is_some_and(|(_, last)| last.eq_ignore_ascii_case(&kind))
            };
            if !folder && !ends(&name) {
                name.push('.');
                name.push_str(&kind);
            }
            name
        };
        // What is wrong with the name stands below it while it is written, and the dialog stays.
        let ui = self.clone();
        let from = if id == "rename" { path } else { "" }.to_owned();
        let asked = Rc::new(Cell::new(0));
        let told = problem.downgrade();
        let button = accept.downgrade();
        let whole = place.clone();
        let update = move |input: &gtk::Entry| {
            let text = input.text();
            let empty = split(text.trim()).1.is_empty();
            accept.set_sensitive(!empty);
            asked.set(asked.get() + 1);
            if empty {
                if let Some(problem) = told.upgrade() {
                    problem.set_visible(false);
                }
                return;
            }
            let (number, asked) = (asked.get(), asked.clone());
            let (told, button) = (told.clone(), button.clone());
            let args = json!({"path":whole(&text), "from":from});
            ui.spawn(move |ui| async move {
                let answer = ui.call("checkName", args).await?;
                if let (Some(problem), Some(button)) = (told.upgrade(), button.upgrade())
                    && asked.get() == number
                {
                    let text = answer.as_str().unwrap_or_default();
                    problem.set_text(text);
                    problem.set_visible(!text.is_empty());
                    button.set_sensitive(text.is_empty());
                }
                Ok(())
            });
        };
        update(&input);
        input.connect_changed(update);
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&input));
        input.select_region(
            (initial.chars().count() - split(&initial).1.chars().count()) as i32,
            stem as i32,
        );
        let result = dialog.run_future().await;
        dialog.close();
        if result != gtk::ResponseType::Accept {
            return Ok(None);
        }
        Ok(Some(place(&input.text())))
    }

    fn is_bookmarked(&self, path: &str) -> bool {
        self.bookmarks.borrow().iter().any(|p| p == path)
    }
    pub fn bookmark_label(&self, path: &str) -> &'static str {
        if self.is_bookmarked(path) {
            t("Remove bookmark")
        } else {
            t("Add bookmark")
        }
    }
    pub async fn toggle_bookmark(&self, path: &str) -> Result<()> {
        ensure!(
            self.page.borrow().path != path || !self.page.borrow().version.is_empty(),
            t("Save this note before bookmarking it.")
        );
        let enabled = !self.is_bookmarked(path);
        let entries = self
            .call("setBookmark", json!({"path":path,"enabled":enabled}))
            .await?;
        self.bookmarks.replace(serde_json::from_value(entries)?);
        self.show_filenames();
        self.select_path(path);
        Ok(())
    }
    pub async fn create_note(&self, path: &str) -> Result<()> {
        let saved = self
            .call("save", json!({"path":path,"text":"","version":""}))
            .await?;
        self.open_saved(serde_json::from_value(saved)?);
        self.reload_entries(Some(path.to_owned()));
        self.remember()
    }
    pub async fn edit_entry(
        &self,
        id: &str,
        path: &str,
        folder: bool,
        destination: Option<String>,
    ) -> Result<()> {
        let create = id == "new-folder" || id == "new-note";
        self.changed_entry
            .set(matches!(id, "rename" | "move" | "delete"));
        let folder = if create { id == "new-folder" } else { folder };
        let file = !folder && !create && is_attachment(path);
        let version = if create || folder {
            String::new()
        } else {
            self.version_of(path).await?
        };
        if id == "delete" {
            if folder {
                return self.delete_folder(path).await;
            }
            if !version.is_empty() {
                let title = if self.config.borrow().peer.is_some() {
                    t("Delete on all synced devices?")
                } else if file {
                    t("Delete attachment?")
                } else {
                    t("Delete note?")
                };
                let mut text = note_title(path).to_owned();
                let refs = self.call("backlinks", json!({"path":path})).await?;
                match refs.as_array().map_or(0, Vec::len) {
                    0 => {}
                    1 => text += &format!("\n{}", t("1 note links to it.")),
                    n => text += &format!("\n{}", tr!("{0} notes link to it.", n)),
                }
                text += &format!("\n\n{}", t("“Restore deleted notes” brings it back."));
                if !self.confirm(title, &text, t("Delete")).await {
                    return Ok(());
                }
                self.call("delete", json!({"path":path,"version":version}))
                    .await?;
            }
            if !file {
                self.close_tab(path, true).await?;
            }
            if !version.is_empty() {
                // A large file has another version where it is kept.
                let version = if file {
                    let kept = self.call("missingNote", json!({"path":path})).await;
                    kept.map_or(json!(version), |kept| kept["version"].clone())
                } else {
                    json!(version)
                };
                self.offer_undo(
                    tr!("Deleted {0}.", note_title(path)),
                    "restoreMissing",
                    json!({"path":path,"version":version}),
                );
            }
            self.reload_entries(None);
            return self.remember();
        }
        let to = match destination {
            Some(to) => to,
            None => {
                let Some(to) = self.entry_destination(id, path, folder).await? else {
                    return Ok(());
                };
                to
            }
        };
        if !create && to == path {
            return Ok(());
        }
        let saved = match id {
            "new-folder" => self.call("createFolder", json!({"path":to})).await?,
            "new-note" => return self.create_note(&to).await,
            "duplicate" => {
                self.call("duplicate", json!({"path":path,"to":to,"version":version}))
                    .await?
            }
            _ if folder => {
                ensure!(
                    self.close_folder_sheets(path).await,
                    t("A source file has unsaved changes.")
                );
                self.call("moveFolder", json!({"path":path,"to":to,"links":"update"}))
                    .await?
            }
            _ if version.is_empty() => {
                self.call(
                    "save",
                    json!({"path":to,"text":self.contents(),"version":""}),
                )
                .await?
            }
            _ => {
                self.call(
                    "rename",
                    json!({"path":path,"version":version,"to":to,"links":"update"}),
                )
                .await?
            }
        };
        if id == "duplicate" {
            self.open_saved(serde_json::from_value(saved)?);
        } else if !create {
            let linked = LinksMoved::read(&saved);
            self.follow_move(path, &to, folder, saved).await?;
            if folder || !version.is_empty() {
                self.tell_moved(path, &to, folder, linked);
            }
        }
        self.remember()?;
        self.reload_entries(Some(to));
        Ok(())
    }

    async fn version_of(&self, path: &str) -> Result<String> {
        if is_attachment(path) {
            let found = json!({"path":format!("./{path}"), "version":true});
            let found = self.call("attachmentFile", found).await?;
            let version = found["version"].as_str();
            return Ok(version.context(t("Attachment not found."))?.to_owned());
        }
        if self.page.borrow().path == path {
            return Ok(self.page.borrow().version.clone());
        }
        Ok(self.read(path).await?.version)
    }

    /// Takes the tabs along after a move, and shows the open note as it is now: with its own new
    /// links, or with those that another note got there.
    async fn follow_move(&self, path: &str, to: &str, folder: bool, saved: Value) -> Result<()> {
        self.relocate(path, to);
        let open = self.page.borrow().clone();
        let page = if !folder && open.path == to {
            serde_json::from_value(saved)?
        } else if open.version.is_empty() {
            return Ok(());
        } else if let Ok(page) = self.read(&open.path).await {
            page
        } else {
            // It says why when somebody writes in it. The move itself is done.
            return Ok(());
        };
        let went = Path::new(&open.path).starts_with(to);
        if went && page.text == self.contents() {
            self.restore_tab(page);
        } else if went || page.version != open.version {
            self.renew(page);
            self.update_tabs();
        }
        Ok(())
    }

    fn tell_moved(&self, path: &str, to: &str, folder: bool, linked: LinksMoved) {
        let (parent, name) = split(to);
        let name = if folder { name } else { note_title(name) };
        let renamed = parent == split(path).0;
        let message = match (linked.updated, renamed) {
            (0, true) => tr!("Renamed to {0}.", name),
            (0, false) if parent.is_empty() => t("Moved to the top of the vault.").to_owned(),
            (0, false) => tr!("Moved to {0}.", parent),
            (1, true) => tr!("Renamed “{0}” and updated links in 1 note.", name),
            (1, false) => tr!("Moved “{0}” and updated links in 1 note.", name),
            (count, true) => tr!("Renamed “{0}” and updated links in {1} notes.", name, count),
            (count, false) => tr!("Moved “{0}” and updated links in {1} notes.", name, count),
        };
        let (root, from, now) = (self.root(), path.to_owned(), to.to_owned());
        let rest = linked.rest();
        self.inform_with(&joined(message, rest), t("Undo"), move |ui| {
            if ui.root() != root {
                return;
            }
            let (from, now, links) = (from.clone(), now.clone(), linked.ids.clone());
            ui.transition(move |ui| async move { ui.move_back(&now, &from, folder, links).await });
        });
    }

    /// Takes back a move and what it did to the links.
    async fn move_back(&self, path: &str, to: &str, folder: bool, links: Vec<Value>) -> Result<()> {
        self.changed_entry.set(true);
        let mut request = json!({"path":path,"to":to,"links":links});
        if folder {
            ensure!(
                self.close_folder_sheets(path).await,
                t("A source file has unsaved changes.")
            );
            request["folder"] = json!(true);
        } else {
            request["version"] = json!(self.version_of(path).await?);
        }
        let saved = self.call("undoMove", request).await?;
        let rest = LinksMoved::read(&saved).rest();
        self.follow_move(path, to, folder, saved).await?;
        if !rest.is_empty() {
            self.inform(&rest);
        }
        self.remember()?;
        self.reload_entries(Some(to.to_owned()));
        Ok(())
    }

    async fn delete_folder(&self, path: &str) -> Result<()> {
        let empty = self.is_empty_folder(path);
        let (title, text) = if empty {
            (t("Delete folder?").to_owned(), path.to_owned())
        } else {
            let inside = self.call("folderContents", json!({"path":path})).await?;
            let title = tr!("Delete “{0}”?", split(path).1);
            (title, goes_along(&inside).unwrap_or(path.to_owned()))
        };
        if !self.confirm(&title, &text, t("Delete")).await {
            return Ok(());
        }
        ensure!(
            self.close_folder_sheets(path).await,
            t("A source file has unsaved changes.")
        );
        let request = json!({"path":path,"contents":!empty});
        let gone = self.call("deleteFolder", request).await?;
        let below = |name: &str| Path::new(name).starts_with(path);
        let open = {
            let page = self.page.borrow();
            (!page.version.is_empty() && below(&page.path)).then(|| page.path.clone())
        };
        // The open one goes last, so that no other note of the folder takes its place.
        let tabs = self.config.borrow().tabs.clone();
        let mut tabs: Vec<String> = tabs.into_iter().filter(|tab| below(tab)).collect();
        tabs.sort_by_key(|tab| Some(tab) == open.as_ref());
        for tab in &tabs {
            self.close_tab(tab, true).await?;
        }
        {
            // A new note does not bring the folder back.
            let mut page = self.page.borrow_mut();
            if page.version.is_empty() && below(&page.path) {
                page.path = split(&page.path).1.to_owned();
            }
        }
        let (collapsed, attachments) = {
            let mut cfg = self.config.borrow_mut();
            let (collapsed, others): (BTreeSet<_>, BTreeSet<_>) =
                std::mem::take(&mut cfg.collapsed)
                    .into_iter()
                    .partition(|dir| below(dir));
            cfg.collapsed = others;
            let attachments = cfg.attachment_folder.take_if(|folder| below(folder));
            (collapsed, attachments)
        };
        if empty {
            self.offer_undo(
                tr!("Deleted {0}.", path),
                "createFolder",
                json!({"path":path}),
            );
        } else {
            let root = self.root();
            let id = gone["id"].clone();
            let message = tr!("Deleted “{0}”.", split(path).1);
            self.inform_with(&message, t("Undo"), move |ui| {
                if ui.root() != root {
                    return;
                }
                let (id, tabs, open) = (id.clone(), tabs.clone(), open.clone());
                let (collapsed, attachments) = (collapsed.clone(), attachments.clone());
                ui.transition(move |ui| async move {
                    {
                        let mut cfg = ui.config.borrow_mut();
                        cfg.collapsed.extend(collapsed);
                        cfg.attachment_folder = cfg.attachment_folder.take().or(attachments);
                    }
                    ui.restore_folder(&id, &tabs, open).await
                });
            });
        }
        self.reload_entries(None);
        self.remember()
    }

    /// Brings back a folder with what was deleted with it, and these tabs of its notes.
    pub(crate) async fn restore_folder(
        &self,
        id: &Value,
        tabs: &[String],
        open: Option<String>,
    ) -> Result<()> {
        let back = self.call("restoreFolder", json!({"id":id})).await?;
        // In the other order, so that each finds the place that it had.
        for tab in tabs.iter().rev() {
            self.take_back_place(tab);
        }
        if let Some(path) = &open
            && let Ok(page) = self.read(path).await
        {
            self.open_saved(page);
        }
        let folder = back["path"].as_str().map(str::to_owned);
        self.reload_entries(open.or(folder));
        // The word that it was deleted is no longer true.
        self.notice.hide();
        match back["skipped"].as_array().map_or(0, Vec::len) {
            0 => {}
            1 => self.inform(t(
                "1 file has a newer file in its place and was not restored.",
            )),
            count => self.inform(&tr!(
                "{0} files have a newer file in their place and were not restored.",
                count
            )),
        }
        self.remember()
    }

    /// Tells what was deleted, with a button that brings it back.
    pub(crate) fn offer_undo(&self, message: String, op: &'static str, request: Value) {
        let root = self.root();
        self.inform_with(&message, t("Undo"), move |ui| {
            if ui.root() != root {
                return;
            }
            let request = request.clone();
            ui.transition(move |ui| async move {
                let back = ui.call(op, request.clone()).await?;
                if op == "restoreMissing" && back["text"].is_string() {
                    ui.take_back_place(request["path"].as_str().unwrap_or_default());
                    ui.open_saved(serde_json::from_value(back)?);
                }
                ui.reload_entries(request["path"].as_str().map(str::to_owned));
                ui.remember()
            });
        });
    }

    pub(crate) fn relocate(&self, path: &str, to: &str) {
        let mut cfg = self.config.borrow_mut();
        if let Some(folder) = cfg.attachment_folder.as_mut() {
            relocate(folder, path, to);
        }
        for tab in &mut cfg.tabs {
            relocate(tab, path, to);
        }
        cfg.positions = std::mem::take(&mut cfg.positions)
            .into_iter()
            .map(|(mut name, p)| {
                relocate(&mut name, path, to);
                (name, p)
            })
            .collect();
        cfg.pinned = std::mem::take(&mut cfg.pinned)
            .into_iter()
            .map(|mut name| {
                relocate(&mut name, path, to);
                name
            })
            .collect();
        cfg.collapsed = std::mem::take(&mut cfg.collapsed)
            .into_iter()
            .map(|mut name| {
                relocate(&mut name, path, to);
                name
            })
            .collect();
        for tab in self.closed.borrow_mut().iter_mut() {
            relocate(&mut tab.path, path, to);
        }
        for point in self
            .previous
            .borrow_mut()
            .iter_mut()
            .chain(self.forward.borrow_mut().iter_mut())
        {
            relocate(&mut point.path, path, to);
            if let Some(result) = &mut point.result {
                relocate(result, path, to);
            }
        }
        if let Some(result) = self.return_result.borrow_mut().as_mut() {
            relocate(result, path, to);
        }
        for past in self.pasts.borrow_mut().iter_mut() {
            relocate(&mut past.path, path, to);
        }
        relocate(&mut self.page.borrow_mut().path, path, to);
    }

    pub fn reload_entries(&self, reveal: Option<String>) {
        let root = self.root();
        if let Some(path) = &reveal {
            self.config
                .borrow_mut()
                .collapsed
                .retain(|dir| dir == path || !Path::new(path).starts_with(dir));
        }
        self.spawn(move |ui| async move {
            ui.refresh().await?;
            if root == ui.root() {
                if let Some(path) = reveal
                    && ui.query.text().is_empty()
                {
                    ui.scroll_to_entry(&path);
                }
                if ui.config.borrow().peer.is_some() {
                    ui.synchronize().await?;
                }
            }
            Ok(())
        });
    }
}

/// What a move did to the links: the changes that can be taken back, and how many notes were
/// written, wait for a decision or were left alone.
struct LinksMoved {
    ids: Vec<Value>,
    updated: usize,
    proposed: usize,
    skipped: usize,
}
impl LinksMoved {
    fn read(moved: &Value) -> Self {
        let list = |name: &str| moved[name].as_array().cloned().unwrap_or_default();
        let (updated, proposed) = (list("updated"), list("proposals"));
        Self {
            updated: updated.len(),
            proposed: proposed.len(),
            skipped: list("skipped").len(),
            ids: [updated, proposed]
                .concat()
                .iter()
                .map(|item| item["id"].clone())
                .collect(),
        }
    }
    /// What is left to do or to know.
    fn rest(&self) -> String {
        let mut words = String::new();
        if self.proposed > 0 {
            words = tr!("Suggested changes: {0}", self.proposed);
        }
        if self.skipped > 0 {
            let skipped = tr!("Could not update links in {0} notes.", self.skipped);
            words = joined(words, skipped);
        }
        words
    }
}

/// Two sentences on one line. Japanese has no space between them.
fn joined(first: String, second: String) -> String {
    let together = first.is_empty() || second.is_empty() || first.ends_with('。');
    format!("{first}{}{second}", if together { "" } else { " " })
}

/// What goes with a folder, or nothing when it only has hidden files.
fn goes_along(inside: &Value) -> Option<String> {
    let count = |name: &str| inside[name].as_u64().unwrap_or_default();
    // The core counts the notes among the files.
    let (notes, folders) = (count("notes"), count("folders"));
    let others = count("files").saturating_sub(notes);
    let mut parts = vec![];
    for (count, one, more) in [
        (notes, t("1 note"), tr!("{0} notes", notes)),
        (others, t("1 other file"), tr!("{0} other files", others)),
        (folders, t("1 folder"), tr!("{0} folders", folders)),
    ] {
        match count {
            0 => {}
            1 => parts.push(one.to_owned()),
            _ => parts.push(more),
        }
    }
    let last = parts.pop()?;
    let first = parts.into_iter().reduce(|a, b| tr!("{0}, {1}", a, b));
    Some(match first {
        None if notes + others + folders == 1 => tr!(
            "{0} inside goes with it. You can bring it back with “Restore deleted notes”.",
            last
        ),
        first => tr!(
            "{0} inside go with it. You can bring it back with “Restore deleted notes”.",
            first.map_or(last.clone(), |first| tr!("{0} and {1}", first, last))
        ),
    })
}

fn relocate(name: &mut String, path: &str, to: &str) -> bool {
    if name == path
        || name
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
    {
        name.replace_range(..path.len(), to);
        true
    } else {
        false
    }
}

/// The folders that a note went from and to, where its name and the folders around it stayed.
pub(crate) fn folders_of_move(path: &str, to: &str) -> Option<(String, String)> {
    let (mut from, mut now): (Vec<_>, Vec<_>) =
        (path.split('/').collect(), to.split('/').collect());
    let mut same = 0;
    while from.last().is_some() && from.last() == now.last() {
        from.pop();
        now.pop();
        same += 1;
    }
    (same > 0).then(|| (from.join("/"), now.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_new_name_is_seen_in_one_of_its_notes() {
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(folders_of_move("旅/海.md", "夏/海.md"), pair("旅", "夏"));
        assert_eq!(
            folders_of_move("旅/昼/海.md", "夏/昼/海.md"),
            pair("旅", "夏")
        );
        assert_eq!(folders_of_move("海.md", "夏/海.md"), pair("", "夏"));
        assert_eq!(folders_of_move("旅/海.md", "旅/山.md"), None);
    }

    #[test]
    fn a_question_names_only_what_goes_with_the_folder() {
        sanukite::i18n::set_language("en");
        let goes = |notes, files, folders| {
            goes_along(&json!({"notes":notes,"files":files,"folders":folders}))
        };
        let more = " You can bring it back with “Restore deleted notes”.";
        // The core counts the notes among the files.
        assert_eq!(
            goes(2, 5, 1).unwrap(),
            format!("2 notes, 3 other files and 1 folder inside go with it.{more}")
        );
        assert_eq!(
            goes(1, 1, 0).unwrap(),
            format!("1 note inside goes with it.{more}")
        );
        assert_eq!(
            goes(0, 1, 2).unwrap(),
            format!("1 other file and 2 folders inside go with it.{more}")
        );
        assert_eq!(goes(0, 0, 0), None);
    }

    #[test]
    fn a_move_tells_what_is_left_of_its_links() {
        sanukite::i18n::set_language("en");
        let moved = LinksMoved::read(&json!({
            "updated":[{"id":"a"},{"id":"b"}], "proposals":[{"id":"c"}], "skipped":["d.md","e.md"]
        }));
        assert_eq!(moved.ids, ["a", "b", "c"]);
        assert_eq!(moved.updated, 2);
        assert_eq!(
            moved.rest(),
            "Suggested changes: 1 Could not update links in 2 notes."
        );
        assert_eq!(LinksMoved::read(&json!({"path":"x"})).rest(), "");
        assert_eq!(joined("直しました。".into(), "一".into()), "直しました。一");
    }

    #[test]
    fn hierarchy_includes_empty_folders_and_keeps_descendants_together() {
        let dirs = BTreeSet::from(["A".into(), "A/sub".into(), "AA".into()]);
        let notes = vec!["A/n.md".into(), "A/sub/s.md".into(), "index.md".into()];
        let files = vec!["A/sub/app.html".into()];
        assert_eq!(
            visible_rows(&dirs, &BTreeSet::new(), &notes, false, &files),
            [
                "A",
                "A/sub",
                "A/sub/s.md",
                "A/sub/app.html",
                "A/n.md",
                "AA",
                "index.md"
            ]
        );
        assert_eq!(
            visible_rows(&dirs, &BTreeSet::from(["A".into()]), &notes, false, &files),
            ["A", "AA", "index.md"]
        );
        let dirs = BTreeSet::from(["絵".into(), "文".into()]);
        let mixed = ["a.png", "絵/b.png", "絵/c.mp3", "文/d.md", "文/e.pdf"];
        let mixed = mixed.map(String::from);
        let none = BTreeSet::new();
        assert_eq!(
            visible_rows(&dirs, &none, &mixed, true, &[]),
            [
                "文",
                "文/d.md",
                "文/e.pdf",
                "絵",
                "絵/b.png",
                "絵/c.mp3",
                "a.png"
            ]
        );
        assert_eq!(
            visible_rows(&dirs, &none, &mixed, false, &[]),
            ["文", "文/d.md", "絵", "絵/\u{2}"]
        );
        assert_eq!(visible_rows(&dirs, &dirs, &mixed, false, &[]), ["文", "絵"]);
        assert!(!can_change("絵/\u{2}") && can_change("絵/b.png"));
        let mut before = "A/sub/文.md".to_owned();
        assert!(relocate(&mut before, "A", "日誌/一月"));
        assert_eq!(before, "日誌/一月/sub/文.md");
        assert!(!relocate(&mut before, "日誌/一", "x"));
    }

    #[test]
    fn every_type_that_the_core_keeps_has_an_icon_and_a_link_that_shows_it() {
        let types = sanukite::execute(&json!({"op": "attachmentTypes"})).unwrap();
        for kind in types.as_array().unwrap() {
            let kind = kind.as_str().unwrap();
            assert!(
                is_attachment(&format!("絵/a.b.{}", kind.to_uppercase())),
                "{kind}"
            );
        }
        for other in ["海.md", "app.html", "png", "絵.png/海", "絵/\u{2}"] {
            assert!(!is_attachment(other), "{other}");
        }
        assert_eq!(link_to("絵/海 1.png"), "![[絵/海 1.png]]");
        assert_eq!(link_to("絵/海.md"), "[[./絵/海]]");
    }
}
