use crate::Store;
use anyhow::{Context, Result, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rusqlite::{Connection, Transaction};
use sanukite_transport::Invite;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Qr,
    Pin,
    Oidc,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IdentityProvider {
    pub device_url: String,
    pub verification_origin: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub client_id: String,
    pub scope: String,
    #[serde(default)]
    pub audience: String,
    pub subjects: BTreeMap<String, Vec<String>>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Policy {
    pub methods: Vec<Method>,
    pub oidc: Option<IdentityProvider>,
}

impl Policy {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.methods.is_empty(),
            "select at least one authentication method"
        );
        ensure!(
            self.methods.contains(&Method::Oidc) == self.oidc.is_some(),
            "oidc requires both --auth oidc and --oidc-config"
        );
        if let Some(idp) = &self.oidc {
            sanukite_providers::validate_device(&serde_json::to_value(idp)?)?;
            ensure!(
                !idp.subjects.is_empty()
                    && idp
                        .subjects
                        .values()
                        .all(|v| !v.is_empty() && v.iter().all(|s| !s.trim().is_empty())),
                "set HTTPS UserInfo and a subject allowlist for each Vault"
            );
        }
        Ok(())
    }
    pub(crate) fn read(db: &Connection) -> Result<Self> {
        let raw: String = db.query_row("SELECT policy FROM registration WHERE id=1", [], |r| {
            r.get(0)
        })?;
        serde_json::from_str(&raw).context("invalid stored authentication policy")
    }
    pub(crate) fn apply(&self, tx: &Transaction) -> Result<()> {
        self.validate()?;
        if Self::read(tx)? != *self {
            tx.execute("DELETE FROM invites", [])?;
            tx.execute(
                "UPDATE registration SET policy=?",
                [serde_json::to_string(self)?],
            )?;
        }
        Ok(())
    }
}
impl Store {
    pub fn policy(&self) -> Result<Policy> {
        Policy::read(&self.0)
    }
    pub fn issue_pin(&mut self, name: &str, pin: &str) -> Result<Invite> {
        ensure!(
            (6..=12).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()),
            "PIN は半角数字 6～12 桁です"
        );
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("no system randomness"))?;
        let salt =
            SaltString::encode_b64(&bytes).map_err(|_| anyhow::anyhow!("salt unavailable"))?;
        let verifier = Argon2::default()
            .hash_password(pin.as_bytes(), &salt)
            .map_err(|_| anyhow::anyhow!("cannot store PIN"))?
            .to_string();
        self.issue_grant(name, Method::Pin, Some(&verifier), None)
    }
    // Local admin command. Only the configured IdP receives the device code.
    // The app gets a single-use transfer grant after account authorization.
    pub fn issue_oidc(
        &mut self,
        name: &str,
        show: impl FnOnce(&str, &str, &str) -> Result<()>,
    ) -> Result<Invite> {
        let policy = self.policy()?;
        let provider = policy.oidc.as_ref().context("OIDC disabled")?;
        ensure!(
            provider.subjects.contains_key(name),
            "Vault not enabled for OIDC"
        );
        let settings = serde_json::to_value(provider)?;
        let mut reply = sanukite_providers::device_begin(&settings)?;
        show(
            reply["url"].as_str().context("verification URL")?,
            reply["qr_url"].as_str().context("verification QR")?,
            reply["user_code"].as_str().context("user code")?,
        )?;
        let access = loop {
            let interval = reply["interval"].as_u64().context("missing interval")?;
            std::thread::sleep(std::time::Duration::from_secs(interval));
            reply = sanukite_providers::device_poll(
                reply["pending"].as_str().context("missing challenge")?,
            )?;
            if let Some(token) = reply["token"].as_str() {
                break token;
            }
        };
        let subject = sanukite_providers::device_subject(&settings, access)?;
        self.grant_subject(name, &subject, &policy)
    }

    fn grant_subject(&mut self, name: &str, subject: &str, policy: &Policy) -> Result<Invite> {
        ensure!(
            policy
                .oidc
                .as_ref()
                .and_then(|p| p.subjects.get(name))
                .is_some_and(|ids| ids.iter().any(|id| id == subject)),
            "account not allowed for this Vault"
        );
        self.issue_grant(name, Method::Oidc, None, Some(policy))
    }
}

pub(crate) fn matches_pin(stored: &str, pin: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(pin.as_bytes(), &hash)
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Exposure, Server};
    use sanukite_transport::Client;

    #[test]
    fn oidc_is_scoped_to_vault_and_current_policy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("data");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let mut host =
            runtime.block_on(Server::bind(&path, "127.0.0.1:0".parse()?, Exposure::Lan))?;
        let old = host.first_invite.take().unwrap();
        runtime.spawn(host.serve());
        let mut store = Store::open(&path)?;
        let mut policy = Policy {
            methods: vec![Method::Oidc],
            oidc: None,
        };
        assert!(policy.validate().is_err());
        policy.oidc = Some(serde_json::from_value(serde_json::json!({
            "device_url":"https://id.example/device", "token_url":"https://id.example/token",
            "verification_origin":"https://id.example", "userinfo_url":"https://id.example/me",
            "client_id":"native", "scope":"openid", "subjects":{"main":["id-1"],"other":["id-2"]}
        }))?);
        let tx = store.0.transaction()?;
        policy.apply(&tx)?;
        tx.commit()?;
        assert!(matches!(
            Client::pair(&old.encode(), "old"),
            Err(sanukite_transport::Error::Unauthorized)
        ));
        assert!(store.issue("main").is_err());
        assert!(store.grant_subject("other", "id-1", &policy).is_err());
        let invite = store.grant_subject("main", "id-1", &policy)?;
        Client::pair(&invite.encode(), "phone")?;
        let tx = store.0.transaction()?;
        let mut updated = Policy::read(&tx)?;
        updated.oidc.as_mut().unwrap().subjects.remove("main");
        updated.apply(&tx)?;
        tx.commit()?;
        assert!(store.grant_subject("main", "id-1", &policy).is_err());
        assert_eq!(store.devices()?.len(), 1);
        Ok(())
    }
}
