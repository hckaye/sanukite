use crate::cloud::{Official, Remote};
use crate::{
    vault::{note_path, original_style, rev, text_of, writing},
    *,
};
use rusqlite::{OptionalExtension, params};
use sanukite_providers as providers;
use sanukite_transport::{Change, Client, Error};
use std::{
    fs::File,
    time::{Duration, Instant},
};
pub(crate) mod compare;
mod held;
mod review;
mod run;
use run::Run;
pub(crate) use run::cancel;
const EXTERNAL: &str = "sanukite-provider-v1:";

type Body = Option<Vec<u8>>;
fn conflict_choices(id: &str, path: &str) -> &'static [&'static str] {
    if id.starts_with(held::HELD) {
        &["both"]
    } else if id.starts_with("copy-") {
        &["both", "remote"]
    } else if note_path(path) {
        &["both", "local", "remote", "manual"]
    } else {
        &["both", "local", "remote"]
    }
}

fn merge(path: &str, base: &Body, local: &Body, remote: &Body) -> Option<Body> {
    if local == remote || local == base {
        return Some(remote.clone());
    }
    if remote == base {
        return Some(local.clone());
    }
    if !note_path(path) {
        return None;
    }
    let decode = |x: &Body| String::from_utf8(x.clone()?).ok();
    let merged = diffy::merge(&decode(base)?, &decode(local)?, &decode(remote)?).ok()?;
    Some(Some(merged.into_bytes()))
}

/// Another sync has the vault. It ends by itself, so a later attempt can work.
#[derive(Debug)]
pub(crate) struct Busy;
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::t("Sync in progress."))
    }
}
impl std::error::Error for Busy {}

impl Vault {
    /// What a person asked for waits for a sync that began by itself.
    pub(crate) fn sync_lock(&self) -> Result<File> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match self.try_sync_lock() {
                Err(error) if error.is::<Busy>() && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                lock => return lock,
            }
        }
    }
    fn try_sync_lock(&self) -> Result<File> {
        let f = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.state.join("sync.lock"))?;
        match f.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => bail!(Busy),
            Err(std::fs::TryLockError::Error(error)) => bail!(error),
            Ok(()) => Ok(f),
        }
    }
    fn require_binding(&self, vault: &str) -> Result<()> {
        ensure!(
            self.db
                .prepare("SELECT 1 FROM sync_meta WHERE vault=?")?
                .exists([vault])?,
            crate::t("The sync location changed. Check the connection.")
        );
        Ok(())
    }
    fn bind(&self, vault: &str, review: bool) -> Result<()> {
        let current = self
            .db
            .query_row("SELECT vault FROM sync_meta", [], |r| r.get::<_, String>(0))
            .optional()?;
        if let Some(current) = current {
            ensure!(
                vault == current,
                crate::t("Disconnect the current sync service first.")
            );
            // Explicit re-pairing also invalidates an old approval or abandoned preview.
            // Refreshing existing credentials without a new setup must not change this gate.
            if review {
                self.db.execute(
                    "INSERT OR REPLACE INTO sync_review(vault) VALUES(?)",
                    [vault],
                )?;
            }
        } else {
            let tx = writing(&self.db)?;
            tx.execute("INSERT INTO sync_meta VALUES(?,0)", [vault])?;
            // A deletion recorded against a different destination has no baseline here.
            tx.execute("DELETE FROM outbox WHERE body IS NULL", [])?;
            if review {
                tx.execute("INSERT INTO sync_review(vault) VALUES(?)", [vault])?;
            }
            tx.commit()?;
        }
        Ok(())
    }
    fn status(&self) -> Result<Value> {
        let (pending, conflicts, drafts, linked, review, deletes, held, missing) = self.db.query_row(
            "SELECT (SELECT count(*) FROM outbox WHERE path NOT IN (SELECT path FROM held)) +
                    (SELECT count(DISTINCT path) FROM drafts WHERE path NOT IN (SELECT path FROM outbox)),
                    (SELECT count(*) FROM conflicts), (SELECT count(DISTINCT path) FROM drafts),
                    EXISTS(SELECT 1 FROM sync_meta), EXISTS(SELECT 1 FROM sync_review),
                    (SELECT count(*) FROM outbox WHERE body IS NULL),
                    (SELECT count(*) FROM held), (SELECT count(*) FROM held WHERE reason='missing')",
            [], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,
                        r.get::<_,bool>(3)?,r.get::<_,bool>(4)?,r.get::<_,i64>(5)?,
                        r.get::<_,i64>(6)?,r.get::<_,i64>(7)?)))?;
        let unnamed = self.unnamed_drafts()?;
        let (pending, drafts) = (pending - unnamed, drafts - unnamed);
        Ok(
            json!({"pending":if linked {pending}else{0},"conflicts":conflicts,
                  "drafts":drafts,"linked":linked,"review":review,"pendingDeletes":if linked { deletes } else { 0 },
                  "held":held,"missing":missing}),
        )
    }
    fn scan_local(&self, run: &Run) -> Result<()> {
        // Absence during a scan isn't a deletion. Only an explicit delete produces a tombstone.
        self.place_received()?;
        let listing = self.listing(false)?;
        self.follow_case_changes(&listing.files)?;
        let local = self.local_files(listing)?;
        self.hold(&local)?;
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS scanned(path TEXT PRIMARY KEY,stamp TEXT)",
        )?;
        let mut stamps = self
            .db
            .prepare("SELECT path,stamp FROM scanned")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
        // Use size and modification time only to skip unmodified scans. Always compare actual bytes
        // for a pending send or incoming write, including when another process changes a file.
        let mut changed = vec![];
        for file in local.files {
            let (path, stamp) = (file.path, file.stamp);
            if stamps.remove(&path).as_deref() != Some(stamp.as_str()) {
                changed.push((path, stamp));
            }
        }
        for chunk in changed.chunks(16) {
            run.check()?;
            let _lock = self.lock()?;
            let tx = writing(&self.db)?;
            for (path, stamp) in chunk {
                let data = match self.bytes(path) {
                    Ok(Some(data)) => data,
                    // It went away after the listing. The next scan decides.
                    Ok(None) => continue,
                    Err(_) => {
                        tx.execute(
                            "INSERT OR REPLACE INTO held VALUES(?,'unreadable',0)",
                            [path],
                        )?;
                        continue;
                    }
                };
                if Self::record_external_change(&tx, path, &data)? {
                    tx.execute(
                        "INSERT OR REPLACE INTO outbox VALUES(?,?,?)",
                        params![path, id(), data],
                    )?;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO scanned VALUES(?,?)",
                    params![path, stamp],
                )?;
            }
            tx.commit()?;
        }
        if !stamps.is_empty() {
            let tx = writing(&self.db)?;
            for path in stamps.keys() {
                tx.execute("DELETE FROM scanned WHERE path=?", [path])?;
            }
            tx.commit()?;
        }
        Ok(())
    }
    fn receive(&self, change: Change) -> Result<()> {
        let _lock = self.lock()?;
        let Change {
            seq,
            path,
            data: remote,
            ..
        } = change;
        let (base_seq, base) = self
            .db
            .query_row("SELECT seq,body FROM shadow WHERE path=?", [&path], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Body>(1)?))
            })
            .optional()?
            .unwrap_or_default();
        if base_seq >= seq {
            self.db.execute("UPDATE sync_meta SET cursor=?", [seq])?;
            return Ok(());
        }
        // One file that cannot be read or created here must not keep the others from arriving.
        let local = match self.bytes(&path) {
            Ok(local) if remote.is_none() || !self.cannot_place(&path, &local)? => local,
            Ok(_) => return self.hold_received(&path, seq, &base, &remote),
            Err(_) => {
                // A folder that went away stops everything.
                std::fs::read_dir(&self.root)?;
                return self.hold_received(&path, seq, &base, &remote);
            }
        };
        let blocked = self.has_unresolved_changes(&path)?;
        let merged = if blocked && remote != local {
            None
        } else {
            merge(&path, &base, &local, &remote)
        };
        if let Some(body) = &merged
            && body != &local
        {
            self.commit(&path, &rev(local.as_deref()), body.as_deref(), false)?;
        }
        let tx = writing(&self.db)?;
        if let Some(body) = merged {
            if body == remote {
                tx.execute("DELETE FROM outbox WHERE path=?", [&path])?;
            } else {
                tx.execute(
                    "INSERT OR REPLACE INTO outbox VALUES(?,?,?)",
                    params![path, id(), body],
                )?;
            }
        } else {
            // Preserve each superseded remote version even if the user is still deciding.
            if let Some(bytes) = &base {
                tx.execute(
                    "INSERT INTO history VALUES(?,?,?,?)",
                    params![id(), path, rev(Some(bytes)), bytes],
                )?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO conflicts VALUES(?,?,?,?)",
                params![id(), path, local, remote],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO shadow VALUES(?,?,?)",
            params![path, seq, remote],
        )?;
        if remote.is_none() {
            // Deleted elsewhere as well. There is nothing left to decide.
            tx.execute(
                "DELETE FROM held WHERE path=? AND reason='missing'",
                [&path],
            )?;
        }
        tx.execute("UPDATE sync_meta SET cursor=?", [seq])?;
        tx.commit()?;
        Ok(())
    }
    fn pending_paths(&self) -> Result<Vec<String>> {
        self.hold_twins()?;
        Ok(self
            .db
            // A deletion can free a name that differs from a new file only in case.
            .prepare(
                "SELECT path FROM outbox WHERE path NOT IN (SELECT path FROM held)
                 ORDER BY body IS NOT NULL,path",
            )?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    // Edits can arrive while an earlier file is uploading. Check eligibility and
    // snapshot the exact revision under the edit lock, then release it before I/O.
    fn pending_change(&self, path: &str, limit: usize) -> Result<Option<(String, Body, i64)>> {
        let _lock = self.lock()?;
        if self.has_unresolved_changes(path)? {
            return Ok(None);
        }
        let change = self
            .db
            .query_row(
                "SELECT id,outbox.body,COALESCE(seq,0) FROM outbox LEFT JOIN shadow USING(path)
             WHERE path=? AND COALESCE(length(outbox.body),0)<=?",
                params![path, limit],
                |r| Ok((r.get(0)?, r.get::<_, Body>(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((_, body, _)) = &change else {
            return Ok(None);
        };
        let unchanged = match self.bytes(path) {
            Ok(current) => &current == body || body.is_none() && !self.spelled(path),
            Err(_) => false,
        };
        Ok(change.filter(|_| unchanged))
    }
    fn ack(&self, path: &str, seq: i64, body: Option<&[u8]>, change: &str) -> Result<()> {
        let tx = writing(&self.db)?;
        tx.execute(
            "INSERT OR REPLACE INTO shadow VALUES(?,?,?)",
            params![path, seq, body],
        )?;
        tx.execute("DELETE FROM outbox WHERE id=?", [change])?;
        tx.commit()?;
        Ok(())
    }
    fn sync(&self, client: impl Remote, run: &Run) -> Result<Value> {
        self.require_binding(client.vault_id())?;
        self.scan_local(run)?;
        let mut received = 0;
        let mut sent = 0;
        for _round in 0..3 {
            loop {
                run.check()?;
                let cursor = self
                    .db
                    .query_row("SELECT cursor FROM sync_meta", [], |r| r.get(0))?;
                let page = client.changes(cursor)?;
                if page.is_empty() {
                    break;
                }
                for change in page {
                    run.check_change(change.data.is_none())?;
                    self.receive(change)?;
                    received += 1;
                }
            }
            let mut stale = false;
            for path in self.pending_paths()? {
                run.check()?;
                let Some((change, body, base)) =
                    self.pending_change(&path, sanukite_transport::MAX_FILE)?
                else {
                    continue;
                };
                run.check_change(body.is_none())?;
                match client.push(&change, &path, base, body.as_deref()) {
                    Ok(seq) => {
                        self.ack(&path, seq, body.as_deref(), &change)?;
                        sent += 1;
                    }
                    Err(e) if matches!(e.downcast_ref::<Error>(), Some(Error::Conflict(_))) => {
                        stale = true;
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            if !stale {
                break;
            }
        }
        let mut status = self.status()?;
        status["sent"] = json!(sent);
        status["received"] = json!(received);
        Ok(status)
    }
    fn provider_sync(&self, credentials: &str, run: &Run) -> Result<Value> {
        use std::collections::BTreeMap;
        let client = providers::Client::connect(credentials)?.with_budget(run.budget.clone());
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS provider_state(vault TEXT PRIMARY KEY, listing TEXT)",
        )?;
        let previous = self
            .db
            .query_row(
                "SELECT listing FROM provider_state WHERE vault=(SELECT vault FROM sync_meta)",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|s| serde_json::from_str::<providers::Snapshot>(&s))
            .transpose()?;
        let mut snapshot = match previous.as_ref() {
            Some(prev) => client.changes(prev)?,
            None => client.snapshot()?,
        };
        let name = format!("{EXTERNAL}{}", snapshot.id);
        self.require_binding(&name)?;
        self.scan_local(run)?;
        let mut remote: BTreeMap<String, providers::Entry> = snapshot
            .entries
            .drain(..)
            .map(|e| (e.path.clone(), e))
            .collect();
        let mut old: BTreeMap<_, _> = previous
            .into_iter()
            .flat_map(|s| s.entries)
            .map(|e| (e.path.clone(), e))
            .collect();
        let mut received = 0;
        let mut sent = 0;
        let mut cursor = self
            .db
            .query_row("SELECT cursor FROM sync_meta", [], |r| r.get::<_, i64>(0))?;
        // Snapshot and change-log providers share the same local version and conflict rules.
        for (path, entry) in &remote {
            run.check()?;
            if old.remove(path).as_ref() == Some(entry) {
                continue;
            }
            let data = Some(client.read(entry)?);
            run.check()?;
            cursor += 1;
            self.receive(Change {
                seq: cursor,
                id: id(),
                path: path.clone(),
                data,
            })?;
            received += 1;
        }
        for (path, _) in old {
            run.check_change(true)?;
            // A disappearing folder can mean lost access. Require confirmation per path.
            let _lock = self.lock()?;
            let local = self.bytes(&path).unwrap_or_default();
            if local.is_some() {
                self.db.execute(
                    "INSERT OR REPLACE INTO conflicts VALUES(?,?,?,NULL)",
                    params![id(), path, local],
                )?;
            }
            self.db.execute(
                "INSERT OR REPLACE INTO shadow VALUES(?,?,NULL)",
                params![path, cursor],
            )?;
            received += 1;
        }
        let persist = |listing: &BTreeMap<String, providers::Entry>| -> Result<()> {
            let state = providers::Snapshot {
                id: snapshot.id.clone(),
                entries: listing.values().cloned().collect(),
                cursor: snapshot.cursor.clone(),
            };
            self.db.execute(
                "INSERT OR REPLACE INTO provider_state VALUES(?,?)",
                params![name, serde_json::to_string(&state)?],
            )?;
            Ok(())
        };
        persist(&remote)?;
        let mut pending = self.pending_paths()?.into_iter().peekable();
        while let Some(path) = pending.next() {
            run.check()?;
            let Some((change, body, _)) =
                self.pending_change(&path, sanukite_transport::MAX_FILE)?
            else {
                continue;
            };
            run.check_change(body.is_none())?;
            if snapshot.id.starts_with("github:") && (body.is_some() || remote.contains_key(&path))
            {
                // Group small notes into one optimistic commit. Bound both RAM and request sizes.
                let mut length = body.as_ref().map_or(0, Vec::len);
                let mut batch = vec![(path, change, body)];
                while batch.len() < 64 && length < 4_000_000 {
                    let Some(next) = pending.peek() else { break };
                    let Some((change, data, _)) = self.pending_change(next, 4_000_000 - length)?
                    else {
                        break;
                    };
                    run.check_change(data.is_none())?;
                    if data.is_none() && !remote.contains_key(next) {
                        break;
                    }
                    length += data.as_ref().map_or(0, Vec::len);
                    batch.push((pending.next().unwrap(), change, data));
                }
                let edits: Vec<_> = batch
                    .iter()
                    .map(|(path, _, data)| providers::Edit {
                        path,
                        base: remote.get(path),
                        data: data.as_deref(),
                    })
                    .collect();
                let updated = client.github_commit(&edits)?;
                remote = updated
                    .entries
                    .into_iter()
                    .map(|e| (e.path.clone(), e))
                    .collect();
                for (path, change, data) in batch {
                    self.ack(&path, cursor, data.as_deref(), &change)?;
                    sent += 1;
                }
                persist(&remote)?;
                continue;
            }
            let result = client.write(&path, remote.get(&path), body.as_deref());
            // Text that another device saved in the same moment gets a file of its own, which
            // the next sync sends to every device.
            for bytes in client.take_displaced() {
                let _lock = self.lock()?;
                self.commit(&held::other_copy(&path, &id()), "", Some(&bytes), true)?;
            }
            let saved = match result {
                Err(providers::Error::Manual) if remote.contains_key(&path) => {
                    let other = client.read(&remote[&path])?;
                    run.check()?;
                    self.db.execute(
                        "INSERT OR REPLACE INTO conflicts VALUES(?,?,?,?)",
                        params![format!("copy-{}", id()), path, body, other],
                    )?;
                    continue;
                }
                result => result?,
            };
            match saved {
                Some(entry) => {
                    remote.insert(path.clone(), entry);
                }
                None => {
                    remote.remove(&path);
                }
            }
            self.ack(&path, cursor, body.as_deref(), &change)?;
            sent += 1;
        }
        persist(&remote)?;
        let mut status = self.status()?;
        status["sent"] = json!(sent);
        status["received"] = json!(received);
        Ok(status)
    }
    fn resolve_conflict(&self, r: &Value) -> Result<Value> {
        let _sync = self.sync_lock()?;
        let _lock = self.lock()?;
        self.settle_conflict(r)?;
        Ok(Value::Null)
    }
    fn settle_conflict(&self, r: &Value) -> Result<()> {
        let entry = field(r, "id")?;
        let (path, local, remote) = self
            .db
            .query_row(
                "SELECT path,local,remote FROM conflicts WHERE id=?",
                [entry],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Body>(1)?,
                        row.get::<_, Body>(2)?,
                    ))
                },
            )
            .optional()?
            .context(crate::t(
                "The versions changed meanwhile. Look at them again.",
            ))?;
        let current = self.bytes(&path)?;
        if current != local {
            let next = if entry.starts_with("copy-") {
                format!("copy-{}", id())
            } else {
                id()
            };
            self.db.execute(
                "UPDATE conflicts SET id=?,local=? WHERE id=?",
                params![next, current, entry],
            )?;
            bail!(crate::t(
                "The file changed while you were editing. Review the changes."
            ));
        }
        ensure!(
            !self
                .db
                .prepare("SELECT 1 FROM drafts WHERE path=?")?
                .exists([&path])?,
            crate::t("Review the draft first.")
        );
        let choice = field(r, "choice")?;
        ensure!(
            conflict_choices(entry, &path).contains(&choice),
            crate::t("This file cannot be overwritten or merged. Choose Keep both.")
        );
        let body = match choice {
            "remote" => remote.clone(),
            "local" => local.clone(),
            "manual" => {
                let original = local.as_deref().or(remote.as_deref()).unwrap_or_default();
                Some(original_style(field(r, "text")?, original))
            }
            "both" => {
                if entry.starts_with(held::HELD) {
                    self.free_name(&path, entry)?;
                }
                if let Some(bytes) = &local
                    && remote.is_some()
                {
                    self.commit(&held::local_copy(&path, entry), "", Some(bytes), true)?;
                }
                remote.clone().or(local.clone())
            }
            _ => bail!(crate::t("Select a resolution.")),
        };
        self.commit(&path, &rev(local.as_deref()), body.as_deref(), false)?;
        let tx = writing(&self.db)?;
        if body != remote {
            if let Some(bytes) = &remote {
                tx.execute(
                    "INSERT INTO history VALUES(?,?,?,?)",
                    params![id(), path, rev(Some(bytes)), bytes],
                )?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO outbox VALUES(?,?,?)",
                params![path, id(), body],
            )?;
        } else {
            tx.execute("DELETE FROM outbox WHERE path=?", [&path])?;
        }
        tx.execute("DELETE FROM conflicts WHERE id=?", [entry])?;
        tx.commit()?;
        Ok(())
    }
    pub fn sync_ops(&self, op: &str, r: &Value) -> Result<Value> {
        // Lazy migration for existing Vaults. The startup/editor path never needs this table.
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS sync_review(vault TEXT PRIMARY KEY, token TEXT, inventory TEXT)")?;
        self.prepare_held()?;
        let review = r["review"] == true;
        match op {
            "syncDetails" => self.sync_details(),
            "deleteMissing" => self.delete_missing(
                r["count"]
                    .as_i64()
                    .context(crate::tr!("Missing field: {0}", "count"))?,
            ),
            "officialHistoryPreview" | "officialHistoryCleanup" => {
                let _sync = self.sync_lock()?;
                let client = Official::from_credentials(field(r, "credentials")?)?;
                self.require_binding(client.vault_id())?;
                ensure!(
                    self.status()?["review"] != true,
                    crate::t("Review the files before syncing.")
                );
                client.cleanup_history(op == "officialHistoryCleanup", r)
            }
            "syncPreview" => self.sync_preview(field(r, "credentials")?),
            "approveSync" => self.approve_sync(field(r, "token")?),
            "watch" => {
                ensure!(
                    self.status()?["review"] != true,
                    crate::t("Review the files before syncing.")
                );
                let client = Client::connect(field(r, "credentials")?)?;
                let cursor = self.db.query_row(
                    "SELECT cursor FROM sync_meta WHERE vault=?",
                    [client.vault_id()],
                    |row| row.get::<_, i64>(0),
                )?;
                let mut watcher = client.watch()?;
                let current = watcher.next_seq()?;
                let seq = if current > cursor {
                    current
                } else {
                    watcher.next_seq()?
                };
                Ok(json!({"seq":seq}))
            }
            "officialConnect" => {
                let (client, credentials) = Official::connect(r)?;
                let _guard = self.sync_lock()?;
                self.bind(client.vault_id(), review)?;
                Ok(json!({"credentials":credentials,"vault":client.vault_id()}))
            }
            "providerPreset" => {
                use std::{io::Read, path::PathBuf};
                let file = match std::env::var_os("SANUKITE_PROVIDER_CONFIG") {
                    Some(explicit) => PathBuf::from(explicit),
                    None => {
                        let bundled = std::env::current_exe()?.with_file_name("providers.json");
                        if !bundled.try_exists()? {
                            return Ok(Value::Null);
                        }
                        bundled
                    }
                };
                ensure!(
                    file.is_absolute(),
                    crate::t("Use an absolute path for sync settings.")
                );
                let path = file.canonicalize()?;
                ensure!(
                    !path.starts_with(&self.root) && path.is_file(),
                    crate::t("Store sync settings outside the vault.")
                );
                let mut bytes = Vec::new();
                File::open(path)?.take(65537).read_to_end(&mut bytes)?;
                ensure!(
                    bytes.len() <= 65536,
                    crate::t("Sync settings file too large.")
                );
                let data = serde_json::from_slice(
                    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
                )?;
                Ok(providers::desktop_preset(&data, field(r, "provider")?)?)
            }
            "oauthBegin" => Ok(providers::begin(&r["settings"])?),
            "oauthComplete" => {
                let credentials = providers::complete(field(r, "pending")?, field(r, "callback")?)?;
                let client = providers::Client::connect(&credentials)?;
                if r["create"] == true {
                    client.create_root()?;
                }
                let snapshot = client.snapshot()?;
                let _guard = self.sync_lock()?;
                self.bind(&format!("{EXTERNAL}{}", snapshot.id), review)?;
                Ok(
                    json!({"vault":snapshot.id,"credentials":format!("{EXTERNAL}{}",client.credentials())}),
                )
            }
            "refresh" => {
                let credentials = field(r, "credentials")?
                    .strip_prefix(EXTERNAL)
                    .context(crate::t("Authorize the sync service first."))?;
                Ok(json!({"credentials":format!("{EXTERNAL}{}",providers::refresh(credentials)?)}))
            }
            "pair" => {
                let _sync = self.sync_lock()?;
                let invite = field(r, "invite")?;
                let parsed = sanukite_transport::Invite::parse(invite)?;
                ensure!(
                    !self
                        .db
                        .prepare("SELECT 1 FROM sync_meta WHERE vault<>?")?
                        .exists([parsed.vault_id()])?,
                    crate::t("Disconnect first.")
                );
                let client = Client::pair_with_pin(
                    invite,
                    field(r, "device")?,
                    r["pin"].as_str().unwrap_or(""),
                )?;
                self.bind(client.vault_id(), review)?;
                Ok(
                    json!({"vault":client.vault_id(),"origin":client.origin(),"credentials":client.credentials()}),
                )
            }
            "disconnect" => {
                let _sync = self.sync_lock()?;
                ensure!(
                    !self.db.prepare("SELECT 1 FROM conflicts")?.exists([])?,
                    crate::t("Resolve conflicts first.")
                );
                self.db.execute_batch("BEGIN IMMEDIATE; DELETE FROM sync_review; DELETE FROM sync_meta; DELETE FROM shadow; DROP TABLE IF EXISTS provider_state; DROP TABLE IF EXISTS scanned; DELETE FROM held; DELETE FROM outbox WHERE body IS NULL; COMMIT;")?;
                Ok(Value::Null)
            }
            "sync" => {
                let run = Run::start(r)?;
                run.check()?;
                let _sync = self.try_sync_lock()?;
                let mut status = self.status()?;
                ensure!(
                    status["linked"] == true,
                    crate::t("No sync service connected.")
                );
                if status["review"] == true
                    || run.background
                        && ["conflicts", "drafts", "pendingDeletes"]
                            .iter()
                            .any(|&key| status[key] != 0)
                {
                    if run.background {
                        status["deferred"] = json!(true);
                    }
                    status["sent"] = json!(0);
                    status["received"] = json!(0);
                    return Ok(status);
                }
                let result = match field(r, "credentials")? {
                    s if s.starts_with(EXTERNAL) => self.provider_sync(&s[EXTERNAL.len()..], &run),
                    s if s.starts_with(cloud::PREFIX) => self.sync(
                        Official::from_credentials(s)?.with_budget(run.budget.clone()),
                        &run,
                    ),
                    s => self.sync(Client::connect(s)?.with_budget(run.budget.clone()), &run),
                };
                // An upload already accepted by the peer must be acknowledged
                // locally before a cancellation is reported.
                run.check()?;
                result
            }
            "status" => self.status(),
            "conflicts" => {
                let mut q = self
                    .db
                    .prepare("SELECT id,path,local,remote FROM conflicts")?;
                let rows = q.query_map([], |row| {
                    let id: String = row.get(0)?;
                    let path: String = row.get(1)?;
                    let display = |b: Body| {
                        b.map(|data| {
                            if note_path(&path)
                                && let Ok(text) = text_of(&data)
                            {
                                return text;
                            }
                            crate::tr!("Attachment ({0} bytes)", data.len())
                        })
                    };
                    let (local, remote): (Body, Body) = (row.get(2)?, row.get(3)?);
                    let compare = note_path(&path)
                        .then(|| compare::compare(&local, &remote))
                        .flatten();
                    Ok(
                        json!({"id":id,"path":path,"choices":conflict_choices(&id,&path),
                              "compare":compare,"local":display(local),"remote":display(remote)}),
                    )
                })?;
                Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
            }
            "resolveConflict" => self.resolve_conflict(r),
            "keepAllConflicts" => self.keep_all(),
            _ => bail!(crate::t("Unsupported sync action.")),
        }
    }
}
