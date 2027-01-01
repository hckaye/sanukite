use super::*;
use crate::commands::{differences, message, viewer};
use std::io::Write;
use std::process::{Command, Stdio};

pub(crate) enum Secret {
    Store(String),
    Load,
    Clear,
}

fn credential(binding: &Value) -> Result<String> {
    Ok(binding["credentials"]
        .as_str()
        .context(t("Authorization failed."))?
        .to_owned())
}

pub(crate) async fn secret(root: PathBuf, action: Secret) -> Result<String> {
    gio::spawn_blocking(move || {
        let mut cmd = Command::new("/usr/bin/secret-tool");
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        match &action {
            Secret::Store(_) => cmd.args(["store", "--label=Sanukite Sync"]),
            Secret::Load => cmd.arg("lookup"),
            Secret::Clear => cmd.arg("clear"),
        };
        cmd.args(["application", "org.sanukite.Desktop", "vault"])
            .arg(root);
        let mut child = cmd
            .spawn()
            .context(t("Install libsecret-tools and enable Secret Service."))?;
        if let Secret::Store(body) = action {
            child.stdin.take().unwrap().write_all(body.as_bytes())?;
        }
        let result = child.wait_with_output()?;
        ensure!(
            result.status.success(),
            t("Unlock Secret Service or check permissions.")
        );
        Ok(String::from_utf8(result.stdout)?.trim_end().to_string())
    })
    .await
    .map_err(|_| anyhow::anyhow!(t("Cannot access credentials.")))?
}

/// The credentials are stored under the path of the vault. Bring them along when the folder
/// was renamed or moved.
pub(crate) async fn stored_secret(root: PathBuf) -> Result<String> {
    let found = secret(root.clone(), Secret::Load).await;
    if found.is_err() {
        for old in Ui::earlier_roots(&root).await {
            if let Ok(key) = secret(old.clone(), Secret::Load).await {
                secret(root, Secret::Store(key.clone())).await?;
                secret(old, Secret::Clear).await?;
                return Ok(key);
            }
        }
    }
    found
}

fn path_of(conflict: &Value) -> String {
    conflict["path"].as_str().unwrap_or_default().to_owned()
}

impl Ui {
    /// Paths that this vault had before, the latest first.
    pub(crate) async fn earlier_roots(root: &Path) -> Vec<PathBuf> {
        let found = Self::call_at(root, "movedFrom", json!({})).await;
        found
            .ok()
            .and_then(|paths| serde_json::from_value(paths).ok())
            .unwrap_or_default()
    }
    pub fn cancel_watch(&self) {
        self.waiting.set(false);
        self.subscription
            .set(self.subscription.get().wrapping_add(1));
    }

    // One pending WebSocket read per bound Server. Reuse the durable cursor on
    // reconnect. Other providers use their normal foreground refresh schedule.
    fn watch(&self, credentials: String) {
        if self.waiting.replace(true) {
            return;
        }
        let subscription = self.subscription.get();
        self.spawn(move |ui| async move {
            let event = ui.call("watch", json!({"credentials":credentials})).await;
            if ui.close.get() || ui.subscription.get() != subscription {
                return Ok(());
            }
            ui.waiting.set(false);
            if event.is_ok() {
                ui.synchronize().await?;
            }
            Ok(())
        });
    }

    pub async fn sync_credentials(&self) -> Result<String> {
        let credentials = stored_secret(self.root()).await?;
        if self.config.borrow().peer.as_deref() == Some(managed::OFFICIAL) {
            let account: Value = serde_json::from_str(&credentials)?;
            return credential(&account);
        }
        Ok(credentials)
    }
    pub fn set_sync_status(&self, status: &str) {
        *self.status.borrow_mut() = status.to_owned();
        if !self.dirty.get() {
            self.state.set_label(status);
        }
    }

    // The reason stays available after the message at the bottom of the window is gone.
    fn set_sync_failure(&self, reason: Option<String>) {
        if reason.is_none() {
            self.forget_sync_problem();
        }
        self.state
            .set_tooltip_text(Some(reason.as_deref().unwrap_or(t("Save and sync"))));
        self.sync_failure.replace(reason);
    }

    pub async fn synchronize(&self) -> Result<()> {
        self.sync_once(false).await
    }

    /// `asked` by somebody who waits for it, and not by the clock or by a save.
    async fn sync_once(&self, asked: bool) -> Result<()> {
        if self.config.borrow().os_folder
            || self.config.borrow().peer.is_none()
            || self.composing.get()
            || self.dirty.get()
            || self.syncing.replace(true)
        {
            return Ok(());
        }
        let root = self.root();
        let result = async {
            // Reopening a Vault must not unlock secrets, start a watch, or
            // initiate network requests for a connection awaiting approval.
            let status = self.call("status", json!({})).await?;
            if status["review"] == true || status["linked"] != true {
                return Ok::<_, anyhow::Error>(status);
            }
            self.state.set_label(t("Syncing"));
            let credentials = self.sync_credentials().await?;
            let update = self
                .call("sync", json!({"credentials":credentials}))
                .await?;
            if update["review"] != true
                && update["linked"] == true
                && self.config.borrow().peer.as_deref() == Some("Sanukite Server")
            {
                self.watch(credentials);
            }
            Ok(update)
        }
        .await;
        self.syncing.set(false);
        let label = match &result {
            Err(error) if sanukite::temporary(error) => t("Sync failed · Retrying"),
            Err(_) => t("Needs attention"),
            Ok(s) if s["review"] == true => {
                self.cancel_watch();
                t(sync_review::REVIEW)
            }
            Ok(s) if s["linked"] != true => {
                self.cancel_watch();
                t("Reconnect to sync")
            }
            Ok(s) if s["conflicts"] != 0 => t("Needs attention"),
            Ok(s) if s["drafts"] != 0 => t("Review drafts"),
            Ok(s) if s["pending"] != 0 || self.dirty.get() => t("Waiting to send"),
            Ok(s) if s["held"] != 0 => t("Needs attention"),
            Ok(_) => t("Synced"),
        };
        self.set_sync_status(label);
        self.set_sync_failure(result.as_ref().err().map(ToString::to_string));
        let update = match result {
            Ok(update) => update,
            Err(error) => {
                self.report_sync(&error, asked);
                return Ok(());
            }
        };
        if update["received"].as_u64().unwrap_or_default() > 0 {
            self.check_external().await?;
            if self.root() == root {
                self.refresh().await?;
            }
        }
        Ok(())
    }

    pub async fn sync_menu(&self) -> Result<()> {
        self.after_sync().await?;
        ensure!(
            !self.busy.get() && !self.syncing.replace(true),
            t("Another operation is in progress.")
        );
        // Hold the same gate as automatic sync and Vault switching, including
        // while an external browser, keyring or confirmation dialog is open.
        let result = self.sync_settings().await;
        self.syncing.set(false);
        if result? {
            self.sync_once(true).await?;
        }
        Ok(())
    }

    pub async fn disconnect(&self) -> Result<()> {
        self.call("disconnect", json!({})).await?;
        self.cancel_watch();
        {
            let mut config = self.config.borrow_mut();
            config.peer = None;
            config.peer_target.clear();
        }
        self.set_sync_status(t("Saved"));
        self.set_sync_failure(None);
        let saved = self.remember();
        secret(self.root(), Secret::Clear).await.context(t(
            "Sync stopped, but Secret Service could not remove the credentials.",
        ))?;
        saved
    }

    async fn sync_settings(&self) -> Result<bool> {
        let peer = self.config.borrow().peer.clone();
        if let Some(peer) = peer {
            self.save().await?;
            let state = self.call("syncDetails", json!({})).await?;
            match self.sync_details(&peer, &state).await {
                sync_review::Way::Preview => return self.preview_sync(&peer).await,
                sync_review::Way::Sync => return Ok(true),
                sync_review::Way::Settings => (),
                sync_review::Way::Conflicts(path) => {
                    self.transition(|ui| async move { ui.conflicts(path.as_deref()).await });
                    return Ok(false);
                }
                sync_review::Way::Drafts => {
                    self.dispatch("recovery");
                    return Ok(false);
                }
                sync_review::Way::Close => return Ok(false),
            }
            let mut actions = vec![
                t("Review conflicts").into(),
                t("Drafts and history").into(),
                t("Disconnect").into(),
            ];
            if peer != "Sanukite Server" {
                actions.push(t("Renew authorization").into());
            }
            if peer == managed::OFFICIAL {
                actions.push(t("Plan, storage and account").into());
                if state["linked"] == true && state["review"] != true {
                    actions.push(t("Delete old versions…").into());
                }
            }
            let missing = state["missing"].as_i64().unwrap_or_default();
            if missing > 0 {
                actions.push(tr!("Delete missing files ({0})…", missing));
            }
            let last = actions.len() - 1;
            match self.pick(t("Sync settings"), actions).await {
                Some(n) if missing > 0 && n == last => {
                    let confirmed = self
                        .confirm(
                            &tr!("Delete missing files ({0})…", missing),
                            t("These files are no longer in this folder. Delete them from the sync destination and your other devices as well? This device keeps the last versions in its history."),
                            t("Delete"),
                        )
                        .await;
                    if confirmed {
                        self.call("deleteMissing", json!({"count":missing})).await?;
                    }
                    return Ok(confirmed);
                }
                Some(0) => self.transition(|ui| async move { ui.conflicts(None).await }),
                Some(1) => self.dispatch("recovery"),
                Some(2) => {
                    if self.confirm_disconnect(&peer, &state).await {
                        self.disconnect().await?;
                    }
                }
                Some(3) if peer == managed::OFFICIAL => self.refresh_managed().await?,
                Some(3) => {
                    let root = self.root();
                    let key = stored_secret(root.clone()).await?;
                    let response = self.call("refresh", json!({"credentials":key})).await?;
                    secret(root, Secret::Store(credential(&response)?)).await?;
                }
                Some(4) if peer == managed::OFFICIAL => self.manage_existing().await?,
                Some(5) if peer == managed::OFFICIAL => self.cleanup_history().await?,
                _ => (),
            }
            return Ok(false);
        }

        let mut labels = vec![
            t("On this device"),
            t("Open a system-synced folder"),
            "Sanukite Server",
            "Dropbox",
            "GitHub",
            "OneDrive",
            "Google Drive",
            "Box",
        ];
        if managed::config().is_some() {
            labels.push(managed::OFFICIAL)
        }
        let providers = ["dropbox", "github", "onedrive", "google", "box"];
        let Some(i) = self
            .pick(
                t("Sync destination"),
                labels.iter().map(|s| s.to_string()).collect(),
            )
            .await
        else {
            return Ok(false);
        };
        if i == 0 {
            let os_folder = self.config.borrow().os_folder;
            if os_folder
                && self.confirm(
                    t("On this device"),
                    t("This does not turn off OS sync. Disable it in the operating system before connecting another service."),
                    t("Continue"),
                ).await
            {
                self.config.borrow_mut().os_folder = false;
                self.set_sync_status(t("Saved"));
                self.remember()?;
            }
            return Ok(false);
        }
        if i == 1 {
            if self.confirm(
                t("Open a system-synced folder"),
                t("Choose a folder downloaded to this device. Your sync provider may also copy settings and hidden files."),
                t("Continue"),
            ).await {
                self.dispatch("synced-folder");
            }
            return Ok(false);
        }
        ensure!(
            !self.config.borrow().os_folder,
            t("Turn off OS sync and select “On this device” first.")
        );
        let root = self.root();
        ensure!(
            Path::new("/usr/bin/secret-tool").is_file(),
            t("Sync requires libsecret-tools.")
        );
        let peer = labels[i];
        let notice = tr!(
            "{1}\nConnect to {0} to review the initial sync. Do not connect a folder already synced by the operating system.",
            peer,
            root.display()
        );
        if !self
            .confirm(t("Connect to sync"), &notice, t("Continue"))
            .await
        {
            return Ok(false);
        }
        let (credentials, destination) = if peer == managed::OFFICIAL {
            let Some(managed) = self.connect_managed().await? else {
                return Ok(false);
            };
            let slot = managed["vault"]
                .as_str()
                .context(t("Missing vault number."))?;
            (managed.to_string(), tr!("Vault {0}", slot))
        } else if i == 2 {
            let invite = gtk::PasswordEntry::builder()
                .placeholder_text(t("Invitation link"))
                .build();
            speak_as(&invite, t("Invitation link"));
            let pin = gtk::PasswordEntry::builder()
                .placeholder_text(t("PIN (if required)"))
                .build();
            speak_as(&pin, t("PIN (if required)"));
            let form = gtk::Box::new(Vertical, 8);
            let destination = message("");
            destination.set_visible(false);
            form.append(&invite);
            // A computer without a camera shows no button, and the invitation is pasted.
            let cameras = camera::devices();
            let scan = gtk::Button::builder()
                .label(t("Scan invitation QR code"))
                .halign(gtk::Align::Start)
                .visible(!cameras.is_empty())
                .build();
            form.append(&scan);
            form.append(&destination);
            form.append(&pin);
            let dialog = self.dialog("Sanukite Server", &form);
            scan.connect_clicked({
                let (ui, dialog, invite) = (self.clone(), dialog.clone(), invite.clone());
                move |_| {
                    let (dialog, invite, cameras) =
                        (dialog.clone(), invite.clone(), cameras.clone());
                    ui.spawn(move |ui| async move {
                        if let Some(text) = ui.scan_invite(&dialog, cameras).await {
                            invite.set_text(&text);
                        }
                        Ok(())
                    });
                }
            });
            dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
            let connect = dialog.add_button(t("Connect"), gtk::ResponseType::Accept);
            connect.set_sensitive(false);
            pin.set_sensitive(false);
            let entry = pin.clone();
            let ui = self.clone();
            invite.connect_changed(move |input| {
                entry.set_text("");
                entry.set_sensitive(false);
                connect.set_sensitive(false);
                let code = input.text();
                destination.set_visible(!code.is_empty());
                if code.is_empty() {
                    return;
                }
                destination.set_text(t("Checking server…"));
                let input = input.clone();
                let (entry, connect, destination) =
                    (entry.clone(), connect.clone(), destination.clone());
                ui.spawn(move |ui| async move {
                    let preview = ui
                        .call("inspectInvite", json!({"invite":code.as_str()}))
                        .await
                        .ok();
                    if input.text() != code {
                        return Ok(());
                    }
                    if let Some(url) = preview.as_ref().and_then(|p| p["origin"].as_str()) {
                        destination.set_text(&tr!("Server: {0}", url));
                        entry.set_sensitive(true);
                        connect.set_sensitive(true);
                    } else {
                        destination.set_text(t("Invalid invitation link."));
                    }
                    Ok(())
                });
            });
            let response = dialog.run_future().await;
            dialog.close();
            if response != gtk::ResponseType::Accept {
                return Ok(false);
            }
            let paired = self
                .call(
                    "pair",
                    json!({
                        "invite": invite.text().trim(), "pin":pin.text().as_str(), "device":"Sanukite Linux", "review":true
                    }),
                )
                .await?;
            let origin = paired["origin"].as_str().unwrap_or_default();
            let vault = paired["vault"]
                .as_str()
                .context(t("Cannot verify the vault."))?;
            (
                credential(&paired)?,
                format!("{origin}\n{}", tr!("Vault {0}", vault)),
            )
        } else {
            let Some(binding) = self.authorize(providers[i - 3], peer).await? else {
                return Ok(false);
            };
            binding
        };
        {
            let mut config = self.config.borrow_mut();
            config.peer = Some(peer.to_string());
            config.peer_target = destination;
        }
        self.set_sync_status(t(sync_review::REVIEW));
        // Persist public connection metadata even when the keyring is locked,
        // so the user can still inspect or disconnect a paused binding.
        let saved = self.remember();
        secret(root, Secret::Store(credentials)).await?;
        saved?;
        self.preview_sync(peer).await
    }
    async fn authorize(&self, provider: &str, title: &str) -> Result<Option<(String, String)>> {
        let preset = self
            .call("providerPreset", json!({"provider":provider}))
            .await
            .unwrap_or(Value::Null);
        let can_create = matches!(provider, "dropbox" | "onedrive");
        let github = provider == "github";
        let form = gtk::Box::new(Vertical, 10);
        let place = match provider {
            "github" => t("Private repository (owner/name)\nGit retains changes and deletions."),
            "box" | "google" => t("Sync folder ID"),
            _ => t("Sync folder name"),
        };
        form.append(&message(place));
        let root = named(gtk::Entry::new(), place.lines().next().unwrap_or(place));
        form.append(&root);
        let create = gtk::CheckButton::with_label(t("Create sync folder"));
        if can_create {
            root.set_text(
                self.root()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Sanukite"),
            );
            form.append(&create);
        }
        let broker = gtk::Entry::builder()
            .text(preset["broker"].as_str().unwrap_or_default())
            .placeholder_text("https://…")
            .build();
        speak_as(&broker, t("Token exchange origin (HTTPS)"));
        if matches!(provider, "box" | "google") {
            form.append(&message(if provider == "box" {
                t("Token exchange origin (HTTPS, required)")
            } else {
                t("Token exchange origin (HTTPS, optional)")
            }));
            form.append(&broker);
        }
        let details = gtk::Box::new(Vertical, 8);
        if !preset.is_object() {
            details.append(&message(t("Enter the registered app details.")));
        }
        details.append(&message(t("Client ID")));
        let client = gtk::Entry::builder()
            .text(preset["client_id"].as_str().unwrap_or_default())
            .build();
        speak_as(&client, t("Client ID"));
        details.append(&client);
        let redirect = gtk::Entry::builder()
            .text(
                preset["redirect_uri"]
                    .as_str()
                    .unwrap_or("http://127.0.0.1:47838/callback"),
            )
            .build();
        speak_as(&redirect, t("Registered redirect URI"));
        if !github {
            details.append(&message(t("Registered redirect URI")));
            details.append(&redirect);
        }
        let title_of_details = t("Advanced · App registration");
        form.append(&named(
            gtk::Expander::builder()
                .label(title_of_details)
                .expanded(!preset.is_object())
                .child(&details)
                .build(),
            title_of_details,
        ));
        if self.ask(title, &form, t("Sign in with browser"), "").await != gtk::ResponseType::Accept
        {
            return Ok(None);
        }
        let broker = broker.text();
        let broker = broker.trim();
        ensure!(
            !client.text().trim().is_empty(),
            t("Enter the client ID in Advanced.")
        );
        ensure!(
            !root.text().trim().is_empty(),
            t("Enter a sync destination.")
        );
        ensure!(
            provider != "box" || !broker.is_empty(),
            t("Enter the Box token exchange origin.")
        );
        if !broker.is_empty() && !self.confirm(
            t("Confirm token exchange"),
            &tr!("{0}\nThis service will receive your authorization code and refresh token. Continue only if you trust it.", broker),
            t("Allow and sign in"),
        ).await {
            return Ok(None);
        }
        let redirect = redirect.text();
        let settings = json!({"provider":provider,"client_id":client.text().trim(),"redirect_uri":redirect.trim(),
                            "root":root.text().trim(),"broker":broker});
        let auth = self
            .call("oauthBegin", json!({"settings":settings}))
            .await
            .context(t(
                "Cannot sign in. Check the destination and app registration.",
            ))?;
        let Some(callback) = self.browser_login(&auth, redirect.trim(), github).await? else {
            return Ok(None);
        };
        let binding = self.call(
                "oauthComplete",
                json!({"pending":auth["pending"],"callback":callback,"create":can_create && create.is_active(),"review":true}),
            )
            .await?;
        Ok(Some((credential(&binding)?, root.text().trim().to_owned())))
    }

    async fn keep_all_conflicts(&self, title: &str, records: &[Value]) -> Result<()> {
        if !self
            .confirm(
                title,
                t("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one."),
                t("Keep both"),
            )
            .await
        {
            return Ok(());
        }
        let result = self.call("keepAllConflicts", json!({})).await?;
        let path = self.page.borrow().path.clone();
        if records.iter().any(|c| c["path"] == path) {
            self.renew(self.read(&path).await?);
        }
        self.spawn(|ui| async move {
            ui.refresh().await?;
            ui.synchronize().await
        });
        if let Some(note) = result["note"].as_str() {
            self.report(note);
        }
        Ok(())
    }

    /// Lists them, or goes to the one of this path.
    pub async fn conflicts(&self, path: Option<&str>) -> Result<()> {
        let data = self.call("conflicts", json!({})).await?;
        let records = data.as_array().unwrap();
        let mut options: Vec<String> = records
            .iter()
            .map(|r| r["path"].as_str().unwrap().into())
            .collect();
        let all = tr!("Keep both for all ({0})", records.len());
        if records.len() > 1 {
            options.push(all.clone());
        }
        let one = path.and_then(|path| records.iter().position(|c| c["path"] == path));
        // There is nothing to choose from one alone.
        let one = one.or((records.len() == 1).then_some(0));
        let chosen = match one {
            Some(one) => Some(one),
            None => self.pick(t("Review conflicts"), options).await,
        };
        let Some(i) = chosen else {
            return Ok(());
        };
        let Some(c) = records.get(i) else {
            return self.keep_all_conflicts(&all, records).await;
        };
        let layout = gtk::Box::new(Vertical, 6);
        let full = gtk::Box::new(Vertical, 6);
        for (title, body) in [
            (t("This device"), &c["local"]),
            (t("Sync destination"), &c["remote"]),
        ] {
            full.append(&caption(title));
            full.append(&viewer(
                title,
                body.as_str().unwrap_or(t("(Deleted)")),
                false,
            ));
        }
        let compare = &c["compare"];
        if compare.is_object() {
            let summary = caption(compare["summary"].as_str().unwrap_or_default());
            summary.add_css_class("heading");
            layout.append(&summary);
            let rows = compare["rows"].as_array().unwrap();
            if !rows.is_empty() {
                layout.append(&caption(compare["legend"].as_str().unwrap_or_default()));
                layout.append(&differences(rows));
            }
            layout.append(
                &gtk::Expander::builder()
                    .label(t("Full text"))
                    .child(&full)
                    .build(),
            );
        } else {
            layout.append(&full);
        }
        let options = c["choices"].as_array().unwrap();
        // A text that was begun waits until the conflict is solved.
        let begun = self.merges.borrow().get(&path_of(c)).cloned();
        let manual = options.iter().position(|choice| choice == "manual");
        let first = manual.filter(|_| begun.is_some()).unwrap_or(0);
        let chosen = Rc::new(Cell::new(first));
        let choices = version_choices(options, first, chosen.clone());
        layout.append(&choices);
        if self
            .ask(t("Choose a version"), &layout, t("Next"), "")
            .await
            != gtk::ResponseType::Accept
        {
            return Ok(());
        }
        let choice = options[chosen.get()].as_str().unwrap();
        let mut text = String::new();
        if choice == "manual" {
            let v = gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .height_request(210)
                .build();
            speak_as(&v, t("Merged text"));
            let own = c["local"].as_str().or_else(|| c["remote"].as_str());
            let own = own.unwrap_or_default();
            v.buffer().set_text(begun.as_deref().unwrap_or(own));
            let answer = self.ask(t("Merged text"), &scroll(&v), t("Save"), "").await;
            text = v
                .buffer()
                .text(&v.buffer().start_iter(), &v.buffer().end_iter(), true)
                .to_string();
            if text != own {
                self.merges.borrow_mut().insert(path_of(c), text.clone());
            }
            if answer != gtk::ResponseType::Accept {
                return Ok(());
            }
        } else if choice != "both"
            && !self
                .confirm(
                    t("Use selected version?"),
                    t("The other version will be replaced."),
                    t("Use version"),
                )
                .await
        {
            return Ok(());
        }
        let solved = self
            .call(
                "resolveConflict",
                json!({"id":c["id"],"choice":choice,"text":text}),
            )
            .await;
        if let Err(error) = solved {
            let now = self.call("conflicts", json!({})).await?;
            let known = |found: &Value| found["id"] == c["id"];
            let now = now.as_array().into_iter().flatten().collect::<Vec<_>>();
            if now.iter().any(|found| known(found)) {
                return Err(error);
            }
            // A sync brought other versions while the question was open.
            self.report(&error.to_string());
            if now.is_empty() {
                return Ok(());
            }
            return Box::pin(self.conflicts(c["path"].as_str())).await;
        }
        self.merges.borrow_mut().remove(&path_of(c));
        let path = self.page.borrow().path.clone();
        if c["path"] == path {
            if choice != "both" && choice != "manual" && c[choice].is_null() {
                self.close_tab(&path, false).await?;
                self.remember()?;
            } else {
                self.renew(self.read(&path).await?);
            }
        }
        self.spawn(|ui| async move {
            ui.refresh().await?;
            ui.synchronize().await
        });
        Ok(())
    }
}

/// The versions that can be kept, one below the other. Enter goes on with the chosen one, and the
/// button says what it does.
fn version_choices(options: &[Value], first: usize, chosen: Rc<Cell<usize>>) -> gtk::Box {
    let list = named(gtk::Box::new(Vertical, 2), t("Version to keep"));
    let mut group: Option<gtk::CheckButton> = None;
    for (index, choice) in options.iter().enumerate() {
        let both = choice == "both";
        let row = gtk::CheckButton::with_label(match choice.as_str() {
            Some("both") => t("Keep both"),
            Some("local") => t("This device"),
            Some("remote") => t("Sync destination"),
            _ => t("Merge by hand"),
        });
        row.set_group(group.as_ref());
        group.get_or_insert_with(|| row.clone());
        row.set_active(index == first);
        let name = move |row: &gtk::CheckButton| {
            let dialog = row.root().and_downcast::<gtk::Dialog>();
            let accept = dialog.and_then(|d| d.widget_for_response(gtk::ResponseType::Accept));
            if let Some(accept) = accept.and_downcast::<gtk::Button>() {
                // The others ask once more.
                accept.set_label(if both { t("Keep both") } else { t("Next") });
            }
        };
        let chosen = chosen.clone();
        row.connect_toggled(move |row| {
            if row.is_active() {
                chosen.set(index);
                name(row);
            }
        });
        if index == first {
            row.connect_map(move |row| {
                name(row);
                let row = row.clone();
                glib::idle_add_local_once(move || {
                    row.grab_focus();
                    if let Some(dialog) = row.root().and_downcast::<gtk::Window>() {
                        dialog.set_focus_visible(true);
                    }
                });
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let here = row.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            let plain = (state & gtk::accelerator_get_default_mod_mask()).is_empty();
            if !plain || !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
                return glib::Propagation::Proceed;
            }
            if let Some(row) = here.upgrade() {
                row.set_active(true);
                if let Some(dialog) = row.root().and_downcast::<gtk::Dialog>() {
                    dialog.response(gtk::ResponseType::Accept);
                }
            }
            glib::Propagation::Stop
        });
        row.add_controller(keys);
        list.append(&row);
    }
    list
}

#[cfg(test)]
mod choice_tests {
    use super::*;
    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn the_button_says_what_the_chosen_version_leads_to() {
        let options: Vec<Value> = ["both", "local", "merge"].map(Value::from).into();
        let chosen = Rc::new(Cell::new(0));
        let list = version_choices(&options, 0, chosen.clone());
        let dialog = gtk::Dialog::new();
        dialog.add_button("", gtk::ResponseType::Accept);
        dialog.content_area().append(&list);
        let says = || {
            let accept = dialog.widget_for_response(gtk::ResponseType::Accept);
            accept.and_downcast::<gtk::Button>().unwrap().label()
        };
        let rows = list.observe_children();
        let row = |at: u32| rows.item(at).and_downcast::<gtk::CheckButton>().unwrap();
        for (at, label) in [(1, t("Next")), (0, t("Keep both")), (2, t("Next"))] {
            row(at).set_active(true);
            assert_eq!(chosen.get(), at as usize);
            assert_eq!(says().unwrap(), label);
        }
        dialog.destroy();
    }
}
