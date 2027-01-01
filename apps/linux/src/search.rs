use super::*;
use crate::explorer::{FOUND, note_title, split};
use std::collections::HashMap;

const LIMIT: usize = 50;

#[derive(Clone, Deserialize)]
struct Tag {
    tag: String,
    count: usize,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    match_start: usize,
    match_end: usize,
    match_text: String,
}

impl SearchHit {
    fn range(&self, source: &str) -> Option<(i32, i32)> {
        // The index may be older than the file in the editor.
        if self.match_text.is_empty()
            || source.get(self.match_start..self.match_end)? != self.match_text
        {
            return None;
        }
        let start = source[..self.match_start].chars().count() as i32;
        Some((start, start + self.match_text.chars().count() as i32))
    }
}

// Store opaque cursors rather than note bodies. Back navigation and multiple
// notes opened from a page share the same trail of preceding cursors.
#[derive(Default, Clone)]
pub(crate) struct Position {
    cursor: String,
    previous: Option<Rc<Position>>,
    offset: usize,
}

impl Position {
    fn after(&self, cursor: String, count: usize) -> Self {
        Self {
            cursor,
            offset: self.offset + count,
            previous: Some(Rc::new(self.clone())),
        }
    }
}

// Words of another note that wrap inside a narrow panel.
fn quotation(text: &str) -> gtk::Label {
    let label = caption(text);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label
}

pub(crate) struct Mentions {
    pub expander: gtk::Expander,
    rows: gtk::Box,
    pending: RefCell<Option<String>>,
}

impl Mentions {
    pub fn new() -> Self {
        let expander = gtk::Expander::new(Some(t("Unlinked mentions")));
        expander.set_margin_top(12);
        expander.set_visible(false);
        let rows = gtk::Box::new(Vertical, 4);
        expander.set_child(Some(&rows));
        Self {
            expander,
            rows,
            pending: Default::default(),
        }
    }
}

pub(crate) struct Pager {
    pub position: RefCell<Position>,
    pub scroller: gtk::ScrolledWindow,
    hits: RefCell<HashMap<String, SearchHit>>,
    next: RefCell<Option<String>>,
    queued: Cell<bool>,
    epoch: Cell<u64>,
    row: gtk::Box,
    range: gtk::Label,
    prev_button: gtk::Button,
    next_button: gtk::Button,
}

impl Pager {
    pub fn new(rail: &gtk::Box, list: &gtk::ListView) -> Self {
        let scroller = scroll(list);
        rail.append(&scroller);
        let row = gtk::Box::new(Horizontal, 4);
        row.add_css_class("pages");
        row.set_visible(false);
        let prev_button = button(t("Previous"), t("Previous page   Ctrl+Page Up"));
        let next_button = button(t("Next"), t("Next page   Ctrl+Page Down"));
        let range = caption("");
        range.set_xalign(0.5);
        range.set_hexpand(true);
        row.append(&prev_button);
        row.append(&range);
        row.append(&next_button);
        rail.append(&row);
        Self {
            scroller,
            hits: Default::default(),
            row,
            range,
            prev_button,
            next_button,
            position: Default::default(),
            next: Default::default(),
            queued: Default::default(),
            epoch: Default::default(),
        }
    }
    fn controls(&self, label: &str, loading: bool) {
        self.range.set_label(label);
        self.prev_button
            .set_sensitive(!loading && self.position.borrow().previous.is_some());
        self.next_button
            .set_sensitive(!loading && self.next.borrow().is_some());
    }
}

impl Ui {
    pub fn show_search(&self, initial: Option<&str>) {
        self.rail.set_visible(true);
        // The same words again keep the page of the results.
        if let Some(text) = initial.filter(|text| *text != self.query.text()) {
            self.query.set_text(text);
        }
        self.query.grab_focus();
        self.query.select_region(0, -1);
    }

    pub fn search_selection(&self) {
        let buffer = if self.mode.get() == Mode::Read || self.reader.has_focus() {
            self.reader.buffer()
        } else {
            self.text().upcast::<gtk::TextBuffer>()
        };
        let selected = buffer.selection_bounds().and_then(|(a, b)| {
            (b.offset() - a.offset() <= 4096).then(|| buffer.text(&a, &b, false))
        });
        self.show_search(
            selected
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains(['\n', '\r'])),
        );
    }

    pub async fn browse_tags(&self) -> Result<()> {
        let root = self.root();
        let tags: Vec<Tag> =
            serde_json::from_value(self.call("tags", json!({"limit":500})).await?)?;
        if root != self.root() {
            return Ok(());
        }
        if tags.is_empty() {
            self.inform(t("No tags."));
        } else {
            let labels = tags
                .iter()
                .map(|tag| format!("#{}    {}", tag.tag, tag.count))
                .collect();
            if let Some(index) = self.pick(t("Tags"), labels).await
                && root == self.root()
            {
                self.show_search(Some(&format!("tag:#{}", tags[index].tag)));
            }
        }
        Ok(())
    }

    pub fn search_match(&self, query: &str, page: &Page) -> Option<(i32, i32)> {
        if query.trim().is_empty() || query != self.query.text().as_str() {
            return None;
        }
        self.pager.hits.borrow().get(&page.path)?.range(&page.text)
    }

    pub fn wire_search(&self) {
        let ui = self.clone();
        self.mentions
            .expander
            .connect_expanded_notify(move |_| ui.refresh_mentions());
        let ui = self.clone();
        self.summary
            .connect_visible_notify(move |_| ui.refresh_mentions());
        let ui = self.clone();
        self.query.connect_changed(move |entry| {
            if entry.text().trim().is_empty() {
                ui.reset_results(Position::default());
                ui.show_filenames();
            } else {
                // The rows stay until the next ones are there, so that nothing flickers.
                ui.renew_results(Position::default());
                ui.pager.queued.set(true);
            }
        });
        let ui = self.clone();
        self.query.connect_search_changed(move |_| {
            // Enter and Back can issue a request before SearchEntry's debounce.
            if ui.pager.queued.replace(false) {
                ui.spawn(|ui| async move { ui.search().await });
            }
        });
        let ui = self.clone();
        self.query.connect_activate(move |_| {
            let waits = ui.pager.queued.get() || ui.search_id.borrow().is_some();
            if (waits || ui.paths.borrow().is_empty()) && !ui.query.text().trim().is_empty() {
                ui.activate_query.set(true);
                if ui.search_id.borrow().is_none() {
                    ui.spawn(|ui| async move { ui.search().await });
                }
            } else {
                ui.open_result();
            }
        });
        let ui = self.clone();
        self.list.connect_activate(move |_, i| {
            let path = ui.paths.borrow().get(i as usize).cloned();
            if let Some(path) = path {
                ui.activate_entry(path);
            }
        });
        let ui = self.clone();
        self.query.connect_next_match(move |_| ui.step_result(1));
        // Enter in the field opens the row that the arrows chose.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            let step = match key {
                gdk::Key::Down => 1,
                gdk::Key::Up => -1,
                _ => return glib::Propagation::Proceed,
            };
            if !(state & gtk::accelerator_get_default_mod_mask()).is_empty() {
                return glib::Propagation::Proceed;
            }
            ui.step_result(step);
            glib::Propagation::Stop
        });
        self.query.add_controller(keys);
        let ui = self.clone();
        self.query.connect_stop_search(move |field| {
            field.set_text("");
            ui.close_over();
            ui.focus_document();
        });
        let ui = self.clone();
        self.query
            .connect_previous_match(move |_| ui.step_result(-1));
        let ui = self.clone();
        self.pager
            .prev_button
            .connect_clicked(move |_| ui.turn_page(false));
        let ui = self.clone();
        self.pager
            .next_button
            .connect_clicked(move |_| ui.turn_page(true));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if ui.pager.row.is_visible()
                && modifiers & gtk::accelerator_get_default_mod_mask()
                    == gdk::ModifierType::CONTROL_MASK
                && matches!(key, gdk::Key::Page_Down | gdk::Key::Page_Up)
            {
                ui.turn_page(key == gdk::Key::Page_Down);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.rail.add_controller(keys);
    }

    pub fn reset_results(&self, position: Position) {
        self.renew_results(position);
        self.pager.controls(t("Searching…"), true);
        self.paths.borrow_mut().clear();
        self.results.splice(0, self.results.n_items(), &[]);
        self.pager.scroller.vadjustment().set_value(0.0);
    }

    /// Begins another search. What the last one found is still shown.
    fn renew_results(&self, position: Position) {
        self.cancel_search(&self.search_id);
        self.pager.queued.set(false);
        self.pager.epoch.set(self.pager.epoch.get().wrapping_add(1));
        self.pager.position.replace(position);
        self.pager.next.take();
        self.pager
            .row
            .set_visible(!self.query.text().trim().is_empty());
        self.activate_query.set(false);
        self.return_result.take();
        self.pager.hits.borrow_mut().clear();
    }

    fn turn_page(&self, forward: bool) {
        if self.busy.get() || self.search_id.borrow().is_some() {
            return;
        }
        let current = self.pager.position.borrow().clone();
        let position = if forward {
            let Some(cursor) = self.pager.next.take() else {
                return;
            };
            current.after(cursor, self.paths.borrow().len())
        } else if let Some(previous) = current.previous {
            (*previous).clone()
        } else {
            return;
        };
        self.reset_results(position);
        self.query.grab_focus();
        self.spawn(|ui| async move { ui.search().await });
    }

    pub fn selection(&self) -> Option<gtk::SingleSelection> {
        self.list.model().and_downcast::<gtk::SingleSelection>()
    }
    pub fn selected_path(&self) -> Option<String> {
        self.paths
            .borrow()
            .get(self.selection()?.selected() as usize)
            .cloned()
    }
    /// Says why the list is empty. A vault without notes also shows where to begin.
    pub fn say_empty(&self, reason: Option<&str>, start: bool) {
        self.empty.set_visible(reason.is_some());
        self.empty_text.set_text(reason.unwrap_or_default());
        let mut next = self.empty_text.next_sibling();
        while let Some(button) = next {
            button.set_visible(start);
            next = button.next_sibling();
        }
    }
    pub fn select_path(&self, path: &str) {
        let Some(selection) = self.selection() else {
            return;
        };
        match self.paths.borrow().iter().position(|p| p == path) {
            Some(i) => {
                if selection.selected() != i as u32 {
                    selection.set_selected(i as u32);
                    // New rows have no height until they are laid out, and a list that is
                    // told to scroll before that moves although the row is in sight.
                    let ui = self.clone();
                    glib::idle_add_local_once(move || ui.show_selected());
                }
            }
            // A note without a name, or one in a closed folder, has no row to mark.
            None if self.query.text().trim().is_empty() => {
                selection.set_selected(gtk::INVALID_LIST_POSITION);
            }
            None => {}
        }
    }
    fn step_result(&self, direction: i32) {
        let Some(sel) = self.selection() else { return };
        let count = sel.n_items();
        if count == 0 {
            return;
        }
        let index = if sel.selected() >= count {
            if direction > 0 { 0 } else { count - 1 }
        } else {
            sel.selected()
                .saturating_add_signed(direction)
                .min(count - 1)
        };
        sel.set_selected(index);
        let _ = self
            .list
            .activate_action("list.scroll-to-item", Some(&index.to_variant()));
        self.tell_result();
    }
    /// The keyboard stays in the field, so a screen reader is told what Enter would open.
    fn tell_result(&self) {
        if self.typing_a_search() {
            let path = self.selected_path();
            let name = path.as_deref().map(explorer::note_title);
            notice::announce(&self.query, name.unwrap_or(t("No results")), false);
        }
    }
    fn typing_a_search(&self) -> bool {
        let now = gtk::prelude::GtkWindowExt::focus(&self.win);
        now.is_some_and(|now| now.is_ancestor(&self.query))
    }
    fn open_result(&self) {
        let path = self
            .selected_path()
            .or_else(|| self.paths.borrow().first().cloned());
        if let Some(path) = path {
            self.activate_entry(path);
        }
    }

    pub fn restore_result_scroll(&self, value: f64) {
        // Wait for the virtualized ListView's new adjustment bounds to be
        // allocated. A subsequent query must never inherit this scroll.
        let epoch = self.pager.epoch.get();
        let ui = self.clone();
        let allocated = Cell::new(false);
        self.list.add_tick_callback(move |_, _| {
            if epoch != ui.pager.epoch.get() {
                return glib::ControlFlow::Break;
            }
            if !allocated.replace(true) {
                return glib::ControlFlow::Continue;
            }
            ui.pager.scroller.vadjustment().set_value(value);
            glib::ControlFlow::Break
        });
    }

    fn cancel_search(&self, active: &RefCell<Option<String>>) {
        if let Some(id) = active.take() {
            self.spawn(move |ui| async move {
                ui.call("cancelSearch", json!({"searchId":id})).await?;
                Ok(())
            });
        }
    }

    pub fn clear_mentions(&self) {
        self.cancel_search(&self.mentions.pending);
        clear(&self.mentions.rows);
    }

    pub fn refresh_mentions(&self) {
        self.request_mentions(Position::default());
    }

    fn request_mentions(&self, position: Position) {
        self.clear_mentions();
        if !self.summary.is_visible()
            || !self.mentions.expander.is_expanded()
            || self.page.borrow().version.is_empty()
        {
            return;
        }
        let path = self.page.borrow().path.clone();
        let root = self.root();
        let id = glib::uuid_string_random().to_string();
        self.mentions.pending.replace(Some(id.clone()));
        self.mentions.rows.append(&caption(t("Searching…")));
        self.spawn(move |ui| async move {
            let result = Self::call_at(
                &root,
                "mentions",
                json!({
                    "path":path, "limit": 10, "cursor":position.cursor, "searchId":id
                }),
            )
            .await;
            if ui.mentions.pending.borrow().as_ref() != Some(&id)
                || ui.root() != root
                || ui.page.borrow().path != path
                || ui.close.get()
            {
                return Ok(());
            }
            ui.mentions.pending.take();
            let rows = &ui.mentions.rows;
            clear(rows);
            let answer = result?;
            let items = answer["items"]
                .as_array()
                .context(t("Could not load search results."))?;
            if items.is_empty() {
                rows.append(&caption(t("No results")));
            }
            for item in items {
                let Some(note) = item["path"].as_str() else {
                    continue;
                };
                let target = note.to_owned();
                let open = move |ui: Ui| ui.go(target.clone(), String::new());
                ui.section(rows, note_title(split(note).1), open);
                if let Some(row) = rows.last_child() {
                    row.set_tooltip_text(Some(note));
                }
                rows.append(&ui.sentence(note, item));
            }
            let next = answer["next"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(|c| position.after(c.to_owned(), items.len()));
            let previous = position.previous.map(|p| (*p).clone());
            if previous.is_some() || next.is_some() {
                let controls = gtk::Box::new(Horizontal, 4);
                for (label, target) in [(t("Previous"), previous), (t("Next"), next)] {
                    let control = button(label, label);
                    control.set_sensitive(target.is_some());
                    if let Some(target) = target {
                        let owner = ui.clone();
                        control.connect_clicked(move |_| owner.request_mentions(target.clone()));
                    }
                    controls.append(&control);
                }
                rows.append(&controls);
            }
            Ok(())
        });
    }

    // Opens the note of a hit and selects the words it names.
    fn wire_hit(&self, row: &gtk::Button, note: &str, item: &Value) {
        let hit = serde_json::from_value::<SearchHit>(item.clone()).ok();
        let target = note.to_string();
        let owner = self.clone();
        row.connect_clicked(move |_| {
            owner.close_over();
            let note = target.clone();
            let hit = hit.clone();
            owner.transition(move |ui| async move {
                let page = ui.read(&note).await?;
                let selection = hit.and_then(|hit| hit.range(&page.text));
                ui.navigate_to(page, "", None, selection).await
            });
        });
    }

    // A sentence of another note with the words that point here. It opens them there.
    fn sentence(&self, note: &str, item: &Value) -> gtk::Button {
        let word = |name: &str| item[name].as_str().unwrap_or_default();
        let escape = |name: &str| glib::markup_escape_text(word(name));
        let row = button("", word("snippet"));
        speak_as(&row, word("snippet"));
        let label = quotation("");
        label.set_markup(&format!(
            "{}<b>{}</b>{}",
            escape("lead"),
            escape("name"),
            escape("tail")
        ));
        label.set_lines(4);
        row.set_child(Some(&label));
        row.add_css_class("linking-sentence");
        self.wire_hit(&row, note, item);
        row
    }

    pub async fn backlinks(&self) -> Result<()> {
        self.refresh_mentions();
        let path = self.page.borrow().path.clone();
        self.back_title.set_text(t("Backlinks"));
        clear(&self.back_refs);
        if path.is_empty() {
            return Ok(());
        }
        self.more_backlinks(String::new(), String::new()).await
    }

    /// Adds the next sentences that link here. The first one of a note follows its name.
    async fn more_backlinks(&self, cursor: String, mut note: String) -> Result<()> {
        let root = self.root();
        let path = self.page.borrow().path.clone();
        let ticket = self.back_ticket.get() + 1;
        self.back_ticket.set(ticket);
        let page = self
            .call(
                "linkedMentions",
                json!({"path":path, "limit":30, "cursor":cursor}),
            )
            .await?;
        if self.back_ticket.get() != ticket
            || self.root() != root
            || self.page.borrow().path != path
        {
            return Ok(());
        }
        self.back_title
            .set_text(&tr!("Backlinks ({0})", page["notes"]));
        let rows = &self.back_refs;
        if cursor.is_empty() {
            clear(rows);
        } else if let Some(more) = rows.last_child() {
            rows.remove(&more);
        }
        for item in page["items"].as_array().into_iter().flatten() {
            let word = |name: &str| item[name].as_str().unwrap_or_default();
            if word("path") != note {
                note = word("path").to_owned();
                let target = note.clone();
                let open = move |ui: Ui| ui.go(target.clone(), String::new());
                self.section(rows, note_title(split(&note).1), open);
                if let Some(row) = rows.last_child() {
                    row.set_tooltip_text(Some(&note));
                }
            }
            rows.append(&self.sentence(&note, item));
        }
        if let Some(next) = page["next"].as_str().map(str::to_owned) {
            let more = button(t("Show more"), t("Show more"));
            let ui = self.clone();
            more.connect_clicked(move |more| {
                more.set_sensitive(false);
                let (next, note) = (next.clone(), note.clone());
                ui.spawn(|ui| async move { ui.more_backlinks(next, note).await });
            });
            rows.append(&more);
        }
        Ok(())
    }

    pub async fn search(&self) -> Result<()> {
        self.pager.queued.set(false);
        self.cancel_search(&self.search_id);
        let query = self.query.text();
        if query.trim().is_empty() {
            self.show_filenames();
            return Ok(());
        }
        let root = self.root();
        let id = glib::uuid_string_random().to_string();
        let position = self.pager.position.borrow().clone();
        self.search_id.replace(Some(id.clone()));
        self.pager.controls(t("Searching…"), true);
        let result = self.call(
            "searchPage",
            json!({"query":query.as_str(), "limit":LIMIT, "searchId":id, "cursor":position.cursor}),
        ).await;
        // Drop results and errors from an interrupted SQLite query, even if
        // the same query text has since been entered again.
        if self.search_id.borrow().as_ref() != Some(&id) {
            return Ok(());
        }
        self.search_id.take();
        if self.root() != root || query != self.query.text() {
            return Ok(());
        }
        let response = result.inspect_err(|_| {
            self.activate_query.set(false);
            self.pager.controls(t("Search failed"), false);
        })?;
        let mut items = vec![];
        let mut paths = vec![];
        let mut hits = HashMap::new();
        for item in response["items"]
            .as_array()
            .context(t("Could not load search results."))?
        {
            let path = item["path"].as_str().context(t("Note not found."))?;
            paths.push(path.to_string());
            if let Ok(hit) = serde_json::from_value::<SearchHit>(item.clone()) {
                hits.insert(path.to_owned(), hit);
            }
            let part = |name: &str| item[name].as_str().unwrap_or_default();
            items.push([path, part("lead"), part("name"), part("tail")].join(FOUND));
        }
        self.say_empty(paths.is_empty().then_some(t("No note matches.")), false);
        // The best result is the choice, unless someone comes back to another one.
        let selected = self.return_result.borrow().clone();
        let count = paths.len();
        let more = response["next"].as_str().is_some_and(|s| !s.is_empty());
        let found = position.offset + count;
        let found = format!("{found}{}", if more { "+" } else { "" });
        self.show_count(Some(&tr!("Results ({0})", found)));
        self.pager.hits.replace(hits);
        self.paths.replace(paths);
        self.results.splice(
            0,
            self.results.n_items(),
            &items.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        self.pager.scroller.vadjustment().set_value(0.0);
        if let Some(path) = selected {
            self.select_path(&path);
        } else if count > 0
            && let Some(selection) = self.selection()
        {
            selection.set_selected(0);
            // A list that was scrolled holds on to its place when it is laid out again.
            let ui = self.clone();
            glib::idle_add_local_once(move || ui.show_selected());
        }
        self.tell_result();
        self.pager.next.replace(
            response["next"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        );
        let range = if count == 0 {
            t("No results").to_string()
        } else {
            tr!(
                "Matches: {0}–{1}",
                position.offset + 1,
                position.offset + count
            )
        };
        self.pager.controls(&range, false);
        if self.activate_query.replace(false) {
            self.open_result();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_ranges_use_gtk_offsets_and_reject_stale_or_invalid_text() {
        let hit: SearchHit = serde_json::from_value(json!({
            "matchStart": 7, "matchEnd": 13, "matchText": "会議"
        }))
        .unwrap();
        assert_eq!(hit.range("前🥞会議室"), Some((2, 4)));
        assert_eq!(hit.range("前🥞仕事中"), None);
        assert_eq!(hit.range("前🥞🥞会議"), None);
        assert_eq!(hit.range("短文"), None);
    }
}
