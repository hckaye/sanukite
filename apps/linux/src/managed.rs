use super::*;
use crate::{
    commands::message,
    connections::{Secret, secret, stored_secret},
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
    let href = url.as_str().context(t("Cannot open this page."))?;
    ensure!(
        href.starts_with("https://checkout.stripe.com/")
            || href.starts_with("https://billing.stripe.com/"),
        t("Invalid billing URL.")
    );
    gio::AppInfo::launch_default_for_uri(href, gio::AppLaunchContext::NONE)?;
    Ok(())
}

impl Ui {
    pub async fn cleanup_history(&self) -> Result<()> {
        let root = self.root();
        let current = || {
            self.root() == root
                && self.config.borrow().peer.as_deref() == Some(OFFICIAL)
                && !self.close.get()
        };
        let credentials = self.sync_credentials().await?;
        ensure!(current(), t("Vault changed."));
        let preview = Self::call_at(
            &root,
            "officialHistoryPreview",
            json!({"credentials": credentials}),
        )
        .await?;
        ensure!(current(), t("Vault changed."));
        let number = |key: &str| {
            preview[key]
                .as_u64()
                .context(t("Could not read version history."))
        };
        let count = number("count")?;
        if count == 0 {
            self.inform(t("No earlier versions."));
            return Ok(());
        }
        let bytes = number("bytes")?;
        let through = number("through")?;
        let text = tr!(
            "{0}\n{1} versions · {2} bytes\n\nOnly older versions of this vault on Sanukite Sync will be deleted. Current files and local history will be kept. This cannot be undone.",
            root.display(),
            count,
            bytes
        );
        let dialog = self.dialog(t("Delete old versions?"), &message(&text));
        let cancel = dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        dialog
            .add_button(t("Delete"), gtk::ResponseType::Accept)
            .add_css_class("destructive-action");
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(&cancel));
        let answer = dialog.run_future().await;
        dialog.close();
        if answer != gtk::ResponseType::Accept {
            return Ok(());
        }
        ensure!(current(), t("Vault changed."));
        let deleted = Self::call_at(
            &root,
            "officialHistoryCleanup",
            json!({
                "credentials": credentials, "count": count, "bytes": bytes, "through": through
            }),
        )
        .await?;
        ensure!(current(), t("Vault changed."));
        let count = deleted["count"]
            .as_u64()
            .context(t("Could not read version history."))?;
        self.inform(&tr!("Deleted versions: {0}", count));
        Ok(())
    }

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
            let page = result.as_array().context(t("Cannot load sync history."))?;
            if page.is_empty() {
                self.inform(t("No earlier versions."));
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
                    tr!(
                        "{0} · Revision {1} · {2} encrypted bytes",
                        date,
                        v["seq"],
                        v["size"]
                    )
                })
                .collect();
            if page.len() == 64 {
                rows.push(t("Show older versions").into());
            }
            let Some(index) = self.pick(&format!("Sanukite Sync · {path}"), rows).await else {
                return Ok(None);
            };
            if index == page.len() {
                before = page[index - 1]["seq"]
                    .as_i64()
                    .context(t("Invalid version."))?;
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
            self.report(t(
                "This revision records a deletion. Choose an earlier one.",
            ));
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
        let file = config().context(t("Check the service configuration."))?;
        let endpoint = file["endpoint"]
            .as_str()
            .context(t("Check the sync destination."))?;
        let form = gtk::Box::new(Vertical, 8);
        form.append(&message(&tr!(
            "{0}\nLeave the recovery key blank for a new vault.",
            endpoint
        )));
        let slot = choice(t("Vault number"));
        for id in ["1", "2", "3"] {
            slot.append_text(id)
        }
        slot.set_active(Some(0));
        form.append(&slot);
        let key = gtk::PasswordEntry::builder()
            .placeholder_text(t("Recovery key"))
            .build();
        speak_as(&key, t("Recovery key"));
        form.append(&key);
        let qr = gtk::CheckButton::with_label(t("Sign in with a QR code"));
        if file["oidc"]["device_url"].is_string() {
            form.append(&qr);
        }
        if self.ask(OFFICIAL, &form, t("Sign in"), "").await != gtk::ResponseType::Accept {
            return Ok(None);
        }
        let mut recovery = key.text().trim().to_owned();
        if recovery.is_empty() {
            recovery = self.call("officialKey", json!({})).await?["key"]
                .as_str()
                .context(t("Could not retrieve the recovery key."))?
                .into();
            if !self
                .confirm(
                    t("Save recovery key"),
                    &tr!("{0}\nWithout the key or a connected device, your notes cannot be recovered.", recovery
                    ),
                    t("I saved the key"),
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
                .context(t("Enter the sign-in redirect URL."))?;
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
        let instructions = message(t("Loading QR code…"));
        form.append(&instructions);
        let dialog = self.dialog(t("QR code sign-in"), &form);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        let polling = async {
            let mut step = self
                .call("oidcDeviceBegin", json!({"settings":settings}))
                .await?;
            let (texture, _) =
                crate::presentation::thumbnail(json!({"base64":step["qr"]}), "png", 320, None, 1)
                    .context(t("Cannot display QR code."))?;
            form.prepend(&named(
                gtk::Picture::for_paintable(&texture),
                t("Sign-in QR code"),
            ));
            let expires = glib::DateTime::from_unix_local(
                step["expires"]
                    .as_i64()
                    .context(t("Missing expiration date."))?,
            )?
            .format("%H:%M:%S")?;
            instructions.set_text(&tr!("Scan with another device and verify the URL and code before approving.\n{1}\n{2} · Expires {0}", expires,
                step["url"].as_str().context(t("Missing URL."))?,
                step["user_code"].as_str().context(t("Missing code."))?
            ));
            loop {
                let seconds = step["interval"].as_u64().context(t("Restart sign-in."))?;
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
        let data: Value = serde_json::from_str(&stored_secret(root.clone()).await?)?;
        let next = self
            .call("oidcRefresh", json!({"refresh":data["refresh"]}))
            .await?;
        let updated = self.bind_managed(data, next, false).await?;
        secret(root, Secret::Store(updated.to_string())).await?;
        Ok(())
    }
    pub async fn manage_existing(&self) -> Result<()> {
        let data: Value = serde_json::from_str(&stored_secret(self.root()).await?)?;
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
            ("close", t("Close"))
        } else {
            ("connect", t("Connect this vault"))
        }];
        if p["active"] != true {
            if sales {
                choices.extend([("month", t("Monthly")), ("year", t("Annual"))]);
            }
            choices.push(("restore", t("Restore purchases")));
        }
        if p["source"] == "stripe" {
            choices.push(("manage", t("Manage subscription")))
        }
        choices.push(("delete", t("Delete account")));
        let date = |key: &str| {
            p[key]
                .as_i64()
                .filter(|v| *v > 0)
                .and_then(|v| glib::DateTime::from_unix_local(v / 1000).ok())
                .and_then(|d| d.format("%Y-%m-%d").ok())
                .unwrap_or_else(|| "—".into())
        };
        let form = gtk::Box::new(Vertical, 8);
        form.append(&message(&tr!(
            "{0} · Expires {1} · Export by {2}\n{3} / {4} bytes\n{5}",
            if p["active"] == true {
                t("Active")
            } else {
                t("No subscription")
            },
            date("expires"),
            date("readUntil"),
            p["used"],
            p["capacity"],
            p["account"].as_str().unwrap_or("—")
        )));
        if let Some(notice) = p["storageNotice"].as_str().filter(|s| !s.is_empty()) {
            form.append(&message(notice));
        }
        let menu = choice(t("Action"));
        for (_, name) in &choices {
            menu.append_text(name)
        }
        menu.set_active(Some(0));
        form.append(&menu);
        if self.ask(OFFICIAL, &form, t("Next"), "").await != gtk::ResponseType::Accept {
            return Ok(false);
        }
        let (choice, label) = choices[menu.active().unwrap_or(0) as usize];
        match choice {
            "delete" => {
                if !self.confirm(t("Delete account"),t("Permanently delete all vaults from Sanukite Sync? Local copies remain. Cancel any subscription separately in the store."),t("Request deletion")).await{return Ok(false)}
                args["account"] = p["account"].clone();
                self.call("officialDelete", args).await?;
                if linked {
                    self.disconnect().await?;
                }
                self.inform(t("Deletion requested."));
                Ok(false)
            }
            "manage" => {
                payment_browser(&self.call("officialManage", args).await?["url"])?;
                Ok(false)
            }
            "month" | "year" | "restore" => {
                let reference = gtk::PasswordEntry::builder()
                    .placeholder_text(t("Stripe purchase reference"))
                    .build();
                speak_as(&reference, t("Stripe purchase reference"));
                if choice != "restore" {
                    if !sales || !self.confirm(label,t("Review the price, renewal terms and cancellation policy before paying."),t("Go to checkout")).await{return Ok(false)}
                    args["period"] = json!(choice);
                    let checkout = self.call("officialCheckout", args.clone()).await?;
                    reference.set_text(checkout["reference"].as_str().unwrap_or(""));
                    payment_browser(&checkout["url"])?;
                }
                if self
                    .ask(t("Verify purchase"), &reference, t("Verify"), "")
                    .await
                    != gtk::ResponseType::Accept
                {
                    return Ok(false);
                }
                args["source"] = json!("stripe");
                args["reference"] = json!(reference.text().trim());
                let updated = self.call("officialSubscription", args).await?;
                ensure!(
                    updated["active"] == true,
                    t("No active subscription found.")
                );
                Ok(!linked)
            }
            _ => Ok(!linked),
        }
    }
}
