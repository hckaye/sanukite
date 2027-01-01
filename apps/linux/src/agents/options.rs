use super::*;
use std::collections::BTreeMap;

const API: &str = "openai";
const NEEDS: &str = "The AI panel uses Codex, Claude Code or Gemini CLI on this computer, or an OpenAI-compatible API. Install one of them or enter an address.";

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Profile {
    model: String,
    efforts: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AgentSettings {
    provider: String,
    endpoint: String,
    protocol: String,
    profiles: BTreeMap<String, Profile>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            provider: "codex".into(),
            endpoint: String::new(),
            protocol: "chat".into(),
            profiles: BTreeMap::new(),
        }
    }
}

impl AgentSettings {
    fn active(&mut self) -> &mut Profile {
        self.profiles.entry(self.provider.clone()).or_default()
    }

    fn model(&self) -> &str {
        self.profiles
            .get(&self.provider)
            .map_or("", |p| p.model.as_str())
    }

    fn effort(&self) -> &str {
        if self.provider == "gemini" {
            return "";
        }
        self.profiles
            .get(&self.provider)
            .and_then(|p| p.efforts.get(&p.model))
            .map_or("", String::as_str)
    }
}

fn valid_endpoint(value: &str) -> bool {
    sanukite::ai_endpoint(value).is_ok()
}

fn update_protocol(endpoint: &gtk::Entry, protocol: &gtk::DropDown) {
    let fixed = sanukite::ai_endpoint(endpoint.text().trim())
        .ok()
        .and_then(|url| {
            let path = url.path().trim_end_matches('/');
            if path.ends_with("/chat/completions") {
                Some(0)
            } else if path.ends_with("/responses") {
                Some(1)
            } else {
                None
            }
        });
    if let Some(index) = fixed {
        protocol.set_selected(index);
    }
    protocol.set_sensitive(fixed.is_none());
}

fn unencrypted(value: &str, key: &str) -> bool {
    !key.is_empty() && sanukite::ai_endpoint(value).is_ok_and(|url| url.scheme() == "http")
}

fn field(row: &gtk::Box, title: &'static str, width: i32) -> (gtk::Entry, gtk::Button) {
    let label = gtk::Label::new(Some(title));
    let entry = named(gtk::Entry::new(), title);
    label.set_mnemonic_widget(Some(&entry));
    entry.set_width_chars(width);
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some(t("Default")));
    let select = tr!("Select {0}", title);
    let button = named(
        gtk::Button::builder().child(&icon(Icon::Unfold)).build(),
        &select,
    );
    button.set_tooltip_text(Some(&select));
    let control = gtk::Box::new(Horizontal, 0);
    control.add_css_class("linked");
    control.append(&entry);
    control.append(&button);
    row.append(&label);
    row.append(&control);
    (entry, button)
}

pub(crate) struct Controls {
    settings: RefCell<AgentSettings>,
    // Never serialize the credential or a model list returned by the server.
    key: RefCell<String>,
    models: RefCell<Vec<String>>,
    efforts: RefCell<Vec<String>>,
    options_ready: Cell<bool>,
    options_revision: Cell<u64>,
    loading: Cell<bool>,
    ready: Cell<bool>,
    checked: Cell<bool>,
    save: RefCell<Option<glib::SourceId>>,
    provider: gtk::ComboBoxText,
    connection: gtk::Button,
    status: gtk::Label,
    row: gtk::Box,
    /// Says what the panel needs while no AI can answer.
    setup: gtk::Box,
    model: gtk::Entry,
    select_model: gtk::Button,
    fetch: gtk::Button,
    effort_row: gtk::Box,
    effort: gtk::Entry,
    select_effort: gtk::Button,
    stop: gtk::Button,
    reset: gtk::Button,
    review: gtk::Button,
}

impl Controls {
    pub(crate) fn new(chat: &gtk::Box, mut settings: AgentSettings) -> Self {
        let header = gtk::Box::new(Horizontal, 6);
        let provider = choice(t("AI panel"));
        for (id, title) in [
            ("codex", "Codex"),
            ("claude", "Claude Code"),
            ("gemini", "Gemini CLI"),
            (API, t("OpenAI-compatible")),
        ] {
            provider.append(Some(id), title);
        }
        if !provider.set_active_id(Some(&settings.provider)) {
            settings.provider = "codex".into();
            provider.set_active(Some(0));
        }
        if !valid_endpoint(&settings.endpoint) {
            settings.endpoint.clear();
        }
        if settings.protocol != "responses" {
            settings.protocol = "chat".into();
        }
        let connection = button(t("Connection…"), t("OpenAI-compatible API"));
        let status = caption("");
        status.set_wrap(true);
        status.set_lines(2);
        // It has a line of its own, and none while there is nothing to say.
        status.set_visible(false);
        status.connect_label_notify(|status| status.set_visible(!status.label().is_empty()));
        let gap = gtk::Box::new(Horizontal, 0);
        gap.set_hexpand(true);
        status.add_css_class("dim-label");
        let stop = button(t("Stop"), t("Stop generation"));
        stop.set_sensitive(false);
        let reset = button(t("New chat"), t("New chat"));
        let review = button(t("Suggested changes"), t("Suggested changes"));
        header.append(&provider);
        header.append(&connection);
        header.append(&gap);
        header.append(&stop);
        header.append(&reset);
        header.append(&review);
        chat.append(&header);

        let row = gtk::Box::new(Horizontal, 8);
        let (model, select_model) = field(&row, t("Model"), 12);
        let fetch = named(
            gtk::Button::builder().child(&icon(Icon::Reload)).build(),
            t("Fetch models"),
        );
        fetch.set_tooltip_text(Some(t("Fetch models")));
        row.append(&fetch);
        let effort_row = gtk::Box::new(Horizontal, 8);
        let (effort, select_effort) = field(&effort_row, t("Reasoning effort"), 6);
        row.append(&effort_row);
        chat.append(&row);
        chat.append(&status);
        let setup = gtk::Box::new(Vertical, 8);
        setup.set_visible(false);
        setup.set_margin_top(8);
        let needs = crate::commands::message(t(NEEDS));
        needs.set_selectable(false);
        needs.add_css_class("dim-label");
        setup.append(&needs);
        chat.append(&setup);
        let controls = Self {
            settings: RefCell::new(settings),
            key: RefCell::default(),
            models: RefCell::default(),
            efforts: RefCell::default(),
            options_ready: Cell::default(),
            options_revision: Cell::default(),
            loading: Cell::default(),
            ready: Cell::default(),
            checked: Cell::default(),
            save: RefCell::default(),
            provider,
            connection,
            status,
            row,
            setup,
            model,
            select_model,
            fetch,
            effort_row,
            effort,
            select_effort,
            stop,
            reset,
            review,
        };
        controls.restore();
        controls
    }

    fn restore(&self) {
        self.loading.set(true);
        self.options_ready.set(false);
        let settings = self.settings.borrow();
        let api = settings.provider == API;
        self.connection.set_visible(api);
        self.fetch.set_visible(api);
        self.fetch.set_sensitive(!settings.endpoint.is_empty());
        self.select_model
            .set_visible(!api || !self.models.borrow().is_empty());
        self.effort_row.set_visible(false);
        self.model
            .set_placeholder_text(Some(if api { t("Model ID") } else { t("Default") }));
        self.model.set_text(settings.model());
        self.effort.set_text(settings.effort());
        self.status(if api { &settings.endpoint } else { "" });
        self.ready.set(api);
        self.loading.set(false);
    }

    fn status(&self, text: &str) {
        self.status.set_text(text);
        self.status
            .set_tooltip_text((!text.is_empty()).then_some(text));
    }

    /// Who answers now, and the address of the API that was entered.
    pub(crate) fn state(&self) -> (String, String) {
        let name = self.provider.active_text().unwrap_or_default();
        (name.to_string(), self.settings.borrow().endpoint.clone())
    }

    /// Why nobody can answer yet, while the panel says what to do about it.
    pub(super) fn needs(&self) -> Option<&'static str> {
        let missing = self.settings.borrow().provider != API && !self.ready.get();
        self.setup.is_visible().then(|| match missing {
            true => t("The selected command-line tool is not installed."),
            false => t(NEEDS),
        })
    }

    pub(super) fn title(&self) -> String {
        let settings = self.settings.borrow();
        let title = self.provider.active_text().unwrap_or_default();
        if settings.model().is_empty() {
            title.to_string()
        } else {
            format!("{title} · {}", settings.model())
        }
    }

    fn connection_params(&self) -> Result<Value> {
        let settings = self.settings.borrow();
        ensure!(
            settings.provider == API && valid_endpoint(&settings.endpoint),
            t("Enter the API URL.")
        );
        Ok(json!({
            "endpoint": settings.endpoint,
            "protocol": settings.protocol,
            "apiKey": *self.key.borrow(),
        }))
    }

    pub(super) fn request(&self) -> Result<Value> {
        let settings = self.settings.borrow();
        let mut request = if settings.provider == API {
            let params = self.connection_params()?;
            ensure!(!settings.model().is_empty(), t("Enter a model ID."));
            params
        } else {
            json!({})
        };
        request["agent"] = json!(settings.provider);
        request["model"] = json!(settings.model());
        let levels = self.efforts.borrow();
        let effort = if levels.is_empty() {
            ""
        } else {
            settings.effort()
        };
        ensure!(
            effort.is_empty() || levels.iter().any(|v| v == effort),
            t("Unsupported reasoning effort.")
        );
        request["effort"] = json!(effort);
        Ok(request)
    }

    pub(super) fn confirm_text(&self, root: &Path) -> String {
        let settings = self.settings.borrow();
        if settings.provider != API {
            return tr!(
                "{1}\n{0} may send your message and notes it reads to the AI provider. Direct file edits bypass MCP approval.",
                self.title(),
                root.display()
            );
        }
        let mut text = tr!(
            "Send this conversation to {0}?\n{1}",
            settings.endpoint,
            settings.model()
        );
        if unencrypted(&settings.endpoint, &self.key.borrow()) {
            text.push('\n');
            text.push_str(t("HTTP sends the API key without encryption."));
        }
        text
    }
}

impl Ui {
    pub(super) fn wire_options(&self) {
        let controls = &self.assistant;
        self.wire(&controls.stop, "stop");
        self.wire(&controls.reset, "reset");
        self.wire(&controls.review, "changes");
        let ui = self.clone();
        controls.provider.connect_changed(move |provider| {
            let Some(id) = provider.active_id() else {
                return;
            };
            let c = &ui.assistant;
            if id.as_str() == c.settings.borrow().provider {
                return;
            }
            ui.reset_chat();
            c.settings.borrow_mut().provider = id.to_string();
            c.models.borrow_mut().clear();
            c.restore();
            ui.save_options_soon();
            ui.update_agent_controls();
            ui.spawn(|ui| async move { ui.check_agents().await });
        });
        let ui = self.clone();
        controls.model.connect_changed(move |entry| {
            let c = &ui.assistant;
            if c.loading.get() {
                return;
            }
            c.settings.borrow_mut().active().model = entry.text().trim().into();
            c.loading.set(true);
            c.effort.set_text(c.settings.borrow().effort());
            c.loading.set(false);
            ui.refresh_agent_options(true);
            ui.save_options_soon();
        });
        let ui = self.clone();
        controls.effort.connect_changed(move |entry| {
            let c = &ui.assistant;
            if c.loading.get() {
                return;
            }
            let mut settings = c.settings.borrow_mut();
            let profile = settings.active();
            let value = entry.text();
            if value.trim().is_empty() {
                profile.efforts.remove(&profile.model);
            } else {
                profile
                    .efforts
                    .insert(profile.model.clone(), value.trim().into());
            }
            ui.save_options_soon();
        });
        for (button, model) in [
            (&controls.select_model, true),
            (&controls.select_effort, false),
        ] {
            let ui = self.clone();
            button.connect_clicked(move |_| {
                ui.spawn(move |ui| async move { ui.select_option(model).await });
            });
        }
        let ui = self.clone();
        controls.connection.connect_clicked(move |_| {
            ui.spawn(|ui| async move { ui.edit_connection(&ui.win).await });
        });
        let ui = self.clone();
        controls.fetch.connect_clicked(move |button| {
            button.set_sensitive(false);
            ui.spawn(|ui| async move {
                let result = ui.load_models().await;
                ui.assistant
                    .fetch
                    .set_sensitive(!ui.assistant.settings.borrow().endpoint.is_empty());
                result
            });
        });
    }

    fn save_options_soon(&self) {
        if let Some(id) = self.assistant.save.take() {
            id.remove();
        }
        let ui = self.clone();
        self.assistant
            .save
            .replace(Some(glib::timeout_add_local_once(
                Duration::from_millis(300),
                move || {
                    ui.assistant.save.take();
                    if let Err(e) = Session::save_assistant(ui.assistant.settings.borrow().clone())
                    {
                        ui.report(&e.to_string());
                    }
                },
            )));
    }

    pub(crate) fn flush_options(&self) -> Result<()> {
        if let Some(id) = self.assistant.save.take() {
            id.remove();
            Session::save_assistant(self.assistant.settings.borrow().clone())?;
        }
        Ok(())
    }

    pub(super) fn update_agent_controls(&self) {
        let c = &self.assistant;
        let idle = !self.sending.get();
        c.provider.set_sensitive(idle);
        c.connection.set_sensitive(idle);
        c.row.set_sensitive(idle);
        c.reset.set_sensitive(idle);
        c.stop.set_sensitive(!idle);
        self.app_request.set_sensitive(idle);
        self.prompt.set_editable(idle);
        self.send
            .set_sensitive(idle && c.ready.get() && c.options_ready.get());
        let settings = c.settings.borrow();
        let address = settings.provider != API || !settings.endpoint.is_empty();
        c.setup
            .set_visible(c.checked.get() && !(c.ready.get() && address));
    }

    pub(super) async fn check_agents(&self) -> Result<()> {
        let c = &self.assistant;
        if c.setup.first_child() == c.setup.last_child() {
            let open = button(t("AI settings"), t("AI settings"));
            open.set_halign(gtk::Align::Start);
            open.add_css_class("suggested-action");
            self.wire(&open, "ai-settings");
            c.setup.append(&open);
        }
        self.refresh_agent_options(false);
        if c.settings.borrow().provider != API {
            let available = self.call("agentAvailability", json!({})).await?;
            let settings = c.settings.borrow();
            if settings.provider != API {
                c.ready
                    .set(available[&settings.provider].as_bool().unwrap_or_default());
                c.status(if c.ready.get() {
                    ""
                } else {
                    t("The selected command-line tool is not installed.")
                });
            }
        }
        c.checked.set(true);
        self.update_agent_controls();
        Ok(())
    }

    fn refresh_agent_options(&self, debounce: bool) {
        let c = &self.assistant;
        let revision = c.options_revision.get().wrapping_add(1);
        c.options_revision.set(revision);
        c.options_ready.set(false);
        c.effort_row.set_sensitive(false);
        self.update_agent_controls();
        self.spawn(move |ui| async move {
            if debounce {
                glib::timeout_future(Duration::from_millis(160)).await;
            }
            let c = &ui.assistant;
            if revision != c.options_revision.get() {
                return Ok(());
            }
            let params = {
                let settings = c.settings.borrow();
                json!({"agent": settings.provider, "model": settings.model()})
            };
            // This operation only reads the local catalog. Remote lists require a click.
            let result = ui.call("agentOptions", params).await;
            if revision != c.options_revision.get() {
                return Ok(());
            }
            let options = result?;
            if c.settings.borrow().provider != API {
                c.models
                    .replace(serde_json::from_value(options["models"].clone())?);
            }
            let mut levels: Vec<String> = serde_json::from_value(options["efforts"].clone())?;
            levels.retain(|level| !level.is_empty());
            c.effort_row.set_visible(!levels.is_empty());
            c.effort_row.set_sensitive(true);
            if !levels
                .iter()
                .any(|level| level == c.settings.borrow().effort())
            {
                c.effort.set_text("");
            }
            c.efforts.replace(levels);
            c.options_ready.set(true);
            ui.update_agent_controls();
            Ok(())
        });
    }

    async fn select_option(&self, model: bool) -> Result<()> {
        let c = &self.assistant;
        let remote = model && c.settings.borrow().provider == API;
        let mut items: Vec<String> = if model {
            c.models.borrow().clone()
        } else {
            c.efforts.borrow().clone()
        };
        if self.sending.get() || !self.chat.is_visible() {
            return Ok(());
        }
        let (title, entry) = if model {
            (t("Select model"), &c.model)
        } else {
            (t("Select reasoning effort"), &c.effort)
        };
        items.retain(|s| !s.is_empty());
        if !remote {
            items.insert(0, t("Default").into());
        }
        if let Some(index) = self.pick(title, items.clone()).await {
            entry.set_text(if !remote && index == 0 {
                ""
            } else {
                &items[index]
            });
            entry.set_position(-1);
        }
        Ok(())
    }

    async fn load_models(&self) -> Result<()> {
        let c = &self.assistant;
        let params = c.connection_params()?;
        let endpoint = params["endpoint"].as_str().unwrap_or_default();
        let insecure = unencrypted(endpoint, &c.key.borrow());
        if insecure
            && !self
                .confirm(
                    t("Fetch models"),
                    &format!(
                        "{}\n{}",
                        endpoint,
                        t("HTTP sends the API key without encryption.")
                    ),
                    t("Fetch models"),
                )
                .await
        {
            return Ok(());
        }
        let root = self.root();
        let current = c.model.text();
        let response = self.call("agentModels", params.clone()).await;
        if self.root() != root || !matches!(c.connection_params(), Ok(value) if value == params) {
            return Ok(());
        }
        let models: Vec<String> = serde_json::from_value(response?)?;
        ensure!(!models.is_empty(), t("No models found. Enter a model ID."));
        c.models.replace(models);
        c.select_model.set_visible(true);
        if c.model.text() == current {
            self.select_option(true).await?;
        }
        Ok(())
    }

    pub(crate) async fn edit_connection(&self, parent: &impl IsA<gtk::Window>) -> Result<()> {
        let c = &self.assistant;
        let fields = gtk::Box::new(Vertical, 12);
        let endpoint = gtk::Entry::new();
        endpoint.set_input_purpose(gtk::InputPurpose::Url);
        endpoint.set_width_chars(32);
        endpoint.set_text(&c.settings.borrow().endpoint);
        settings::row(&fields, t("API URL"), &endpoint);
        let protocol = gtk::DropDown::from_strings(&["Chat Completions", "Responses"]);
        protocol.set_selected(u32::from(c.settings.borrow().protocol == "responses"));
        update_protocol(&endpoint, &protocol);
        settings::row(&fields, t("API type"), &protocol);
        let key = gtk::PasswordEntry::new();
        key.set_width_chars(32);
        key.set_show_peek_icon(true);
        key.set_text(&c.key.borrow());
        settings::row(&fields, t("API key (optional)"), &key);
        let clear_key = key.clone();
        let type_picker = protocol.clone();
        endpoint.connect_changed(move |entry| {
            clear_key.set_text("");
            update_protocol(entry, &type_picker);
        });
        let clear_key = key.clone();
        protocol.connect_selected_notify(move |_| clear_key.set_text(""));
        let error = gtk::Label::new(Some(t(
            "Enter an HTTP or HTTPS endpoint without credentials, query or fragment.",
        )));
        error.set_wrap(true);
        error.add_css_class("error");
        error.set_visible(false);
        fields.append(&error);
        let dialog = self.dialog_in(parent, t("OpenAI-compatible API"), &fields);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog.add_button(t("Apply"), gtk::ResponseType::Accept);
        let url = loop {
            if dialog.run_future().await != gtk::ResponseType::Accept {
                dialog.close();
                return Ok(());
            }
            let url = endpoint.text().trim().to_owned();
            if valid_endpoint(&url) || (url.is_empty() && key.text().is_empty()) {
                break url;
            }
            error.set_visible(true);
            endpoint.grab_focus();
        };
        dialog.close();
        let protocol = if protocol.selected() == 1 {
            "responses"
        } else {
            "chat"
        };
        let secret = key.text().trim().to_owned();
        key.set_text("");
        {
            let mut settings = c.settings.borrow_mut();
            if url == settings.endpoint
                && protocol == settings.protocol
                && secret == *c.key.borrow()
            {
                return Ok(());
            }
            if url != settings.endpoint && !settings.endpoint.is_empty() {
                settings.profiles.remove(API);
            }
            settings.endpoint = url;
            settings.protocol = protocol.into();
        }
        c.key.replace(secret);
        if c.settings.borrow().provider == API {
            c.models.borrow_mut().clear();
            self.reset_chat();
            c.restore();
            self.refresh_agent_options(false);
        }
        self.save_options_soon();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_effort_follows_the_model_and_provider() {
        let mut settings = AgentSettings::default();
        let profile = settings.active();
        profile.model = "a".into();
        profile.efforts.insert("a".into(), "high".into());
        settings.active().model = "b".into();
        assert_eq!(settings.effort(), "");
        settings.active().model = "a".into();
        assert_eq!(settings.effort(), "high");
        settings.provider = "claude".into();
        settings.active().model = "a".into();
        assert_eq!(settings.effort(), "");
    }
}
