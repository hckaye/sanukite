//! HTML apps kept in a Vault. Their sources stay out of the sync log and the search index.
//! A session serves one fixed snapshot of the entry page and the files it refers to.
//! Scripts and note access need a grant for exactly that content on this device.
use crate::{
    vault::{hash, original_style, rev, text_of, writing},
    *,
};
use regex::Regex;
use rusqlite::{OptionalExtension, params};
use sanukite_transport::safe_component;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use walkdir::WalkDir;

pub const SOURCE_TYPES: [&str; 6] = ["html", "htm", "css", "js", "mjs", "json"];
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "avif", "svg"];
const MAX_SOURCE: usize = 1024 * 1024;
const MAX_PICTURE: usize = 5 * 1024 * 1024;
const MAX_FILES: usize = 64;
const MAX_TOTAL: usize = 16 * 1024 * 1024;
const MAX_SESSIONS: usize = 8;
const MAX_NOTES: usize = 32;
const MAX_PENDING: i64 = 20;
// A build for a store that does not accept scripts sets this variable. It serves static pages only
// and cannot be unlocked on the device.
const SCRIPTS: bool = option_env!("SANUKITE_STATIC_APPS").is_none();

const STATIC_POLICY: &str = "default-src 'none'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; media-src 'self'; script-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
// No worker of any kind: a page must not keep code running outside its own document.
// The sandbox keeps the origin and scripts, and lets a form raise its submit event (form-action
// still stops the submission). Popups, downloads and modal dialogs stay off in the engine itself.
const SCRIPT_POLICY: &str = "default-src 'none'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; media-src 'self'; script-src 'self' 'unsafe-inline'; connect-src 'self'; worker-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; sandbox allow-scripts allow-same-origin allow-forms";
// Device features and the clipboard stay off, whatever the web view would allow by default.
const FEATURES: &str = "accelerometer=(), autoplay=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), display-capture=(), encrypted-media=(), fullscreen=(), geolocation=(), gyroscope=(), hid=(), idle-detection=(), local-fonts=(), magnetometer=(), microphone=(), midi=(), payment=(), publickey-credentials-get=(), screen-wake-lock=(), serial=(), usb=(), window-management=(), xr-spatial-tracking=()";

// The page talks to its host through this object only. Each host delivers replies and
// events by calling the receiver it installs; no native object is exposed to the page.
const SHIM: &str = r#"(() => {
  if (window.sanukite) return;
  // Android gives the page one end of a channel after the page began, and no object of its own.
  let port = null;
  const early = [];
  const onPort = e => {
    if (e.data !== 'sanukite' || e.ports.length !== 1) return;
    window.removeEventListener('message', onPort);
    e.stopImmediatePropagation();
    port = e.ports[0];
    port.onmessage = e => receive(JSON.parse(e.data));
    for (const message of early.splice(0)) port.postMessage(message);
  };
  const channel = message => { if (port) port.postMessage(message); else early.push(message); };
  const send = message => {
    if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(message);
    else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.sanukite)
      window.webkit.messageHandlers.sanukite.postMessage(message);
    else channel(JSON.stringify(message));
  };
  const waiting = new Map();
  const listeners = new Set();
  let next = 1;
  const receive = data => {
    if (!data || typeof data !== 'object') return;
    if (data.seq !== undefined) {
      const entry = waiting.get(data.seq);
      if (!entry) return;
      waiting.delete(data.seq);
      if (data.ok) entry.resolve(data.data); else entry.reject(new Error(String(data.error || 'failed')));
    } else if (typeof data.event === 'string') {
      for (const listener of listeners) { try { listener(data); } catch (_) {} }
    }
  };
  if (window.chrome && window.chrome.webview) window.chrome.webview.addEventListener('message', e => receive(e.data));
  else if (!window.webkit) window.addEventListener('message', onPort);
  Object.defineProperty(window, '__sanukiteReceive', { value: receive });
  const call = (name, fields) => new Promise((resolve, reject) => {
    const seq = next++;
    waiting.set(seq, { resolve, reject });
    try { send(Object.assign({ seq, call: name }, fields)); }
    catch (error) { waiting.delete(seq); reject(error); }
  });
  Object.defineProperty(window, 'sanukite', { value: Object.freeze({
    pickNote: () => call('pickNote', {}),
    readNote: id => call('readNote', { id: String(id) }),
    proposeEdit: (id, version, text) => call('proposeEdit', { id: String(id), version: String(version), text: String(text) }),
    onEvent: listener => { listeners.add(listener); return () => listeners.delete(listener); }
  }) });
})();"#;

// What an agent has to know to write a page for this host. Kept beside the rules it describes.
const RULES: &str = r#"A Vault app is an HTML page stored in the Vault, with the files it references.

Files
- Source: .html .htm .css .js .mjs .json, UTF-8, up to 1 MiB each. Pictures: .png .jpg .jpeg .gif .webp .bmp .avif .svg, up to 5 MiB each. One page loads at most 64 files and 16 MiB.
- A page loads only files in its own folder and below. Name them with literal relative paths: src, href, poster, CSS url() and @import, import ... from '...', import('...') and fetch('...'). A path built at run time is not loaded. Remote URLs, other schemes and other folders are not loaded. Inline scripts and styles are allowed.

Display
- The page is first displayed without scripts, so its HTML should say what it does.
- JavaScript runs only after the person grants this exact set of files in the application. Any changed file ends the grant.
- A running page has no network, no worker, no popup or dialog, no download, no clipboard and no device feature. Every display gets a new origin, so localStorage, IndexedDB and cookies of an earlier display are gone. Keep data in a note.
- The same page runs on phones, tablets and computers, so fit it to a narrow screen and to touch. Frames, eval, WebGL, WebAssembly and Web Audio are missing on some of them.

Notes (window.sanukite, present only while scripts run)
- pickNote() -> Promise<{id, name}>. The person chooses one Markdown note in a native list. The id works while the page stays open, for at most 32 notes.
- readNote(id) -> Promise<{text, version}>.
- proposeEdit(id, version, text) -> Promise<{proposalId}>. Pass the version from readNote and the complete new text. The person reviews the difference. Nothing is saved before approval, and a stale version is refused.
- onEvent(listener) -> function that removes the listener. Events: {event: "note", id, name} when the person chose a note with the button of the application, {event: "saved", proposalId, version} after approval, {event: "rejected", proposalId}. Read the note again after "saved".
- A rejected promise carries a message for the person. Read the note again before proposing another edit."#;

/// For an agent that reaches the Vault through MCP.
pub fn guide() -> String {
    format!(
        "{RULES}\n\nWriting files\n- Create or change a file with propose_source: one call per file with its complete text. Pass an empty version for a new file, or the version from read_source to replace one. A person reviews every file before it is written."
    )
}

/// For an assistant that answers in the AI panel. It cannot write: the files of its answer
/// become proposals a person reviews.
pub fn brief(request: &str) -> String {
    format!(
        "The person asks for an HTML app in their Sanukite Vault, the current folder. You have read access only.\n\n{RULES}\n\nAnswering\n- Read the notes the request mentions before you write the app.\n- Do not write files. Return every file you create or change in your answer: a line `FILE: <path from the Vault root>`, then a fenced code block with the complete text of that file. Use a fence longer than any run of backticks inside the file.\n- Put the files of one app in a folder of their own.\n- Say in a few sentences, in the language of the request, what the app does and which note it expects. The person reviews every file as a difference before it is saved.\n\nRequest:\n{request}"
    )
}

struct Asset {
    kind: String,
    bytes: Vec<u8>,
}

struct Snapshot {
    start: String,
    files: BTreeMap<String, Asset>,
    missing: Vec<String>,
    blocked: Vec<String>,
    scripts: bool,
    identity: String,
}

struct Session {
    root: String,
    entry: String,
    identity: String,
    files: BTreeMap<String, Asset>,
    granted: bool,
    notes: HashMap<String, String>,
    order: u64,
}

static SESSIONS: LazyLock<Mutex<HashMap<String, Session>>> = LazyLock::new(Default::default);
static ORDER: AtomicU64 = AtomicU64::new(0);

fn sessions() -> std::sync::MutexGuard<'static, HashMap<String, Session>> {
    SESSIONS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn extension(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn source_path(path: &str) -> bool {
    SOURCE_TYPES.contains(&extension(path).as_str()) && path.split('/').all(safe_component)
}

fn media(kind: &str) -> &'static str {
    match kind {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

// The flag marks a reference the browser resolves against the page, not the file it is in.
fn captures(pattern: &Regex, text: &str, page: bool, out: &mut Vec<(String, bool)>) {
    for found in pattern.captures_iter(text) {
        if let Some(value) = found.iter().skip(1).flatten().next() {
            out.push((value.as_str().to_owned(), page));
        }
    }
}

// Finding fewer references than a browser only leaves a file out of the snapshot, and the
// page then cannot load it. Nothing outside the snapshot is ever served.
fn references(kind: &str, text: &str) -> Vec<(String, bool)> {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b(?:src|href|poster)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'<>`]+))"#)
            .unwrap()
    });
    static STYLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(?:url\(\s*(?:"([^"]*)"|'([^']*)'|([^\s"')]+))\s*\)|@import\s+(?:"([^"]*)"|'([^']*)'))"#,
        )
        .unwrap()
    });
    static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:\bimport\s*\(?\s*|\bfrom\s*)(?:"([^"\n]*)"|'([^'\n]*)')"#).unwrap()
    });
    static FETCH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\bfetch\s*\(\s*(?:"([^"\n]*)"|'([^'\n]*)')"#).unwrap());
    let mut out = vec![];
    match kind {
        "html" | "htm" => {
            captures(&MARKUP, text, false, &mut out);
            captures(&STYLE, text, false, &mut out);
            captures(&IMPORT, text, false, &mut out);
            captures(&FETCH, text, false, &mut out);
        }
        "css" => captures(&STYLE, text, false, &mut out),
        "js" | "mjs" => {
            captures(&IMPORT, text, false, &mut out);
            captures(&FETCH, text, true, &mut out);
        }
        _ => {}
    }
    out
}

// None: nothing to load (a fragment or inline data). Err: a target this app may not load.
fn resolve(from: &str, reference: &str) -> Option<Result<String, ()>> {
    static SCHEME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").unwrap());
    let target = reference.trim();
    let target = target.split(['#', '?']).next().unwrap_or_default();
    if target.is_empty()
        || reference
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("data:")
    {
        return None;
    }
    if SCHEME.is_match(target) || target.starts_with("//") || target.contains('\\') {
        return Some(Err(()));
    }
    let Ok(decoded) = percent_encoding::percent_decode_str(target).decode_utf8() else {
        return Some(Err(()));
    };
    let mut parts: Vec<&str> = match decoded.strip_prefix('/') {
        Some(_) => vec![],
        None => from
            .rsplit_once('/')
            .map(|(folder, _)| folder.split('/').collect())
            .unwrap_or_default(),
    };
    for part in decoded.trim_start_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." if parts.pop().is_none() => return Some(Err(())),
            ".." => {}
            name => parts.push(name),
        }
    }
    let path = parts.join("/");
    let kind = extension(&path);
    let known = SOURCE_TYPES.contains(&kind.as_str()) || PICTURES.contains(&kind.as_str());
    Some(if known && parts.iter().all(|part| safe_component(part)) {
        Ok(path)
    } else {
        Err(())
    })
}

fn runs_script(kind: &str, bytes: &[u8]) -> bool {
    static ACTIVE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<script\b|\bon[a-z]+\s*=|javascript:").unwrap());
    match kind {
        "js" | "mjs" => true,
        "html" | "htm" | "svg" => ACTIVE.is_match(&String::from_utf8_lossy(bytes)),
        _ => false,
    }
}

impl Vault {
    fn app_file(&self, path: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        Self::read_file(&self.walk(path, false)?, limit)
    }

    fn snapshot(&self, entry: &str) -> Result<Snapshot> {
        ensure!(
            matches!(extension(entry).as_str(), "html" | "htm") && source_path(entry),
            crate::t("Select an HTML file.")
        );
        let base = entry
            .rsplit_once('/')
            .map(|(folder, _)| format!("{folder}/"))
            .unwrap_or_default();
        let start = entry[base.len()..].to_owned();
        let mut files = BTreeMap::new();
        let (mut missing, mut blocked) = (vec![], vec![]);
        let mut queue = vec![start.clone()];
        let mut total = 0;
        let mut scripts = false;
        while let Some(item) = queue.pop() {
            if files.contains_key(&item) || missing.contains(&item) {
                continue;
            }
            let kind = extension(&item);
            let limit = if SOURCE_TYPES.contains(&kind.as_str()) {
                MAX_SOURCE
            } else {
                MAX_PICTURE
            };
            let Some(bytes) = self.app_file(&format!("{base}{item}"), limit)? else {
                ensure!(item != start, crate::t("HTML file not found."));
                missing.push(item);
                continue;
            };
            total += bytes.len();
            ensure!(
                files.len() < MAX_FILES && total <= MAX_TOTAL,
                crate::t("The app exceeds the file count or size limit.")
            );
            if matches!(kind.as_str(), "html" | "htm" | "css" | "js" | "mjs") {
                let text = std::str::from_utf8(&bytes)
                    .ok()
                    .with_context(|| crate::tr!("Save {0} as UTF-8.", item))?;
                for (found, page) in references(&kind, text) {
                    match resolve(if page { &start } else { &item }, &found) {
                        Some(Ok(target)) => queue.push(target),
                        Some(Err(())) => blocked.push(found),
                        None => {}
                    }
                }
            }
            scripts |= runs_script(&kind, &bytes);
            files.insert(item, Asset { kind, bytes });
        }
        missing.sort();
        blocked.sort();
        blocked.dedup();
        let mut digest = Sha256::new();
        digest.update(b"sanukite-app-1\0");
        digest.update(entry.as_bytes());
        for (name, asset) in &files {
            digest.update([0]);
            digest.update(name.as_bytes());
            digest.update([0]);
            digest.update(Sha256::digest(&asset.bytes));
        }
        // A referenced file that appears later is new code as well.
        for name in &missing {
            digest.update([1]);
            digest.update(name.as_bytes());
        }
        Ok(Snapshot {
            start,
            files,
            missing,
            blocked,
            scripts,
            identity: format!("{:x}", digest.finalize()),
        })
    }

    fn grants(&self) -> Result<()> {
        Ok(self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_grants(entry TEXT PRIMARY KEY,identity TEXT NOT NULL,created INTEGER DEFAULT(unixepoch()))",
        )?)
    }

    // Requests an app made before its code changed, or before its grant was withdrawn.
    fn expire(&self, entry: &str, keep: Option<&str>) -> Result<()> {
        let prefix = format!("app/{entry}/");
        let kept = keep.map(|identity| format!("{prefix}{identity}"));
        self.db.execute(
            "DELETE FROM proposals WHERE applied IS NULL AND substr(source,1,length(?1))=?1 AND source IS NOT ?2",
            params![prefix, kept],
        )?;
        Ok(())
    }

    fn granted(&self, entry: &str, identity: &str) -> Result<bool> {
        self.grants()?;
        let saved = self
            .db
            .query_row(
                "SELECT identity FROM app_grants WHERE entry=?",
                [entry],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if saved.as_deref() == Some(identity) {
            return Ok(SCRIPTS);
        }
        if saved.is_some() {
            self.db
                .execute("DELETE FROM app_grants WHERE entry=?", [entry])?;
        }
        self.expire(entry, None)?;
        Ok(false)
    }

    /// Before an approved edit is written: the grant and the code must both be unchanged.
    pub(crate) fn app_allows(&self, source: &str) -> Result<()> {
        let (entry, identity) = source
            .rsplit_once('/')
            .context(crate::t("Invalid proposal format."))?;
        ensure!(
            self.granted(entry, identity)? && self.snapshot(entry)?.identity == identity,
            crate::t("The permission expired or the code changed.")
        );
        Ok(())
    }

    fn source(&self, path: &str) -> Result<Value> {
        ensure!(source_path(path), crate::t("Select a source file."));
        let data = self
            .app_file(path, MAX_SOURCE)?
            .context(crate::t("File not found."))?;
        Ok(json!({"path":path,"text":text_of(&data)?,"version":hash(&data)}))
    }

    fn save_source(&self, path: &str, version: &str, text: &str) -> Result<Value> {
        let _guard = self.lock()?;
        self.write_source(path, version, Some(text))
    }

    // The caller holds the Vault lock. Without text, the file is removed.
    fn write_source(&self, path: &str, version: &str, text: Option<&str>) -> Result<Value> {
        ensure!(
            source_path(path) && text.is_none_or(|text| !text.contains('\0')),
            crate::t("Select a source file.")
        );
        let old = self.app_file(path, MAX_SOURCE)?;
        ensure!(
            rev(old.as_deref()) == version,
            crate::t("The file was changed elsewhere, so it was not saved over.")
        );
        let Some(text) = text else {
            let previous = old.context(crate::t("File not found."))?;
            let target = self.walk(path, false)?;
            // The removed text stays available under the history of this path.
            self.db.execute(
                "INSERT OR IGNORE INTO history VALUES(?,?,?,?)",
                params![id(), path, version, previous],
            )?;
            std::fs::remove_file(target)?;
            return Ok(json!({"path":path,"version":"","text":""}));
        };
        let data = original_style(text, old.as_deref().unwrap_or_default());
        ensure!(data.len() <= MAX_SOURCE, crate::t("File too large."));
        if old.as_deref() != Some(data.as_slice()) {
            let target = self.walk(path, old.is_none())?;
            let parent = target
                .parent()
                .context(crate::t("Destination not found."))?;
            std::fs::create_dir_all(parent)?;
            // The name comes from the name of the target. The caller holds the Vault lock, so
            // a file of this name is what an earlier save left when it ended before the rename.
            let name = target
                .file_name()
                .context(crate::t("Destination not found."))?;
            let partial = format!(".sanukite-{}.tmp", hash(name.as_encoded_bytes()));
            let _ = std::fs::remove_file(parent.join(&partial));
            let mut file = tempfile::Builder::new()
                .prefix(&partial)
                .rand_bytes(0)
                .tempfile_in(parent)?;
            if old.is_some() {
                file.as_file()
                    .set_permissions(target.metadata()?.permissions())?;
            }
            file.write_all(&data)?;
            file.as_file().sync_all()?;
            ensure!(
                self.app_file(path, MAX_SOURCE)? == old,
                crate::t("The file changed before it could be saved.")
            );
            match &old {
                Some(previous) => {
                    // The replaced text stays available under the note history of this path.
                    self.db.execute(
                        "INSERT OR IGNORE INTO history VALUES(?,?,?,?)",
                        params![id(), path, version, previous],
                    )?;
                    file.persist(&target)?;
                }
                None => {
                    file.persist_noclobber(&target)?;
                }
            }
        }
        Ok(json!({"path":path,"version":hash(&data),"text":text_of(&data)?}))
    }

    /// The file a proposal changes: a note, or a source file that may not exist yet.
    pub fn proposal_target(&self, path: &str) -> Result<Value> {
        if !source_path(path) {
            return self.note(path);
        }
        Ok(match self.app_file(path, MAX_SOURCE)? {
            Some(data) => json!({"path":path,"text":text_of(&data)?,"version":hash(&data)}),
            None => json!({"path":path,"text":"","version":""}),
        })
    }

    /// The complete text of a source file, offered for review. An empty version asks for a
    /// new file. Nothing is written before a person approves the proposal.
    pub fn propose_source(
        &self,
        path: &str,
        version: &str,
        after: &str,
        source: &str,
    ) -> Result<Value> {
        ensure!(
            source_path(path) && after.len() <= MAX_SOURCE && !after.contains('\0'),
            crate::t("Invalid proposal format.")
        );
        let current = self.proposal_target(path)?;
        ensure!(
            current["version"] == version,
            crate::t("The original file changed.")
        );
        let before = field(&current, "text")?;
        ensure!(before != after, crate::t("No changes."));
        let id = id();
        self.db.execute(
            "INSERT INTO proposals(id,path,source,version,original,replacement) VALUES(?,?,?,?,?,?)",
            params![id, path, source, version, before, after],
        )?;
        Ok(
            json!({"id":id,"path":path,"source":source,"version":version,"before":before,"after":after}),
        )
    }

    /// Files an assistant returned in one answer, as one proposal each. A file that is already
    /// the same is left out. Either every other file is offered or none is.
    pub fn propose_sources(&self, files: &[(String, String)], source: &str) -> Result<Value> {
        ensure!(
            !files.is_empty() && files.len() <= MAX_FILES,
            crate::t("Check the number of files in the response.")
        );
        let mut rows = vec![];
        for (path, after) in files {
            ensure!(
                source_path(path) && after.len() <= MAX_SOURCE && !after.contains('\0'),
                crate::tr!("Cannot save {0}.", path)
            );
            let current = self.proposal_target(path)?;
            if current["text"] != after.as_str() {
                rows.push(json!({"id":id(),"path":path,"source":source,"version":current["version"],"before":current["text"],"after":after}));
            }
        }
        ensure!(!rows.is_empty(), crate::t("No changes."));
        let tx = writing(&self.db)?;
        for row in &rows {
            tx.execute(
                "INSERT INTO proposals(id,path,source,version,original,replacement) VALUES(?,?,?,?,?,?)",
                params![
                    field(row, "id")?,
                    field(row, "path")?,
                    source,
                    field(row, "version")?,
                    field(row, "before")?,
                    field(row, "after")?
                ],
            )?;
        }
        tx.commit()?;
        Ok(Value::Array(rows))
    }

    // Applies or takes back an approved source proposal. The caller holds the Vault lock and
    // gets the saved file. A proposal that created the file is taken back by removing it.
    pub(crate) fn accept_source(
        &self,
        path: &str,
        version: &str,
        before: &str,
        after: &str,
        applied: Option<&str>,
        undo: bool,
    ) -> Result<Value> {
        let base = applied.unwrap_or(version);
        ensure!(
            rev(self.app_file(path, MAX_SOURCE)?.as_deref()) == base,
            crate::t("The file changed. Review the changes again.")
        );
        let text = match (undo, version.is_empty()) {
            (false, _) => Some(after),
            (true, false) => Some(before),
            (true, true) => None,
        };
        self.write_source(path, base, text)
    }

    fn sources(&self) -> Result<Value> {
        let mut found = vec![];
        for item in WalkDir::new(&self.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        {
            let Ok(item) = item else {
                continue;
            };
            if !item.file_type().is_file() {
                continue;
            }
            let Some(path) = item.path().strip_prefix(&self.root)?.to_str() else {
                continue;
            };
            let path = path.replace(std::path::MAIN_SEPARATOR, "/");
            if source_path(&path) {
                found.push(path);
            }
            ensure!(found.len() <= 5000, crate::t("Too many source files."));
        }
        found.sort_by(|a, b| crate::order::compare(a, b));
        Ok(json!(found))
    }

    fn pending(&self, source: &str) -> Result<i64> {
        Ok(self.db.query_row(
            "SELECT count(*) FROM proposals WHERE applied IS NULL AND source=? AND created>=unixepoch()-86400",
            [source],
            |row| row.get(0),
        )?)
    }

    pub fn app_ops(&self, op: &str, r: &Value) -> Result<Value> {
        let root = field(r, "root")?;
        // Copies what an operation needs so no file or database work runs under the map lock.
        let session = || -> Result<(String, String, String, bool)> {
            let key = field(r, "session")?;
            let map = sessions();
            let found = map
                .get(key)
                .filter(|s| s.root == root)
                .context(crate::t("Reopen the app."))?;
            Ok((
                key.to_owned(),
                found.entry.clone(),
                found.identity.clone(),
                found.granted,
            ))
        };
        let current = |entry: &str, identity: &str| {
            self.snapshot(entry)
                .is_ok_and(|shot| shot.identity == identity)
        };
        let withdraw = |key: &str| {
            if let Some(found) = sessions().get_mut(key) {
                found.granted = false;
                found.notes.clear();
            }
        };
        match op {
            "sourceList" => self.sources(),
            "proposalTarget" => self.proposal_target(field(r, "path")?),
            "sourceRead" => self.source(field(r, "path")?),
            "sourceSave" => {
                self.save_source(field(r, "path")?, field(r, "version")?, field(r, "text")?)
            }
            "appOpen" => {
                let entry = field(r, "path")?;
                let shot = self.snapshot(entry)?;
                let granted = shot.scripts && self.granted(entry, &shot.identity)?;
                let key = id();
                let listing: Vec<_> = shot
                    .files
                    .iter()
                    .map(|(name, asset)| json!({"path":name,"type":asset.kind,"size":asset.bytes.len()}))
                    .collect();
                let reply = json!({
                    "session":key,"entry":entry,"start":shot.start,"identity":shot.identity,
                    "files":listing,"missing":shot.missing,"blocked":shot.blocked,
                    "scripts":shot.scripts,"granted":granted,"canGrant":SCRIPTS,"shim":SHIM
                });
                let mut map = sessions();
                while map.len() >= MAX_SESSIONS {
                    let Some(oldest) = map
                        .iter()
                        .min_by_key(|(_, s)| s.order)
                        .map(|(k, _)| k.clone())
                    else {
                        break;
                    };
                    map.remove(&oldest);
                }
                map.insert(
                    key,
                    Session {
                        root: root.to_owned(),
                        entry: entry.to_owned(),
                        identity: shot.identity,
                        files: shot.files,
                        granted,
                        notes: HashMap::new(),
                        order: ORDER.fetch_add(1, Ordering::Relaxed),
                    },
                );
                Ok(reply)
            }
            "appStatus" => {
                let (key, entry, identity, granted) = session()?;
                let same = current(&entry, &identity);
                if !same {
                    withdraw(&key);
                    self.expire(&entry, None)?;
                }
                Ok(json!({"current":same,"granted":granted && same}))
            }
            "appGrant" => {
                ensure!(SCRIPTS, crate::t("Scripts cannot run here."));
                let (key, entry, identity, _) = session()?;
                ensure!(
                    current(&entry, &identity),
                    crate::t("The app changed. Reopen it to review the code.")
                );
                self.grants()?;
                self.db.execute(
                    "INSERT OR REPLACE INTO app_grants(entry,identity) VALUES(?,?)",
                    params![entry, identity],
                )?;
                if let Some(found) = sessions().get_mut(&key) {
                    found.granted = true;
                }
                Ok(json!({"granted":true}))
            }
            "appRevoke" => {
                let entry = field(r, "path")?;
                self.grants()?;
                self.db
                    .execute("DELETE FROM app_grants WHERE entry=?", [entry])?;
                self.expire(entry, None)?;
                for found in sessions().values_mut() {
                    if found.root == root && found.entry == entry {
                        found.granted = false;
                        found.notes.clear();
                    }
                }
                Ok(Value::Null)
            }
            "appPick" => {
                let (key, _, _, granted) = session()?;
                let path = field(r, "path")?;
                ensure!(granted, crate::t("Allow scripts to run."));
                self.note(path)?;
                let reference = id();
                let mut map = sessions();
                let found = map.get_mut(&key).context(crate::t("Reopen the app."))?;
                ensure!(
                    found.notes.len() < MAX_NOTES,
                    crate::t("Too many notes selected.")
                );
                found.notes.insert(reference.clone(), path.to_owned());
                let name = path.rsplit('/').next().unwrap_or(path);
                Ok(json!({"id":reference,"name":name.strip_suffix(".md").unwrap_or(name)}))
            }
            "appMessage" => {
                let (key, entry, identity, granted) = session()?;
                ensure!(granted, crate::t("Allow scripts to run."));
                if !current(&entry, &identity) {
                    withdraw(&key);
                    self.expire(&entry, None)?;
                    bail!(crate::t("The app changed. Reopen it to review the code."));
                }
                let message = &r["message"];
                let call = field(message, "call")?;
                ensure!(
                    matches!(call, "readNote" | "proposeEdit"),
                    crate::t("Unknown action.")
                );
                let note = sessions()
                    .get(&key)
                    .and_then(|s| s.notes.get(field(message, "id").ok()?).cloned())
                    .context(crate::t("Select the note again."))?;
                match call {
                    "readNote" => {
                        let page = self.note(&note)?;
                        Ok(json!({"reply":{"text":page["text"],"version":page["version"]}}))
                    }
                    "proposeEdit" => {
                        let source = format!("app/{entry}/{identity}");
                        ensure!(
                            self.pending(&source)? < MAX_PENDING,
                            crate::t("Review pending changes before adding more.")
                        );
                        let item = self.propose(
                            &note,
                            field(message, "version")?,
                            field(message, "text")?,
                            &source,
                        )?;
                        Ok(json!({"reply":{"proposalId":item["id"]},"proposal":item}))
                    }
                    _ => unreachable!(),
                }
            }
            _ => bail!(crate::t("Unknown action.")),
        }
    }
}

/// Serves one file of a session snapshot. No Vault or database is opened for a page resource.
pub fn asset(r: &Value) -> Result<Value> {
    use base64::Engine;
    let root = field(r, "root")?;
    let requested = field(r, "path")?;
    let name = percent_encoding::percent_decode_str(requested.trim_start_matches('/'))
        .decode_utf8()
        .ok()
        .context(crate::t("This file is not part of the app."))?;
    let map = sessions();
    let found = map
        .get(field(r, "session")?)
        .filter(|s| s.root == root)
        .context(crate::t("Reopen the app."))?;
    let file = found
        .files
        .get(name.as_ref())
        .context(crate::t("This file is not part of the app."))?;
    // A host that paused a granted app asks for the static policy again.
    let scripts = found.granted && r["static"] != true;
    // A web view without a way to run something before the page gets it as a part of the page.
    let bytes = if scripts && r["shim"] == true && matches!(file.kind.as_str(), "html" | "htm") {
        with_shim(&file.bytes)
    } else {
        file.bytes.clone()
    };
    Ok(json!({
        "type":media(&file.kind),
        "base64":base64::engine::general_purpose::STANDARD.encode(bytes),
        "policy":if scripts { SCRIPT_POLICY } else { STATIC_POLICY },
        "features":FEATURES
    }))
}

/// Puts the object for the notes before the first script of the page. What says that the page is
/// HTML of today stays in front of it.
fn with_shim(page: &[u8]) -> Vec<u8> {
    static FIRST: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(r"(?is)^(\u{FEFF}|\s|<!--.*?-->)*<!doctype[^>]*>").unwrap()
    });
    let at = FIRST.find(page).map_or(0, |found| found.end());
    [
        &page[..at],
        b"<script>",
        SHIM.as_bytes(),
        b"</script>",
        &page[at..],
    ]
    .concat()
}

pub fn close(r: &Value) -> Result<Value> {
    let root = field(r, "root")?;
    let mut map = sessions();
    match r["session"].as_str() {
        Some(key) if map.get(key).is_some_and(|s| s.root == root) => {
            map.remove(key);
        }
        Some(_) => {}
        // Leaving a Vault drops every reference id and snapshot that belongs to it.
        None => map.retain(|_, s| s.root != root),
    }
    Ok(Value::Null)
}
