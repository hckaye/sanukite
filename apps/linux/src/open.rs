//! Opens a note by its name or another name of it, or makes it. And the keys of every list that is
//! narrowed by typing: the keyboard stays in the field, and the arrows move the choice below it.
use super::*;

/// More rows than anyone reads. Another letter finds the rest.
const ROWS: usize = 100;

#[derive(Deserialize)]
struct Alias {
    path: String,
    title: String,
}

struct Known {
    path: String,
    /// As they are compared: the name, the whole path, and every other name.
    name: String,
    whole: String,
    others: Vec<(String, String)>,
}

enum Choice {
    Open(String, String, String),
    Create(String),
}

pub(crate) fn key(text: &str) -> String {
    sanukite::markdown::key(text)
}

/// The typed words as they are compared. They may come in any order.
pub(crate) fn words(typed: &str) -> Vec<String> {
    typed.split_whitespace().map(key).collect()
}
pub(crate) fn has_all(text: &str, words: &[String]) -> bool {
    words.iter().all(|word| text.contains(word.as_str()))
}

/// The notes in the order of the list, each with its other names.
fn known(paths: Vec<String>, aliases: Vec<Alias>) -> Vec<Known> {
    let mut others: std::collections::HashMap<String, Vec<(String, String)>> = Default::default();
    for alias in aliases {
        let entry = others.entry(alias.path).or_default();
        entry.push((key(&alias.title), alias.title));
    }
    let read = |path: String| Known {
        name: key(explorer::note_title(explorer::split(&path).1)),
        whole: key(explorer::note_title(&path)),
        others: others.remove(&path).unwrap_or_default(),
        path,
    };
    paths.into_iter().map(read).collect()
}

/// What fits the typed words, the best first, and the note that can be made at the end.
fn choices(notes: &[Known], typed: &str) -> Vec<Choice> {
    let open = |note: &Known, title: Option<&String>| {
        let (folder, name) = explorer::split(&note.path);
        match title {
            Some(title) => Choice::Open(
                note.path.clone(),
                title.clone(),
                explorer::note_title(&note.path).to_owned(),
            ),
            None => Choice::Open(
                note.path.clone(),
                explorer::note_title(name).to_owned(),
                folder.to_owned(),
            ),
        }
    };
    let typed = typed.trim();
    let typed = explorer::note_title(typed);
    if typed.is_empty() {
        return notes
            .iter()
            .take(ROWS)
            .map(|note| open(note, None))
            .collect();
    }
    let wanted = key(typed);
    let words = words(typed);
    let rank = |note: &Known| {
        let other = |fits: &dyn Fn(&str) -> bool| {
            let found = note.others.iter().find(|(key, _)| fits(key));
            found.map(|(_, title)| title.clone())
        };
        if note.name == wanted {
            Some((0, None))
        } else if note.name.starts_with(&wanted) {
            Some((1, None))
        } else if let Some(title) = other(&|key| key.starts_with(&wanted)) {
            Some((2, Some(title)))
        } else if note.name.contains(&wanted) {
            Some((3, None))
        } else if let Some(title) = other(&|key| key.contains(&wanted)) {
            Some((4, Some(title)))
        } else if note.whole.contains(&wanted) {
            Some((4, None))
        } else if has_all(&note.name, &words) {
            Some((5, None))
        } else {
            let mut all = note.whole.clone();
            for (other, _) in &note.others {
                all.push(' ');
                all.push_str(other);
            }
            has_all(&all, &words).then_some((6, None))
        }
    };
    let ranked = notes.iter().filter_map(|note| Some((rank(note)?, note)));
    let mut ranked: Vec<_> = ranked.collect();
    ranked.sort_by_key(|((rank, _), _)| *rank);
    let found = ranked.iter().take(ROWS);
    let mut found: Vec<_> = found
        .map(|((_, title), note)| open(note, title.as_ref()))
        .collect();
    // A note that has this very name is opened and not made again.
    let named = notes.iter().any(|note| {
        note.name == wanted || note.whole == wanted || note.others.iter().any(|o| o.0 == wanted)
    });
    if !named && !typed.contains(['#', '|', '[', ']']) {
        found.push(Choice::Create(typed.to_owned()));
    }
    found
}

/// A line of such a list: what it is, and at the other edge what tells it from the others.
pub(crate) fn line(name: &str, detail: &str, spoken: &str) -> gtk::Box {
    let line = gtk::Box::new(Horizontal, 16);
    let label = caption(name);
    label.set_hexpand(true);
    let detail = caption(detail);
    detail.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    detail.add_css_class("detail");
    line.append(&label);
    line.append(&detail);
    line.set_tooltip_text(Some(spoken));
    line
}

fn choose(menu: &gtk::ListBox, row: &gtk::ListBoxRow) {
    menu.select_row(Some(row));
    let place = menu
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>();
    if let (Some(area), Some(bounds)) = (place, row.compute_bounds(menu)) {
        let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
        area.vadjustment().clamp_page(top, top + height);
    }
}

/// The keyboard stays in the field, so a screen reader is told the choice.
fn tell(row: &gtk::ListBoxRow, urgent: bool) {
    if let Some(line) = row.child()
        && let Some(label) = line.first_child().and_downcast::<gtk::Label>()
    {
        notice::announce(&label, &line.tooltip_text().unwrap_or_default(), urgent);
    }
}

fn shown(menu: &gtk::ListBox) -> Vec<gtk::ListBoxRow> {
    let mut rows = vec![];
    let mut next = menu.row_at_index(0);
    while let Some(row) = next {
        next = row.next_sibling().and_downcast();
        if row.is_child_visible() {
            rows.push(row);
        }
    }
    rows
}

/// The first row that is shown is the one that Enter takes.
pub(crate) fn choose_first(menu: &gtk::ListBox) {
    choose_best(menu, |_| 0);
}
/// The same, but a row that fits better goes before those above it.
pub(crate) fn choose_best(menu: &gtk::ListBox, fit: impl Fn(i32) -> u8) {
    menu.unselect_all();
    let rows = shown(menu);
    // The first of those that fit equally well.
    let best = rows.iter().rev().max_by_key(|row| fit(row.index()));
    if let Some(row) = best {
        choose(menu, row);
        if menu.is_mapped() {
            tell(row, false);
        }
    }
}

/// Tab leaves a list for the control after it, and the arrows go from row to row. By itself a
/// list takes one Tab for every row.
pub(crate) fn pass_with_tab(list: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|event, key, _, modifiers| {
        let way = match key {
            gdk::Key::Tab | gdk::Key::KP_Tab => gtk::DirectionType::TabForward,
            gdk::Key::ISO_Left_Tab => gtk::DirectionType::TabBackward,
            _ => return glib::Propagation::Proceed,
        };
        let held = modifiers & gtk::accelerator_get_default_mod_mask();
        if !held.difference(gdk::ModifierType::SHIFT_MASK).is_empty() {
            return glib::Propagation::Proceed;
        }
        let mut at = event.widget();
        while let Some(widget) = at {
            let mut beside = Some(widget.clone());
            loop {
                beside = beside.and_then(|widget| match way {
                    gtk::DirectionType::TabForward => widget.next_sibling(),
                    _ => widget.prev_sibling(),
                });
                match &beside {
                    Some(next) if next.is_child_visible() && next.child_focus(way) => {
                        return glib::Propagation::Stop;
                    }
                    Some(_) => {}
                    None => break,
                }
            }
            at = widget.parent();
            if let Some(window) = at.and_downcast_ref::<gtk::Window>() {
                // From the last control to the first one.
                gtk::prelude::GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
                window.child_focus(way);
                break;
            }
        }
        glib::Propagation::Stop
    });
    list.add_controller(keys);
}

pub(crate) fn steer(query: &gtk::SearchEntry, menu: &gtk::ListBox) {
    let none = caption(t("No results"));
    none.set_halign(gtk::Align::Center);
    none.add_css_class("dim-label");
    menu.set_placeholder(Some(&none));
    pass_with_tab(menu);
    let list = menu.downgrade();
    query.connect_activate(move |_| {
        if let Some(row) = list.upgrade().and_then(|list| list.selected_row()) {
            row.activate();
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let list = menu.downgrade();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let down = matches!(key, gdk::Key::Down | gdk::Key::KP_Down);
        let up = matches!(key, gdk::Key::Up | gdk::Key::KP_Up);
        let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
        let Some(menu) = list
            .upgrade()
            .filter(|_| (down || up) && modifiers.is_empty())
        else {
            return glib::Propagation::Proceed;
        };
        let rows = shown(&menu);
        let now = menu.selected_row();
        let now = rows.iter().position(|row| Some(row) == now.as_ref());
        let count = rows.len().max(1);
        let next = match now {
            Some(now) => (now + if down { 1 } else { count - 1 }) % count,
            None => 0,
        };
        if let Some(row) = rows.get(next) {
            choose(&menu, row);
            tell(row, true);
        }
        glib::Propagation::Stop
    });
    query.add_controller(keys);
}

impl Ui {
    /// The notes with the last ones first: the way back, the open tabs and those closed lately.
    fn latest_first(&self) -> Vec<String> {
        let names = self.filenames.borrow();
        let there: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
        let open = self.page.borrow().path.clone();
        let (previous, closed) = (self.previous.borrow(), self.closed.borrow());
        let config = self.config.borrow();
        let recent = previous.iter().rev().map(|point| &point.path);
        let recent = recent
            .chain(config.tabs.iter().rev())
            .chain(closed.iter().rev().map(|tab| &tab.path))
            .filter(|path| **path != open && there.contains(path.as_str()));
        let mut seen = std::collections::HashSet::new();
        let all = recent.chain(names.iter());
        all.filter(|path| seen.insert(path.as_str()))
            .cloned()
            .collect()
    }

    pub async fn open_note(&self) -> Result<()> {
        let root = self.root();
        let aliases = serde_json::from_value(self.call("aliases", json!({})).await?)?;
        if root != self.root() || self.close.get() {
            return Ok(());
        }
        let notes = known(self.latest_first(), aliases);
        let layout = gtk::Box::new(Vertical, 8);
        let query = named(gtk::SearchEntry::new(), t("Note name or alias"));
        query.set_placeholder_text(Some(t("Note name or alias")));
        layout.append(&query);
        let menu = named(gtk::ListBox::new(), t("Open note"));
        let choices_area = scroll(&menu);
        choices_area.add_css_class("boxed");
        layout.append(&choices_area);
        let shown: Rc<RefCell<Vec<Choice>>> = Default::default();
        let fill = {
            let (menu, shown) = (menu.downgrade(), shown.clone());
            move |typed: &str| {
                let Some(menu) = menu.upgrade() else { return };
                while let Some(row) = menu.row_at_index(0) {
                    menu.remove(&row);
                }
                let found = choices(&notes, typed);
                for choice in &found {
                    let (row, spoken) = match choice {
                        Choice::Open(path, title, detail) => {
                            (line(title, detail, path), path.clone())
                        }
                        Choice::Create(name) => {
                            let create = tr!("Create “{0}”", name);
                            (line(&create, "", &create), create)
                        }
                    };
                    menu.append(&row);
                    if let Some(row) = row.parent() {
                        speak_as(&row, &spoken);
                    }
                }
                shown.replace(found);
                choose_first(&menu);
            }
        };
        fill("");
        query.connect_changed(move |query| fill(&query.text()));
        steer(&query, &menu);
        layout.set_vexpand(true);
        let dialog = gtk::Dialog::builder()
            .title(t("Open note"))
            .transient_for(&self.win)
            .modal(true)
            .default_width(530)
            .default_height(420)
            .build();
        dialog.content_area().add_css_class("picker");
        dialog.content_area().append(&layout);
        dialog.add_button(t("Close"), gtk::ResponseType::Cancel);
        commands::dismiss_filter(&dialog, &query);
        let answer = Rc::new(Cell::new(None));
        let (value, target) = (answer.clone(), dialog.downgrade());
        menu.connect_row_activated(move |_, row| {
            value.set(Some(row.index() as usize));
            if let Some(dialog) = target.upgrade() {
                dialog.response(gtk::ResponseType::Accept);
            }
        });
        dialog.run_future().await;
        dialog.close();
        let choice = answer
            .get()
            .map(|index| shown.borrow_mut().swap_remove(index));
        match choice {
            _ if root != self.root() => {}
            Some(Choice::Open(path, ..)) if path == self.page.borrow().path => {
                self.focus_document();
            }
            Some(Choice::Open(path, ..)) => self.go(path, String::new()),
            Some(Choice::Create(name)) => {
                let place = self.call("newLinkPath", json!({"target":name})).await?;
                let path = place["path"]
                    .as_str()
                    .context(t("Invalid path."))?
                    .to_owned();
                self.transition(move |ui| async move { ui.create_note(&path).await });
            }
            None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(typed: &str) -> Vec<String> {
        let paths = [
            "日誌/海.md",
            "計画/夏の海.md",
            "海辺.md",
            "山.md",
            "Trip.md",
        ];
        let alias = |path: &str, title: &str| Alias {
            path: path.into(),
            title: title.into(),
        };
        let aliases = vec![alias("山.md", "海の反対"), alias("Trip.md", "旅")];
        let notes = known(paths.map(String::from).to_vec(), aliases);
        let read = |choice| match choice {
            Choice::Open(path, title, _) if explorer::note_title(&path).ends_with(&title) => path,
            Choice::Open(path, title, _) => format!("{title} → {path}"),
            Choice::Create(name) => format!("+{name}"),
        };
        choices(&notes, typed).into_iter().map(read).collect()
    }

    #[test]
    fn the_nearest_name_comes_first_and_an_unknown_one_can_be_made() {
        assert_eq!(found(" ").len(), 5);
        assert_eq!(
            found("海"),
            [
                "日誌/海.md",
                "海辺.md",
                "海の反対 → 山.md",
                "計画/夏の海.md"
            ]
        );
        assert_eq!(found("海\u{3000}夏"), ["計画/夏の海.md", "+海\u{3000}夏"]);
        assert_eq!(found("海 計画"), ["計画/夏の海.md", "+海 計画"]);
        assert_eq!(found("反対 山"), ["山.md", "+反対 山"]);
        assert_eq!(found("計画"), ["計画/夏の海.md", "+計画"]);
        assert_eq!(found("trip.md"), ["Trip.md"]);
        assert_eq!(found("旅"), ["旅 → Trip.md"]);
        assert_eq!(found("川/瀬"), ["+川/瀬"]);
        assert!(found("川#瀬").is_empty());
    }
}
