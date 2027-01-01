use super::*;

#[derive(Deserialize)]
struct Property {
    name: String,
    kind: String,
    value: String,
    editable: bool,
}

const TYPES: &[(&str, &str)] = &[
    ("text", "Text"),
    ("list", "List"),
    ("number", "Number"),
    ("checkbox", "Checkbox"),
    ("date", "Date"),
    ("datetime", "Date and time"),
];

// GTK counts characters. Leave the body and its selection marks in the buffer.
fn change<'a>(before: &str, after: &'a str) -> (i32, i32, &'a str) {
    let prefix: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let tail: usize = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let start = before[..prefix].chars().count() as i32;
    let end = start + before[prefix..before.len() - tail].chars().count() as i32;
    (start, end, &after[prefix..after.len() - tail])
}

fn apply_change(buffer: &gtk::TextBuffer, before: &str, after: &str) {
    let (start, end, replacement) = change(before, after);
    let mut at = buffer.iter_at_offset(start);
    buffer.begin_user_action();
    if start != end {
        buffer.delete(&mut at, &mut buffer.iter_at_offset(end));
    }
    if !replacement.is_empty() {
        buffer.insert(&mut at, replacement);
    }
    buffer.end_user_action();
}

struct ValueField {
    entry: gtk::Entry,
    multiline: gtk::TextView,
    checkbox: gtk::CheckButton,
    stack: gtk::Stack,
}

impl ValueField {
    fn new() -> Self {
        let entry = named(gtk::Entry::new(), t("Value"));
        let multiline = named(
            gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .accepts_tab(false)
                .left_margin(8)
                .right_margin(8)
                .top_margin(6)
                .bottom_margin(6)
                .build(),
            t("Value"),
        );
        let editor = scroll(&multiline);
        editor.set_height_request(98);
        let checkbox = gtk::CheckButton::with_label(t("Checked"));
        let stack = gtk::Stack::new();
        stack.set_vhomogeneous(false);
        stack.add_named(&entry, Some("single"));
        stack.add_named(&editor, Some("multi"));
        stack.add_named(&checkbox, Some("checkbox"));
        Self {
            entry,
            multiline,
            checkbox,
            stack,
        }
    }

    fn value(&self) -> String {
        match self.stack.visible_child_name().as_deref() {
            Some("checkbox") => self.checkbox.is_active().to_string(),
            Some("multi") => {
                let text = self.multiline.buffer();
                text.text(&text.start_iter(), &text.end_iter(), true)
                    .to_string()
            }
            _ => self.entry.text().trim().to_owned(),
        }
    }

    fn show(&self, kind: &str, value: &str) {
        match kind {
            "checkbox" => {
                self.checkbox.set_active(value == "true");
                self.stack.set_visible_child_name("checkbox");
            }
            "text" | "list" => {
                self.multiline.buffer().set_text(value);
                self.stack.set_visible_child_name("multi");
            }
            _ => {
                self.entry.set_placeholder_text(match kind {
                    "date" => Some("YYYY-MM-DD"),
                    "datetime" => Some("YYYY-MM-DDTHH:mm"),
                    _ => None,
                });
                self.entry.set_text(value);
                self.stack.set_visible_child_name("single");
            }
        }
    }
}

impl Ui {
    pub fn properties(&self) {
        self.lock_editor(false, |ui| async move {
            let revision = ui.generation.get();
            let source = ui.snapshot();
            let properties: Vec<Property> = serde_json::from_value(
                ui.call("properties", json!({"text":source.as_str()}))
                    .await?,
            )?;
            let original = if properties.is_empty() {
                None
            } else {
                let mut rows = vec![t("Add property…").to_owned()];
                rows.extend(properties.iter().map(|p| {
                    let value = p.value.lines().collect::<Vec<_>>().join(", ");
                    format!("{}    {value:.150}", p.name)
                }));
                let Some(index) = ui.pick(t("Properties"), rows).await else {
                    return Ok(());
                };
                index.checked_sub(1).and_then(|i| properties.get(i))
            };
            if let Some(property) = original.filter(|p| !p.editable) {
                let body = commands::viewer(&property.name, &property.value, false);
                if ui.ask(t("Properties"), &body, t("Edit source"), "").await
                    == gtk::ResponseType::Accept
                {
                    ui.set_mode(Mode::Source);
                }
                return Ok(());
            }
            let Some(next) = ui.property_form(source.as_str(), original).await? else {
                return Ok(());
            };
            ensure!(
                revision == ui.generation.get()
                    && !ui.composing.get()
                    && !ui.injecting.get()
                    && source.as_str() == ui.snapshot().as_str(),
                t("The note changed. Reopen its properties.")
            );
            if next != source.as_str() {
                if ui.mode.get() == Mode::Read {
                    ui.set_mode(ui.edit_mode.get());
                }
                // GtkSourceView updates its Undo action as the buffer changes.
                ui.set_editable(true);
                apply_change(ui.text().upcast_ref(), source.as_str(), &next);
            }
            Ok(())
        });
    }

    async fn property_form(
        &self,
        text: &str,
        original: Option<&Property>,
    ) -> Result<Option<String>> {
        let fields = gtk::Box::new(Vertical, 10);
        let name = gtk::Entry::new();
        name.set_width_chars(26);
        if let Some(prop) = original {
            name.set_text(&prop.name);
        }
        settings::row(&fields, t("Name"), &name);
        let labels: Vec<_> = TYPES.iter().map(|&(_, title)| t(title)).collect();
        let kind = gtk::DropDown::from_strings(&labels);
        let selected = original
            .and_then(|p| TYPES.iter().position(|(id, _)| *id == p.kind))
            .unwrap_or(0);
        kind.set_selected(selected as u32);
        settings::row(&fields, t("Type"), &kind);
        let value = Rc::new(ValueField::new());
        value.show(TYPES[selected].0, original.map_or("", |p| p.value.as_str()));
        fields.append(&caption(t("Value")));
        fields.append(&value.stack);
        let input = value.clone();
        kind.connect_selected_notify(move |kind| {
            if let Some(&(id, _)) = TYPES.get(kind.selected() as usize) {
                input.show(id, &input.value());
            }
        });
        let warning = gtk::Label::new(None);
        warning.set_wrap(true);
        warning.set_visible(false);
        warning.add_css_class("error");
        fields.append(&warning);
        let title = if original.is_some() {
            t("Edit property")
        } else {
            t("Add property")
        };
        let dialog = self.dialog(title, &fields);
        if original.is_some() {
            dialog
                .add_button(t("Delete…"), gtk::ResponseType::No)
                .add_css_class("destructive-action");
        }
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog
            .add_button(t("Apply"), gtk::ResponseType::Accept)
            .add_css_class("suggested-action");
        let result = loop {
            let remove = match dialog.run_future().await {
                gtk::ResponseType::Accept => false,
                gtk::ResponseType::No if original.is_some() => {
                    let title = commands::message(&original.unwrap().name);
                    if self
                        .ask_in(&dialog, t("Delete property?"), &title, t("Delete"), "")
                        .await
                        != gtk::ResponseType::Accept
                    {
                        continue;
                    }
                    true
                }
                _ => break None,
            };
            let field = name.text();
            let kind = TYPES[kind.selected() as usize].0;
            let content = value.value();
            if !remove
                && original.is_some_and(|p| {
                    p.name == field.as_str() && p.kind == kind && p.value == content
                })
            {
                break None;
            }
            let mut args = json!({
                "text":text, "name":field.as_str(), "kind":kind,
                "value":content, "remove":remove
            });
            if let Some(old) = original {
                args["originalName"] = json!(old.name);
                if remove {
                    args["name"] = json!(old.name);
                }
            }
            match self.call("setProperty", args).await {
                Ok(answer) => break answer["text"].as_str().map(str::to_owned),
                Err(e) => {
                    warning.set_text(&e.to_string());
                    warning.set_visible(true);
                }
            }
        };
        dialog.close();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_yaml_change_is_recorded_in_the_text_buffer() {
        let body = "日本語と📚\r\n";
        let front = "---\r\n題: 本\r\n---\r\n";
        let before = format!("{front}{body}");
        let after = before.replace("本\r\n---", "棚\r\n---");
        assert_eq!(change(&before, &after), (8, 9, "棚"));
        assert_eq!(change(body, &before), (0, 0, front));
        assert_eq!(change(&before, body), (0, front.chars().count() as i32, ""));
    }

    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn changing_a_property_is_one_undo_and_preserves_the_body_selection() {
        let before = "---\ntitle: 日記\n---\n未保存の本文";
        let after = before.replace("日記", "旅の日記");
        let buffer = gtk::TextBuffer::default();
        buffer.set_text(before);
        buffer.set_enable_undo(true);
        let mut start = buffer.end_iter();
        start.backward_chars(2);
        buffer.select_range(&start, &buffer.end_iter());
        apply_change(&buffer, before, &after);
        let text = || buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        assert_eq!(text(), after);
        let (a, b) = buffer.selection_bounds().unwrap();
        assert_eq!(buffer.text(&a, &b, true), "本文");
        buffer.undo();
        assert_eq!(text(), before);
        buffer.redo();
        assert_eq!(text(), after);
    }
}
