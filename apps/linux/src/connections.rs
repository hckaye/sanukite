use super::*;
use crate::commands::{message, viewer};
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
        .context("認可を確認してください")?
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
            .context("libsecret-tools と Secret Service が必要です")?;
        if let Secret::Store(body) = action {
            child.stdin.take().unwrap().write_all(body.as_bytes())?;
        }
        let result = child.wait_with_output()?;
        ensure!(
            result.status.success(),
            "シークレットサービスのロックまたはアクセス権を確認してください"
        );
        Ok(String::from_utf8(result.stdout)?.trim_end().to_string())
    })
    .await
    .map_err(|_| anyhow::anyhow!("認証情報を扱えません"))?
}

impl Ui {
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
        let credentials = secret(self.root(), Secret::Load).await?;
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

    pub async fn synchronize(&self) -> Result<()> {
        if self.config.borrow().peer.is_none()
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
            self.state.set_label("同期中");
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
            Err(_) => "送信待ち · 再試行",
            Ok(s) if s["review"] == true => {
                self.cancel_watch();
                sync_review::REVIEW
            }
            Ok(s) if s["linked"] != true => {
                self.cancel_watch();
                "再接続が必要です"
            }
            Ok(s) if s["conflicts"] != 0 => "要確認",
            Ok(s) if s["drafts"] != 0 => "下書きを確認",
            Ok(s) if s["pending"] != 0 || self.dirty.get() => "送信待ち",
            Ok(_) => "同期済み",
        };
        self.set_sync_status(label);
        if result?["received"].as_u64().unwrap_or_default() > 0 {
            self.check_external().await?;
            if self.root() == root {
                self.refresh().await?;
            }
        }
        Ok(())
    }

    pub async fn sync_menu(&self) -> Result<()> {
        ensure!(
            !self.busy.get() && !self.syncing.replace(true),
            "処理の終了をお待ちください"
        );
        // Hold the same gate as automatic sync and Vault switching, including
        // while an external browser, keyring or confirmation dialog is open.
        let result = self.sync_settings().await;
        self.syncing.set(false);
        if result? {
            self.synchronize().await?;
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
        self.set_sync_status("端末に保存済み");
        let saved = self.remember();
        secret(self.root(), Secret::Clear)
            .await
            .context("同期は停止しました。Secret Service から認証情報を削除できませんでした")?;
        saved
    }

    async fn sync_settings(&self) -> Result<bool> {
        let peer = self.config.borrow().peer.clone();
        if let Some(peer) = peer {
            self.save().await?;
            let state = self.call("syncDetails", json!({})).await?;
            match self.sync_details(&peer, &state).await {
                gtk::ResponseType::Accept if state["review"] == true => {
                    return self.preview_sync(&peer).await;
                }
                gtk::ResponseType::Accept => return Ok(true),
                gtk::ResponseType::No => (),
                _ => return Ok(false),
            }
            let mut actions = vec![
                "競合を確認".into(),
                "下書き・履歴".into(),
                "同期先を解除".into(),
            ];
            if peer != "Sanukite Server" {
                actions.push("認可を更新".into());
            }
            if peer == managed::OFFICIAL {
                actions.push("契約・容量・アカウント".into());
            }
            match self.pick("同期の設定", actions).await {
                Some(0) => self.transition(|ui| async move { ui.conflicts().await }),
                Some(1) => self.dispatch("recovery"),
                Some(2) => {
                    if self.confirm_disconnect(&peer, &state).await {
                        self.disconnect().await?;
                    }
                }
                Some(3) if peer == managed::OFFICIAL => self.refresh_managed().await?,
                Some(3) => {
                    let root = self.root();
                    let key = secret(root.clone(), Secret::Load).await?;
                    let response = self.call("refresh", json!({"credentials":key})).await?;
                    secret(root, Secret::Store(credential(&response)?)).await?;
                }
                Some(4) => self.manage_existing().await?,
                _ => (),
            }
            return Ok(false);
        }

        let mut labels = vec![
            "この端末のみ",
            "OS 同期フォルダーを開く",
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
            .pick("同期先", labels.iter().map(|s| s.to_string()).collect())
            .await
        else {
            return Ok(false);
        };
        if i == 0 {
            return Ok(false);
        }
        if i == 1 {
            self.dispatch("vault");
            return Ok(false);
        }
        let root = self.root();
        ensure!(
            Path::new("/usr/bin/secret-tool").is_file(),
            "同期には libsecret-tools が必要です"
        );
        let peer = labels[i];
        let notice = format!(
            "{}\n{peer} に接続して同期対象を確認します。「同期を開始」を押すまで変更を反映しません。OS で同期中のフォルダーは接続しないでください。",
            root.display()
        );
        if !self.confirm("同期先への接続", &notice, "続ける").await {
            return Ok(false);
        }
        let (credentials, destination) = if peer == managed::OFFICIAL {
            let Some(managed) = self.connect_managed().await? else {
                return Ok(false);
            };
            let slot = managed["vault"]
                .as_str()
                .context("Vault 番号がありません")?;
            (managed.to_string(), format!("Vault {slot}"))
        } else if i == 2 {
            let invite = gtk::PasswordEntry::builder()
                .placeholder_text("招待文字列")
                .build();
            speak_as(&invite, "招待文字列");
            let pin = gtk::PasswordEntry::builder()
                .placeholder_text("PIN（設定された招待のみ）")
                .build();
            speak_as(&pin, "PIN（設定された招待のみ）");
            let form = gtk::Box::new(Vertical, 8);
            let destination = message("招待を貼り付けると接続先を表示します。");
            form.append(&invite);
            // A computer without a camera shows no button, and the invitation is pasted.
            let cameras = camera::devices();
            let scan = gtk::Button::builder()
                .label("招待 QR を読み取る")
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
            dialog.add_button("キャンセル", gtk::ResponseType::Cancel);
            let connect = dialog.add_button("接続", gtk::ResponseType::Accept);
            connect.set_sensitive(false);
            pin.set_sensitive(false);
            let entry = pin.clone();
            let ui = self.clone();
            invite.connect_changed(move |input| {
                entry.set_text("");
                entry.set_sensitive(false);
                connect.set_sensitive(false);
                let code = input.text();
                if code.is_empty() {
                    destination.set_text("招待を貼り付けると接続先を表示します。");
                    return;
                }
                destination.set_text("接続先を確認中…");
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
                        destination.set_text(&format!("接続先  {url}"));
                        entry.set_sensitive(true);
                        connect.set_sensitive(true);
                    } else {
                        destination.set_text("招待文字列を確認してください。");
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
            let vault = paired["vault"].as_str().context("Vault を確認できません")?;
            (credential(&paired)?, format!("{origin}\nVault {vault}"))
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
        self.set_sync_status(sync_review::REVIEW);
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
            "github" => "非公開リポジトリ（所有者/名前）\n変更や削除の履歴は Git に残ります。",
            "box" | "google" => "同期先のフォルダー ID",
            _ => "アプリ内の同期フォルダー名",
        };
        form.append(&message(place));
        let root = named(gtk::Entry::new(), place.lines().next().unwrap_or(place));
        form.append(&root);
        let create = gtk::CheckButton::with_label("同期フォルダーを新規作成する");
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
        speak_as(&broker, "トークン交換先の HTTPS オリジン");
        if matches!(provider, "box" | "google") {
            form.append(&message(if provider == "box" {
                "トークン交換先の HTTPS オリジン（必須）"
            } else {
                "トークン交換先の HTTPS オリジン（任意）"
            }));
            form.append(&broker);
        }
        let details = gtk::Box::new(Vertical, 8);
        if !preset.is_object() {
            details.append(&message(
                "配布元の設定が見つかりません。登録済みのアプリ情報を入力してください。",
            ));
        }
        details.append(&message("アプリのクライアント ID"));
        let client = gtk::Entry::builder()
            .text(preset["client_id"].as_str().unwrap_or_default())
            .build();
        speak_as(&client, "アプリのクライアント ID");
        details.append(&client);
        let redirect = gtk::Entry::builder()
            .text(
                preset["redirect_uri"]
                    .as_str()
                    .unwrap_or("http://127.0.0.1:47838/callback"),
            )
            .build();
        speak_as(&redirect, "登録済みのリダイレクト URI");
        if !github {
            details.append(&message("登録済みのリダイレクト URI"));
            details.append(&redirect);
        }
        let title_of_details = "詳細設定 · アプリの登録情報";
        form.append(&named(
            gtk::Expander::builder()
                .label(title_of_details)
                .expanded(!preset.is_object())
                .child(&details)
                .build(),
            title_of_details,
        ));
        if self.ask(title, &form, "ブラウザーで認証", "").await != gtk::ResponseType::Accept
        {
            return Ok(None);
        }
        let broker = broker.text();
        let broker = broker.trim();
        ensure!(
            !client.text().trim().is_empty(),
            "詳細設定にクライアント ID を入力してください"
        );
        ensure!(!root.text().trim().is_empty(), "同期先を入力してください");
        ensure!(
            provider != "box" || !broker.is_empty(),
            "Box のトークン交換先を指定してください"
        );
        if !broker.is_empty() && !self.confirm(
            "トークン交換先を確認",
            &format!("{broker}\nこのサービスに認証コードと更新用トークンを送信します。信頼できる交換先の場合だけ続けてください。"),
            "許可して認証",
        ).await {
            return Ok(None);
        }
        let redirect = redirect.text();
        let settings = json!({"provider":provider,"client_id":client.text().trim(),"redirect_uri":redirect.trim(),
                            "root":root.text().trim(),"broker":broker});
        let auth = self
            .call("oauthBegin", json!({"settings":settings}))
            .await
            .context("認証を開始できません。同期先とアプリの登録情報を確認してください")?;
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

    async fn conflicts(&self) -> Result<()> {
        let data = self.call("conflicts", json!({})).await?;
        let records = data.as_array().unwrap();
        let Some(i) = self
            .pick(
                "競合を確認",
                records
                    .iter()
                    .map(|r| r["path"].as_str().unwrap().into())
                    .collect(),
            )
            .await
        else {
            return Ok(());
        };
        let c = &records[i];
        let layout = gtk::Box::new(Vertical, 6);
        layout.append(&caption("この端末"));
        layout.append(&viewer(
            "この端末",
            c["local"].as_str().unwrap_or("（削除）"),
            false,
        ));
        layout.append(&caption("同期先"));
        layout.append(&viewer(
            "同期先",
            c["remote"].as_str().unwrap_or("（削除）"),
            false,
        ));
        let choices = choice("残す版");
        let options = c["choices"].as_array().unwrap();
        for choice in options {
            choices.append_text(match choice.as_str() {
                Some("both") => "両方を保持",
                Some("local") => "この端末",
                Some("remote") => "同期先",
                _ => "手動統合",
            });
        }
        choices.set_active(Some(0));
        layout.append(&choices);
        if self.ask("残す版を選択", &layout, "次へ", "").await != gtk::ResponseType::Accept
        {
            return Ok(());
        }
        let choice = options[choices.active().unwrap_or(0) as usize]
            .as_str()
            .unwrap();
        let mut text = String::new();
        if choice == "manual" {
            let v = gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .height_request(210)
                .build();
            speak_as(&v, "統合した内容");
            v.buffer().set_text(
                c["local"]
                    .as_str()
                    .or_else(|| c["remote"].as_str())
                    .unwrap_or(""),
            );
            if self.ask("統合した内容", &scroll(&v), "保存", "").await != gtk::ResponseType::Accept
            {
                return Ok(());
            }
            text = v
                .buffer()
                .text(&v.buffer().start_iter(), &v.buffer().end_iter(), true)
                .to_string();
        } else if choice != "both"
            && !self
                .confirm("選択した版を採用", "もう一方の内容を置き換えます。", "採用")
                .await
        {
            return Ok(());
        }
        self.call(
            "resolveConflict",
            json!({"id":c["id"],"choice":choice,"text":text}),
        )
        .await?;
        let path = self.page.borrow().path.clone();
        if c["path"] == path {
            if choice != "both" && choice != "manual" && c[choice].is_null() {
                self.config.borrow_mut().tabs.retain(|p| p != &path);
                self.load(Page::blank(), 0);
                self.remember()?;
            } else {
                self.load(self.read(&path).await?, self.text.cursor_position());
            }
        }
        self.spawn(|ui| async move {
            ui.refresh().await?;
            ui.synchronize().await
        });
        Ok(())
    }
}
