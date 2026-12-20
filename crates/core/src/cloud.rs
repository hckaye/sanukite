use crate::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use hmac::{Hmac, Mac};
use reqwest::{
    Url,
    blocking::{Client as Http, RequestBuilder, Response},
};
use sanukite_transport::{Change, Client, Error};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{io::Read, time::Duration};

pub const PREFIX: &str = "sanukite-sync-v1:";
const MAX: usize = 50_000_000;
pub trait Remote {
    fn vault_id(&self) -> &str;
    fn changes(&self, after: i64) -> Result<Vec<Change>>;
    fn push(&self, id: &str, path: &str, base: i64, data: Option<&[u8]>) -> Result<i64>;
}
impl Remote for Client {
    fn vault_id(&self) -> &str {
        Client::vault_id(self)
    }
    fn changes(&self, after: i64) -> Result<Vec<Change>> {
        Ok(Client::current(self, after)?)
    }
    fn push(&self, id: &str, path: &str, base: i64, data: Option<&[u8]>) -> Result<i64> {
        Ok(Client::push(self, id, path, base, data)?)
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut random = [0; N];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("OS の乱数が利用できません"))?;
    Ok(random)
}
pub fn new_key() -> Result<Value> {
    Ok(json!({"key":URL_SAFE_NO_PAD.encode(random::<32>()?)}))
}
#[derive(Serialize, Deserialize)]
struct Credentials {
    endpoint: String,
    vault: String,
    account: String,
    token: String,
    key: String,
}
#[derive(Deserialize)]
struct Metadata {
    seq: i64,
    id: String,
    file: String,
    base: i64,
    size: usize,
}
#[derive(Deserialize)]
struct Revision {
    #[serde(flatten)]
    meta: Metadata,
    created: i64,
}

fn history_page(reader: impl Read, file: &str, before: i64) -> Result<Vec<Revision>> {
    let page: Vec<Revision> = serde_json::from_reader(reader.take(128 * 1024))?;
    ensure!(page.len() <= 64, "履歴の件数が不正です");
    let mut bound = before;
    for revision in &page {
        let m = &revision.meta;
        ensure!(
            m.file == file
                && m.base >= 0
                && m.seq > m.base
                && (bound == 0 || m.seq < bound)
                && (40..=MAX + 8192).contains(&m.size)
                && revision.created > 0,
            "履歴の対象、順序またはサイズが不正です"
        );
        bound = m.seq;
    }
    Ok(page)
}
#[derive(Serialize, Deserialize)]
struct FileData {
    path: String,
    #[serde(with = "serde_bytes")]
    body: Option<Vec<u8>>,
}
struct Keys {
    cipher: XChaCha20Poly1305,
    index: [u8; 32],
    fingerprint: String,
}
impl Keys {
    fn derive(encoded: &str, account: &str, vault: &str) -> Result<Self> {
        let secret = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .context("復旧キーの形式を確認してください")?;
        ensure!(secret.len() == 32, "復旧キーの長さを確認してください");
        let salt = format!("Sanukite/Sync/1/{account}/{vault}");
        let kdf = hkdf::Hkdf::<Sha256>::new(Some(salt.as_bytes()), &secret);
        let mut key = [0; 32];
        let mut index = [0; 32];
        let mut identity = [0; 32];
        kdf.expand(b"file", &mut key).expect("fixed key length");
        kdf.expand(b"index", &mut index).expect("fixed key length");
        kdf.expand(b"identity", &mut identity)
            .expect("fixed key length");
        Ok(Self {
            cipher: XChaCha20Poly1305::new(&key.into()),
            index,
            fingerprint: vault::hash(&identity),
        })
    }
    fn file_id(&self, path: &str) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.index).expect("HMAC key");
        mac.update(path.as_bytes());
        format!("{:x}", mac.finalize().into_bytes())
    }
    fn protect(&self, path: &str, id: &str, base: i64, body: Option<&[u8]>) -> Result<Vec<u8>> {
        ensure!(
            body.is_none_or(|b| b.len() <= MAX),
            "公式同期の上限は 1 ファイル 50 MB です"
        );
        let nonce = random::<24>()?;
        let aad = format!("{}:{id}:{base}", self.file_id(path));
        let plain = rmp_serde::to_vec(&(path, body.map(serde_bytes::Bytes::new)))?;
        let mut sealed = self
            .cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &plain,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow::anyhow!("暗号化に失敗しました"))?;
        sealed.splice(0..0, nonce);
        Ok(sealed)
    }
    fn open(&self, meta: Metadata, bytes: &[u8]) -> Result<Change> {
        ensure!(
            bytes.len() == meta.size && bytes.len() >= 40 && meta.seq > meta.base,
            "暗号化データが不完全です"
        );
        let (nonce, ciphertext) = bytes.split_at(24);
        let aad = format!("{}:{}:{}", meta.file, meta.id, meta.base);
        let plain = self
            .cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow::anyhow!("復号できません。復旧キーを確認してください"))?;
        let file: FileData = rmp_serde::from_slice(&plain)?;
        ensure!(
            self.file_id(&file.path) == meta.file,
            "暗号化データの対象が異なります"
        );
        Ok(Change {
            seq: meta.seq,
            id: meta.id,
            path: file.path,
            data: file.body,
        })
    }
}

pub struct Official {
    credentials: Credentials,
    http: Http,
    keys: Keys,
    identity: String,
}
fn send(request: RequestBuilder) -> Result<Response> {
    send_with_context(request, false)
}
fn send_with_context(request: RequestBuilder, purchase: bool) -> Result<Response> {
    let res = request.send().map_err(|_| Error::Connection)?;
    match res.status().as_u16() {
        200..=299 => Ok(res),
        401 | 403 => Err(Error::Unauthorized.into()),
        402 => bail!("契約状態を確認してください。端末で編集を続けられます"),
        409 if purchase => bail!("契約済みか、先の購入が処理中です。契約状態を更新してください"),
        429 if purchase => {
            bail!("現在は新規契約の受付枠がいっぱいです。時間をおいてお試しください")
        }
        503 if purchase => bail!("現在、新規契約の受付を停止しています。端末で編集を続けられます"),
        409 => Err(Error::Conflict(0).into()),
        413 => bail!("容量またはファイルの上限を超えています"),
        429 => bail!("サービス側で同期を保留中です。端末への保存は続けられます"),
        code => Err(Error::Http(code).into()),
    }
}
impl Official {
    pub fn account(op: &str, r: &Value) -> Result<Value> {
        let endpoint = field(r, "endpoint")?.trim_end_matches('/');
        let http = Self::http(endpoint)?;
        let req = match op {
            "officialAccount" => http.get(format!("{endpoint}/account")),
            "officialPreflight" => {
                let source = field(r, "source")?;
                ensure!(
                    matches!(source, "apple" | "play"),
                    "ストアを確認してください"
                );
                http.post(format!("{endpoint}/preflight"))
                    .json(&json!({"source":source}))
            }
            "officialCheckout" => http
                .post(format!("{endpoint}/checkout"))
                .json(&json!({"period":field(r,"period")?})),
            "officialSubscription" => http
                .post(format!("{endpoint}/subscription"))
                .json(&json!({"source":field(r,"source")?,"reference":field(r,"reference")?})),
            "officialManage" => http.post(format!("{endpoint}/manage")),
            "officialDelete" => http
                .delete(format!("{endpoint}/account"))
                .header("x-confirm-deletion", field(r, "account")?),
            _ => bail!("未対応の操作です"),
        };
        let result: Value = send_with_context(
            req.bearer_auth(field(r, "token")?),
            matches!(op, "officialCheckout" | "officialPreflight"),
        )?
        .json()?;
        if op == "officialPreflight" {
            ensure!(
                result["source"] == r["source"]
                    && uuid::Uuid::parse_str(field(&result, "account")?).is_ok()
                    && result["reservedUntil"].as_u64().is_some_and(|ms| ms > 0),
                "購入の受付を確認できません。契約状態を更新してください"
            );
        }
        if matches!(op, "officialCheckout" | "officialManage") {
            let url = Url::parse(field(&result, "url")?)?;
            ensure!(
                matches!(
                    url.origin().ascii_serialization().as_str(),
                    "https://checkout.stripe.com" | "https://billing.stripe.com"
                ),
                "決済画面の URL が無効です"
            );
        }
        Ok(result)
    }
    fn http(endpoint: &str) -> Result<Http> {
        let url = Url::parse(endpoint)?;
        ensure!(
            url.scheme() == "https" && url.origin().ascii_serialization() == endpoint,
            "公式同期には HTTPS オリジンを指定してください"
        );
        Ok(Http::builder()
            .https_only(true)
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()?)
    }
    pub fn connect(r: &Value) -> Result<(Self, String)> {
        let endpoint = field(r, "endpoint")?.trim_end_matches('/');
        let token = field(r, "token")?;
        let profile: Value = send(
            Self::http(endpoint)?
                .get(format!("{endpoint}/account"))
                .bearer_auth(token),
        )?
        .json()?;
        let cred = Credentials {
            endpoint: endpoint.to_owned(),
            token: token.to_owned(),
            account: field(&profile, "account")?.to_owned(),
            key: field(r, "key")?.trim().to_owned(),
            vault: field(r, "vault")?.to_owned(),
        };
        let credentials = format!("{PREFIX}{}", serde_json::to_string(&cred)?);
        let client = Self::from_credentials(&credentials)?;
        send(client.request("changes?after=0")).context("契約と復旧キーを確認してください")?;
        Ok((client, credentials))
    }
    pub fn from_credentials(encoded: &str) -> Result<Self> {
        let c: Credentials =
            serde_json::from_str(encoded.strip_prefix(PREFIX).context("認可が必要です")?)?;
        ensure!(
            matches!(c.vault.as_str(), "1" | "2" | "3")
                && uuid::Uuid::parse_str(&c.account).is_ok(),
            "Vault 指定が不正です"
        );
        let http = Self::http(&c.endpoint)?;
        let keys = Keys::derive(&c.key, &c.account, &c.vault)?;
        let identity = format!("{PREFIX}{}/{}/{}", c.endpoint, c.account, c.vault);
        Ok(Self {
            credentials: c,
            http,
            keys,
            identity,
        })
    }
    fn request(&self, route: &str) -> RequestBuilder {
        let c = &self.credentials;
        let url = format!("{}/v1/{}/{route}", c.endpoint, c.vault);
        let req = if route == "push" {
            self.http.post(url)
        } else {
            self.http.get(url)
        };
        req.bearer_auth(&c.token)
            .header("x-vault-key", &self.keys.fingerprint)
    }
    fn metadata(&self, after: i64) -> Result<Vec<Metadata>> {
        let page: Vec<Metadata> = serde_json::from_reader(
            send(self.request(&format!("changes?after={after}")))?.take(128 * 1024),
        )?;
        ensure!(page.len() <= 64, "同期先の件数が不正です");
        let mut last = after;
        for entry in &page {
            ensure!(
                entry.seq > last && entry.size <= MAX + 8192,
                "版の順序またはサイズが不正です"
            );
            last = entry.seq;
        }
        Ok(page)
    }
    pub fn preview_key(&self, path: &str) -> String {
        self.keys.file_id(path)
    }
    pub fn preview_sizes(&self) -> Result<std::collections::HashMap<String, u64>> {
        let mut files = std::collections::HashMap::new();
        let mut after = 0;
        loop {
            let page = self.metadata(after)?;
            if page.is_empty() {
                return Ok(files);
            }
            for entry in page {
                after = entry.seq;
                files.insert(entry.file, entry.size as u64);
            }
        }
    }
    fn download(&self, entry: Metadata) -> Result<Change> {
        let mut bytes = vec![];
        send(self.request(&format!("blob/{}", entry.seq)))?
            .take(entry.size as u64 + 1)
            .read_to_end(&mut bytes)?;
        self.keys.open(entry, &bytes)
    }
    pub fn history(&self, op: &str, r: &Value) -> Result<Value> {
        let path = field(r, "path")?;
        ensure!(
            vault::note_path(path) && path.split('/').all(sanukite_transport::safe_component),
            "Markdown を選んでください"
        );
        let seq = if op == "officialRevision" {
            Some(
                r["seq"]
                    .as_i64()
                    .filter(|n| *n > 0)
                    .context("版を指定してください")?,
            )
        } else {
            None
        };
        let before = match seq {
            Some(n) => n.checked_add(1).context("版が不正です")?,
            None if r["before"].is_null() => 0,
            None => r["before"]
                .as_i64()
                .filter(|n| *n >= 0)
                .context("履歴の開始位置が不正です")?,
        };
        let file = self.keys.file_id(path);
        let res = send(self.request(&format!("history?file={file}&before={before}")))?;
        let page = history_page(res, &file, before)?;
        if let Some(n) = seq {
            let entry = page
                .into_iter()
                .next()
                .filter(|v| v.meta.seq == n)
                .context("指定の版は履歴にありません")?;
            let change = self.download(entry.meta)?;
            ensure!(change.path == path, "復号したノートが異なります");
            let text = change.data.as_deref().map(vault::text_of).transpose()?;
            return Ok(json!({"text":text}));
        }
        Ok(Value::Array(
            page.iter()
                .map(|v| json!({"seq":v.meta.seq,"created":v.created,"size":v.meta.size}))
                .collect(),
        ))
    }
}
impl Remote for Official {
    fn vault_id(&self) -> &str {
        &self.identity
    }
    fn changes(&self, after: i64) -> Result<Vec<Change>> {
        let entries = self.metadata(after)?;
        let mut page = vec![];
        let mut total = 0;
        for entry in entries {
            if !page.is_empty() && total + entry.size > 8_000_000 {
                break;
            }
            total += entry.size;
            page.push(self.download(entry)?);
        }
        Ok(page)
    }
    fn push(&self, id: &str, path: &str, base: i64, data: Option<&[u8]>) -> Result<i64> {
        let bytes = self.keys.protect(path, id, base, data)?;
        let reply: Value = send(
            self.request("push")
                .header("x-change-id", id)
                .header("x-file-id", self.keys.file_id(path))
                .header("x-base", base)
                .body(bytes),
        )?
        .json()?;
        reply["seq"]
            .as_i64()
            .filter(|n| *n > base)
            .context("同期先から版が返りませんでした")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_binds_file_cursor_and_limits_before_downloading() {
        let row = |n| json!({"seq":n,"file":"digest","id":"c","base":1,"size":80,"created":1234});
        let page = json!([row(8), row(4)]).to_string();
        assert_eq!(
            history_page(page.as_bytes(), "digest", 9).unwrap()[0]
                .meta
                .seq,
            8
        );
        assert!(history_page(page.as_bytes(), "other", 9).is_err());
        assert!(history_page(page.as_bytes(), "digest", 8).is_err());
        let reversed = json!([row(4), row(8)]).to_string();
        assert!(history_page(reversed.as_bytes(), "digest", 0).is_err());
        let mut large = row(8);
        large["size"] = json!(MAX + 8193);
        assert!(history_page(json!([large]).to_string().as_bytes(), "digest", 0).is_err());
    }
    #[test]
    fn official_envelope_roundtrip_and_wrong_vault_protection() {
        let key = new_key().unwrap();
        let keys = Keys::derive(key["key"].as_str().unwrap(), "account", "1").unwrap();
        let other = Keys::derive(key["key"].as_str().unwrap(), "account", "2").unwrap();
        for data in [Some("未公開の構想".as_bytes()), None] {
            let blob = keys.protect("研究.md", "change", 5, data).unwrap();
            let meta = || Metadata {
                seq: 6,
                id: "change".into(),
                file: keys.file_id("研究.md"),
                base: 5,
                size: blob.len(),
            };
            let file = keys.open(meta(), &blob).unwrap();
            assert_eq!(file.path, "研究.md");
            assert_eq!(file.data.as_deref(), data);
            assert!(other.open(meta(), &blob).is_err());
        }
    }
}
