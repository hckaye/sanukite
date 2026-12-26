use super::*;
use crate::commands::message;

impl Ui {
    fn agent_name(&self) -> &'static str {
        match self.agent.active() {
            Some(1) => "claude",
            Some(2) => "gemini",
            _ => "codex",
        }
    }
    pub fn reset_chat(&self) {
        self.conversation.take();
        clear(&self.messages);
        self.prompt.buffer().set_text("");
    }
    pub async fn stop_agent(&self) -> Result<()> {
        if let Some(id) = self.job.take() {
            self.call("agentStop", json!({"id":id})).await?;
        }
        Ok(())
    }
    pub fn wire_agent(&self) {
        let ui = self.clone();
        self.agent.connect_changed(move |_| {
            ui.spawn(|ui| async move {
                ui.stop_agent().await?;
                ui.reset_chat();
                ui.check_agents().await
            })
        });
        let ui = self.clone();
        self.send.connect_clicked(move |_| {
            ui.spawn(|ui| async move {
                if ui.sending.replace(true) {
                    return Ok(());
                }
                ui.send.set_sensitive(false);
                ui.agent.set_sensitive(false);
                ui.prompt.set_editable(false);
                let result = ui.query_agent().await;
                ui.send.set_sensitive(true);
                ui.agent.set_sensitive(true);
                ui.prompt.set_editable(true);
                ui.sending.set(false);
                result
            })
        });
    }
    async fn check_agents(&self) -> Result<()> {
        let available = self.call("agentAvailability", json!({})).await?;
        let ready = available[self.agent_name()].as_bool().unwrap_or_default();
        self.send.set_sensitive(ready && !self.sending.get());
        if !ready {
            self.report(t("The selected command-line tool is not installed."));
        } else {
            self.report("");
        }
        Ok(())
    }
    pub async fn toggle_agent(&self) -> Result<()> {
        self.chat.set_visible(!self.chat.is_visible());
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
        let name = self.agent_name();
        let root = self.root();
        let session = self.conversation.borrow().clone();
        if session.is_none() && !self.confirm(t("Send to AI"),
            &tr!("{1}\n{0} may send your message and notes it reads to the AI provider. Direct file edits bypass MCP approval.", name,root.display()),t("Send")).await{return Ok(())}
        self.save().await?;
        self.stop_agent().await?;
        // For an app, the core adds the rules of HTML apps and the form of an answer whose
        // files can be reviewed.
        let app = self.app_request.is_active();
        let started = self
            .call(
                "agentStart",
                json!({"agent":name,"prompt":prompt,"session":session,"app":app}),
            )
            .await?;
        let id = started["id"]
            .as_str()
            .context(t("Could not start the assistant."))?
            .to_owned();
        self.job.replace(Some(id.clone()));
        input.set_text("");
        self.messages.append(&message(&tr!("You\n{0}", prompt)));
        self.messages.append(&caption(name));
        let output = message(t("Running…"));
        self.messages.append(&output);
        loop {
            glib::timeout_future(Duration::from_millis(300)).await;
            if self.job.borrow().as_ref() != Some(&id) || self.root() != root {
                output.set_text(t("Stopped"));
                break;
            }
            let result = self.call("agentRead", json!({"id":id})).await?;
            if let Some(text) = result["text"].as_str().filter(|s| !s.is_empty()) {
                output.set_text(text)
            }
            if result["closed"] == true {
                if result["success"] == true {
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
