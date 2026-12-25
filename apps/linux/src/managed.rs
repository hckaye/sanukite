use super::*;
use crate::{
    commands::message,
    connections::{Secret, secret},
};

pub const OFFICIAL: &str = "Sanukite Sync";
pub fn config() -> Option<Value> {
    let path = PathBuf::from(std::env::var_os("SANUKITE_OFFICIAL_CONFIG")?);
    if !path.is_absolute() {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn payment_browser(url: &Value) -> Result<()> {
    let href = url.as_str().context("画面を開けません")?;
    ensure!(
        href.starts_with("https://checkout.stripe.com/")
            || href.starts_with("https://billing.stripe.com/"),
        "支払い URL を確認してください"
    );
    gio::AppInfo::launch_default_for_uri(href, gio::AppLaunchContext::NONE)?;
    Ok(())
}

impl Ui {
    pub async fn managed_revision(&self, path: &str) -> Result<Option<Value>> {
        let credentials = self.sync_credentials().await?;
        let mut before = 0;
        loop {
            let result = self
                .call(
                    "officialHistory",
                    json!({
                        "credentials":credentials,"path":path,"before":before
                    }),
                )
                .await?;
            let page = result.as_array().context("同期履歴を読み込めません")?;
            if page.is_empty() {
                self.report("これ以上の同期履歴はありません。");
                return Ok(None);
            }
            let mut rows: Vec<String> = page
                .iter()
                .map(|v| {
                    let date = v["created"]
                        .as_i64()
                        .and_then(|ms| glib::DateTime::from_unix_local(ms / 1000).ok())
                        .and_then(|d| d.format("%Y-%m-%d %H:%M:%S").ok())
                        .unwrap_or_else(|| "—".into());
                    format!("{date}   版 {}   暗号化後 {} バイト", v["seq"], v["size"])
                })
                .collect();
            if page.len() == 64 {
                rows.push("さらに古い履歴を表示".into());
            }
            let Some(index) = self.pick(&format!("Sanukite Sync · {path}"), rows).await else {
                return Ok(None);
            };
            if index == page.len() {
                before = page[index - 1]["seq"].as_i64().context("版が不正です")?;
                continue;
            }
            let revision = self
                .call(
                    "officialRevision",
                    json!({
                        "credentials":credentials,"path":path,"seq":page[index]["seq"]
                    }),
                )
                .await?;
            if revision["text"].is_string() {
                return Ok(Some(revision));
            }
            self.report("削除の記録です。本文がある別の版を選択してください。");
        }
    }
    async fn bind_managed(&self, mut data: Value, token: Value, initial: bool) -> Result<Value> {
        data["refresh"] = token["refresh"].clone();
        data["token"] = token["token"].clone();
        let mut request = data.clone();
        if initial {
            request["review"] = json!(true);
        }
        let response = self.call("officialConnect", request).await?;
        data["credentials"] = response["credentials"].clone();
        Ok(data)
    }
    pub async fn connect_managed(&self) -> Result<Option<Value>> {
        let file = config().context("運営者設定を確認してください")?;
        let endpoint = file["endpoint"]
            .as_str()
            .context("同期先を確認してください")?;
        let form = gtk::Box::new(Vertical, 8);
        form.append(&message(&format!(
            "{}\nVault 番号と復旧キーを指定してください。初回のみキーを空欄にします。",
            endpoint
        )));
        let slot = choice("Vault 番号");
        for id in ["1", "2", "3"] {
            slot.append_text(id)
        }
        slot.set_active(Some(0));
        form.append(&slot);
        let key = gtk::PasswordEntry::builder()
            .placeholder_text("既存の復旧キー")
            .build();
        speak_as(&key, "既存の復旧キー");
        form.append(&key);
        let qr = gtk::CheckButton::with_label("別の端末で QR ログイン");
        if file["oidc"]["device_url"].is_string() {
            form.append(&qr);
        }
        if self.ask(OFFICIAL, &form, "認証に進む", "").await != gtk::ResponseType::Accept {
            return Ok(None);
        }
        let mut recovery = key.text().trim().to_owned();
        if recovery.is_empty() {
            recovery = self.call("officialKey", json!({})).await?["key"]
                .as_str()
                .context("復旧キーを取得できません")?
                .into();
            if !self
                .confirm(
                    "新しい復旧キーを保存",
                    &format!(
                        "{recovery}\nすべての端末と復旧キーを失うと運営者でも復元できません。"
                    ),
                    "安全に保管しました",
                )
                .await
            {
                return Ok(None);
            }
        }
        let token = if qr.is_active() {
            let Some(token) = self.device_login(&file["oidc"]).await? else {
                return Ok(None);
            };
            token
        } else {
            let login = self
                .call("oidcBegin", json!({"settings":file["oidc"]}))
                .await?;
            let registered = file["oidc"]["redirect_uri"]
                .as_str()
                .context("認証の転送先を指定してください")?;
            let Some(callback) = self.browser_login(&login, registered, false).await? else {
                return Ok(None);
            };
            self.call(
                "oidcComplete",
                json!({"pending":login["pending"],"callback":callback}),
            )
            .await?
        };
        if !self
            .account(&json!({"token":token["token"],"endpoint":endpoint}), false)
            .await?
        {
            return Ok(None);
        }
        let data = json!({"endpoint":endpoint,"vault":slot.active_text().unwrap().as_str(),"key":recovery});
        Ok(Some(self.bind_managed(data, token, true).await?))
    }
    async fn device_login(&self, settings: &Value) -> Result<Option<Value>> {
        use futures_util::future::{Either, select};
        let form = gtk::Box::new(Vertical, 8);
        let instructions = message("ログイン用の QR を取得しています…");
        form.append(&instructions);
        let dialog = self.dialog("QR ログイン", &form);
        dialog.add_button("キャンセル", gtk::ResponseType::Cancel);
        let polling = async {
            let mut step = self
                .call("oidcDeviceBegin", json!({"settings":settings}))
                .await?;
            let texture = crate::presentation::thumbnail(json!({"base64":step["qr"]}), "png", 320)
                .context("QR を表示できません")?;
            form.prepend(&named(
                gtk::Picture::for_paintable(&texture),
                "ログイン用の QR コード",
            ));
            let expires = glib::DateTime::from_unix_local(
                step["expires"].as_i64().context("有効期限がありません")?,
            )?
            .format("%H:%M:%S")?;
            instructions.set_text(&format!(
                "別の端末で読み取り、URL とコードを確認して承認してください。\n{}\n{}　有効期限 {expires}",
                step["url"].as_str().context("URL がありません")?,
                step["user_code"].as_str().context("コードがありません")?
            ));
            loop {
                let seconds = step["interval"]
                    .as_u64()
                    .context("認証を再開してください")?;
                glib::timeout_future(std::time::Duration::from_secs(seconds)).await;
                step = self
                    .call("oidcDevicePoll", json!({"pending":step["pending"]}))
                    .await?;
                if step["token"].is_string() {
                    return Ok(Some(step));
                }
            }
        };
        let result = match select(dialog.run_future(), Box::pin(polling)).await {
            Either::Left(_) => Ok(None),
            Either::Right((result, _)) => result,
        };
        dialog.close();
        result
    }
    pub async fn refresh_managed(&self) -> Result<()> {
        let root = self.root();
        let data: Value = serde_json::from_str(&secret(root.clone(), Secret::Load).await?)?;
        let next = self
            .call("oidcRefresh", json!({"refresh":data["refresh"]}))
            .await?;
        let updated = self.bind_managed(data, next, false).await?;
        secret(root, Secret::Store(updated.to_string())).await?;
        Ok(())
    }
    pub async fn manage_existing(&self) -> Result<()> {
        let data: Value = serde_json::from_str(&secret(self.root(), Secret::Load).await?)?;
        self.account(&data, true).await?;
        Ok(())
    }
    async fn account(&self, identity: &Value, linked: bool) -> Result<bool> {
        let mut args = json!({"endpoint":identity["endpoint"],"token":identity["token"]});
        let p = self.call("officialAccount", args.clone()).await?;
        let sales = config().is_some_and(|cfg| {
            cfg["endpoint"] == identity["endpoint"] && cfg["sales_enabled"] == true
        });
        let mut choices = vec![if linked {
            "閉じる"
        } else {
            "この Vault を接続"
        }];
        if p["active"] != true {
            if sales {
                choices.extend(["月払い", "年払い"]);
            }
            choices.push("購入を復元");
        }
        if p["source"] == "stripe" {
            choices.push("契約を管理")
        }
        choices.push("アカウントを削除");
        let date = |key: &str| {
            p[key]
                .as_i64()
                .filter(|v| *v > 0)
                .and_then(|v| glib::DateTime::from_unix_local(v / 1000).ok())
                .and_then(|d| d.format("%Y-%m-%d").ok())
                .unwrap_or_else(|| "—".into())
        };
        let form = gtk::Box::new(Vertical, 8);
        form.append(&message(&format!(
            "{}  ·  契約期限 {}  ·  書き出し期限 {}\n{} / {} バイト\n{}",
            if p["active"] == true {
                "契約中"
            } else {
                "未契約"
            },
            date("expires"),
            date("readUntil"),
            p["used"],
            p["capacity"],
            p["account"]
        )));
        let menu = choice("操作");
        for name in &choices {
            menu.append_text(name)
        }
        menu.set_active(Some(0));
        form.append(&menu);
        if self.ask(OFFICIAL, &form, "次へ", "").await != gtk::ResponseType::Accept {
            return Ok(false);
        }
        let choice = choices[menu.active().unwrap_or(0) as usize];
        match choice {
            "アカウントを削除" => {
                if !self.confirm("アカウントを削除","公式同期の全 Vault を削除します。端末側のコピーは残ります。ストアの定期購入は購入元で解約してください。削除後は復旧できません。","削除を申請").await{return Ok(false)}
                args["account"] = p["account"].clone();
                self.call("officialDelete", args).await?;
                if linked {
                    self.disconnect().await?;
                }
                self.report("削除を申請しました。");
                Ok(false)
            }
            "契約を管理" => {
                payment_browser(&self.call("officialManage", args).await?["url"])?;
                Ok(false)
            }
            "月払い" | "年払い" | "購入を復元" => {
                let reference = gtk::PasswordEntry::builder()
                    .placeholder_text("Stripe 購入参照番号")
                    .build();
                speak_as(&reference, "Stripe 購入参照番号");
                if choice != "購入を復元" {
                    if !sales || !self.confirm(choice,"ブラウザーで金額、更新周期、解約条件を確認し、決済後にこの画面に戻ってください。","決済画面へ").await{return Ok(false)}
                    args["period"] = json!(if choice == "月払い" {
                        "month"
                    } else {
                        "year"
                    });
                    let checkout = self.call("officialCheckout", args.clone()).await?;
                    reference.set_text(checkout["reference"].as_str().unwrap_or(""));
                    payment_browser(&checkout["url"])?;
                }
                if self.ask("購入を確認", &reference, "照合", "").await != gtk::ResponseType::Accept
                {
                    return Ok(false);
                }
                args["source"] = json!("stripe");
                args["reference"] = json!(reference.text().trim());
                let updated = self.call("officialSubscription", args).await?;
                ensure!(
                    updated["active"] == true,
                    "有効な契約を確認できませんでした"
                );
                Ok(!linked)
            }
            _ => Ok(!linked),
        }
    }
}
