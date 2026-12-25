use super::*;
use crate::commands::{message, text_list, viewer};

pub(crate) const REVIEW: &str = "同期する内容を確認";

fn size(value: &Value) -> String {
    value
        .as_u64()
        .map(|n| glib::format_size(n).to_string())
        .unwrap_or_else(|| "—".into())
}

fn item_row(item: &Value) -> (&str, String) {
    let reason = match item["reason"].as_str() {
        Some("draft") => "下書きあり",
        Some("conflict") => "競合",
        _ => "送信待ち",
    };
    let action = match item["operation"].as_str() {
        Some("create") => "作成",
        Some("update") => "更新",
        Some("delete") => "削除",
        Some("download") => "受信",
        _ => "確認",
    };
    let detail = format!("{reason}   ·   {action}   ·   {}", size(&item["bytes"]));
    (item["path"].as_str().unwrap_or("—"), detail)
}

impl Ui {
    fn destination(&self, peer: &str) -> String {
        let config = self.config.borrow();
        if config.peer_target.is_empty() {
            return peer.to_owned();
        }
        format!("{peer}   ·   {}", config.peer_target)
    }

    /// The queue is device-local. Opening it never requires a working
    /// provider, a secret-service prompt or a new network request.
    pub async fn sync_details(&self, peer: &str, state: &Value) -> gtk::ResponseType {
        let form = gtk::Box::new(Vertical, 10);
        form.append(&message(&self.destination(peer)));
        form.append(&message(&self.root().display().to_string()));
        let primary = if state["review"] == true {
            self.cancel_watch();
            self.set_sync_status(REVIEW);
            form.append(&message("初回の確認待ちです。自動同期は停止しています。"));
            REVIEW
        } else {
            "今すぐ同期"
        };
        let total = state["total"].as_u64().unwrap_or_default();
        let summary = caption(&format!(
            "送信待ち {} 件    ·    競合 {} 件    ·    一覧 合計 {} 件",
            state["pending"], state["conflicts"], total
        ));
        summary.add_css_class("heading");
        form.append(&summary);
        if let Some(items) = state["items"].as_array().filter(|v| !v.is_empty()) {
            form.append(&text_list(
                "同期する項目",
                items.iter().take(50).map(item_row),
                224,
            ));
            if total > items.len() as u64 {
                form.append(&caption(&format!(
                    "先頭の {} 件を表示しています。",
                    items.len()
                )));
            }
        }
        self.ask("同期の状態", &form, primary, "設定・解除").await
    }

    pub async fn preview_sync(&self, peer: &str) -> Result<bool> {
        self.cancel_watch();
        self.save().await?;
        self.set_sync_status(REVIEW);
        let root = self.root();
        let generation = self.generation.get();
        let current = || {
            !self.close.get()
                && !self.dirty.get()
                && !self.composing.get()
                && !self.busy.get()
                && self.root() == root
                && self.generation.get() == generation
        };
        let credentials = self.sync_credentials().await?;
        self.state.set_label("同期対象を集計中");
        let result = self
            .call("syncPreview", json!({"credentials":credentials}))
            .await;
        self.set_sync_status(REVIEW);
        let preview = result?;
        ensure!(
            current(),
            "編集内容が変わりました。同期対象をもう一度確認してください"
        );
        let action = match preview["action"].as_str() {
            Some("create") => "空の同期先へ、この端末のファイルを送ります。",
            Some("open") => "同期先のファイルを、この端末の空の Vault に受け取ります。",
            Some("merge") => "この端末と同期先のファイルを統合します。",
            _ => bail!("同期方法を確認できません。初回同期は停止中です"),
        };
        let form = gtk::Box::new(Vertical, 10);
        form.append(&message(action));
        for (title, target, count, bytes) in [
            (
                "この端末",
                root.display().to_string(),
                &preview["localCount"],
                &preview["localBytes"],
            ),
            (
                "同期先",
                self.destination(peer),
                &preview["remoteCount"],
                &preview["remoteBytes"],
            ),
        ] {
            let block = gtk::Box::new(Vertical, 4);
            block.add_css_class("sync-summary");
            let heading = caption(&format!("{title}     {count} 件   ·   {}", size(bytes)));
            heading.add_css_class("heading");
            block.append(&heading);
            block.append(&message(&target));
            form.append(&block);
        }
        if peer == managed::OFFICIAL {
            form.append(&message(
                "同期先は暗号化後の容量で、件数・容量に削除記録を含みます。",
            ));
        }
        form.append(&message(&format!(
            "同じパスが {} 件あります。内容が異なる場合は上書きせず、競合として保留します。",
            preview["overlap"]
        )));
        if let Some(paths) = preview["samples"].as_array().filter(|v| !v.is_empty()) {
            let samples = paths
                .iter()
                .take(10)
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            let list = viewer("ファイルの例", &samples, false);
            list.set_height_request(100);
            form.append(&list);
        }
        form.append(&message("開始後はノートや添付の変更・削除を自動で同期します。キャンセルすると、確認待ちのまま後で再開できます。"));
        if self.ask(REVIEW, &form, "同期を開始", "").await != gtk::ResponseType::Accept {
            return Ok(false);
        }
        ensure!(
            current(),
            "編集内容が変わりました。同期対象をもう一度確認してください"
        );
        let token = preview["token"]
            .as_str()
            .context("確認の有効期限が切れました")?;
        self.call("approveSync", json!({"token":token})).await?;
        self.set_sync_status("同期を開始中");
        Ok(true)
    }

    pub async fn confirm_disconnect(&self, peer: &str, state: &Value) -> bool {
        let mut body = format!(
            "{}\n未送信の変更が {} 件あります。\n自動同期を停止し、この端末のファイルと同期先の原本を残します。接続先でもアクセス権を取り消してください。",
            self.destination(peer),
            state["pending"]
        );
        if peer == managed::OFFICIAL {
            body.push_str("\n\n同期を解除しても契約は継続します。自動更新は購入元で別途停止してください。契約満了後の書き出し期間は 30 日間です。");
        }
        self.confirm("同期先を解除", &body, "解除").await
    }
}
