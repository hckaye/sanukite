use super::*;
use crate::commands::message;

mod options;
pub(crate) use options::{AgentSettings, Controls};

impl Ui {
    pub fn reset_chat(&self) {
        let job = self.job.take();
        let session = self.conversation.take();
        clear(&self.messages);
        if job.is_some() || session.is_some() {
            let root = self.root();
            self.spawn(move |_| async move {
                if let Some(id) = job {
                    Self::call_at(&root, "agentStop", json!({"id":id})).await?;
                }
                if let Some(id) = session {
                    Self::call_at(&root, "agentForget", json!({"session":id})).await?;
                }
                Ok(())
            });
        }
    }
    pub async fn stop_agent(&self) -> Result<()> {
        if let Some(id) = self.job.take() {
            self.call("agentStop", json!({"id":id})).await?;
        }
        Ok(())
    }
    pub fn wire_agent(&self) {
        self.wire_options();
        let composing = Rc::new(Cell::new(false));
        let active = composing.clone();
        self.prompt
            .connect_preedit_changed(move |_, text| active.set(!text.is_empty()));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && modifiers & gtk::accelerator_get_default_mod_mask()
                    == gdk::ModifierType::CONTROL_MASK
                && !composing.get()
            {
                if ui.send.is_sensitive() {
                    ui.send.emit_clicked();
                } else if let Some(needs) = ui.assistant.needs() {
                    ui.inform_with(needs, t("AI settings"), |ui| {
                        ui.dispatch("ai-settings");
                    });
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.prompt.add_controller(keys);
        let ui = self.clone();
        self.send.connect_clicked(move |_| {
            ui.spawn(|ui| async move {
                if ui.sending.replace(true) {
                    return Ok(());
                }
                ui.update_agent_controls();
                let result = ui.query_agent().await;
                ui.sending.set(false);
                ui.update_agent_controls();
                result
            })
        });
    }
    pub async fn toggle_agent(&self) -> Result<()> {
        self.show_panel(&self.chat, !self.chat.is_visible());
        if self.chat.is_visible() {
            self.prompt.grab_focus();
            self.check_agents().await?
        }
        Ok(())
    }
    async fn query_agent(&self) -> Result<()> {
        let input = self.prompt.buffer();
        let prompt = input
            .text(&input.start_iter(), &input.end_iter(), true)
            .to_string();
        ensure!(!prompt.trim().is_empty(), t("Enter a message."));
        let mut request = self.assistant.request()?;
        let title = self.assistant.title();
        let root = self.root();
        let session = self.conversation.borrow().clone();
        if session.is_none()
            && !self
                .confirm(
                    t("Send to AI"),
                    &self.assistant.confirm_text(&root),
                    t("Send"),
                )
                .await
        {
            return Ok(());
        }
        self.save().await?;
        self.stop_agent().await?;
        // For an app, the core adds the rules of HTML apps and the form of an answer whose
        // files can be reviewed.
        request["prompt"] = json!(prompt);
        request["session"] = json!(session);
        request["app"] = json!(self.app_request.is_active());
        let started = self.call("agentStart", request).await?;
        let id = started["id"]
            .as_str()
            .context(t("Could not start the assistant."))?
            .to_owned();
        self.job.replace(Some(id.clone()));
        self.messages.append(&message(&tr!("You\n{0}", prompt)));
        self.messages.append(&caption(&title));
        let output = message(t("Running…"));
        self.messages.append(&output);
        loop {
            glib::timeout_future(Duration::from_millis(300)).await;
            if self.job.borrow().as_ref() != Some(&id) || self.root() != root {
                output.set_text(t("Stopped"));
                break;
            }
            let result = self.call("agentRead", json!({"id":id})).await;
            if self.job.borrow().as_ref() != Some(&id) || self.root() != root {
                output.set_text(t("Stopped"));
                break;
            }
            let result = result?;
            if let Some(text) = result["text"].as_str().filter(|s| !s.is_empty()) {
                output.set_text(text)
            }
            if result["closed"] == true {
                if result["success"] == true {
                    input.set_text("");
                    self.conversation.replace(
                        result["session"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(String::from),
                    );
                    let apply = button(
                        t("Review replacement"),
                        t("Compare the selected text with the latest response."),
                    );
                    let ui = self.clone();
                    let answer = id.clone();
                    apply.connect_clicked(move |_| {
                        let key = id.clone();
                        ui.transition(move |ui| async move {
                            ensure!(
                                ui.job.borrow().as_ref() == Some(&key),
                                t("Select the latest response.")
                            );
                            ui.selection_command("", None, Some(&key)).await
                        });
                    });
                    self.messages.append(&apply);
                    let files = result["files"].as_array().map_or(0, Vec::len);
                    if files > 0 {
                        // Every file of the answer becomes a proposal. Nothing is written
                        // before the review approves it.
                        let offer = button(
                            &tr!("Review files ({0})", files),
                            t("Compare files before saving."),
                        );
                        let ui = self.clone();
                        offer.connect_clicked(move |_| {
                            let key = answer.clone();
                            ui.transition(move |ui| async move {
                                ensure!(
                                    ui.job.borrow().as_ref() == Some(&key),
                                    t("Select the latest response.")
                                );
                                let offered = ui
                                    .call("agentPropose", json!({"id":key,"files":true}))
                                    .await?;
                                ui.review_changes(false, Some(offered)).await
                            });
                        });
                        self.messages.append(&offer);
                    }
                    self.check_external().await?;
                } else {
                    self.stop_agent().await?;
                }
                break;
            }
        }
        Ok(())
    }
}
