//! Local review state belongs to one Vault and is separate from credentials.
use super::*;
use crate::vault::hash;
use std::collections::HashMap;

impl Vault {
    pub(super) fn sync_details(&self) -> Result<Value> {
        let tx = self.db.unchecked_transaction()?;
        let mut result = self.status()?;
        let mut total = 0i64;
        let mut items = vec![];
        if result["linked"] == true {
            // Never return a queued note, draft or attachment to a status view.
            let mut q = tx.prepare(
                "WITH draft AS (SELECT path,sum(length(CAST(body AS BLOB))) AS bytes FROM drafts GROUP BY path),
                 paths AS (SELECT path FROM outbox UNION SELECT path FROM conflicts UNION SELECT path FROM draft
                           UNION SELECT path FROM held)
                 SELECT p.path,
                    CASE WHEN h.path IS NOT NULL THEN 'held'
                         WHEN o.path IS NULL AND c.id IS NOT NULL THEN 'download'
                         WHEN o.path IS NOT NULL AND o.body IS NULL THEN 'delete'
                         WHEN s.body IS NULL THEN 'create' ELSE 'update' END,
                    CASE WHEN h.path IS NOT NULL THEN h.bytes
                         WHEN o.path IS NULL THEN COALESCE(length(c.remote),d.bytes,0)
                         ELSE COALESCE(length(o.body),0) END,
                    CASE WHEN h.path IS NOT NULL THEN h.reason
                         WHEN c.id IS NOT NULL THEN 'conflict'
                         WHEN d.path IS NOT NULL THEN 'draft'
                         ELSE 'pending' END AS reason, count(*) OVER()
                 FROM paths p LEFT JOIN outbox o ON p.path=o.path
                    LEFT JOIN conflicts c ON p.path=c.path LEFT JOIN shadow s ON p.path=s.path
                    LEFT JOIN draft d ON d.path=p.path LEFT JOIN held h ON h.path=p.path
                 ORDER BY reason,p.path LIMIT 50",
            )?;
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                total = row.get(4)?;
                let reason: String = row.get(3)?;
                let mut item = json!({"path":row.get::<_,String>(0)?,"operation":row.get::<_,String>(1)?,
                    "bytes":row.get::<_,i64>(2)?,"reason":reason});
                if item["operation"] == "held" {
                    item["note"] = json!(super::held::explain(&reason));
                }
                items.push(item);
            }
        }
        if result["linked"] == true {
            result["outside"] = self.outside()?;
        }
        result["total"] = json!(total);
        result["items"] = json!(items);
        tx.commit()?;
        Ok(result)
    }

    pub(super) fn sync_preview(&self, credentials: &str) -> Result<Value> {
        let _guard = self.sync_lock()?;
        ensure!(
            self.db
                .execute("UPDATE sync_review SET token=NULL,inventory=NULL", [])?
                == 1,
            crate::t("Already approved or disconnected.")
        );
        let mut sizes = HashMap::new();
        let mut encrypted = None;
        if let Some(raw) = credentials.strip_prefix(EXTERNAL) {
            let snapshot = providers::Client::connect(raw)?.snapshot()?;
            self.require_binding(&format!("{EXTERNAL}{}", snapshot.id))?;
            for item in snapshot.entries {
                let size = item.size.context(crate::t(
                    "Cannot get the remote file size. Check the file type.",
                ))?;
                sizes.insert(item.path, size);
            }
        } else if credentials.starts_with(cloud::PREFIX) {
            let client = Official::from_credentials(credentials)?;
            self.require_binding(client.vault_id())?;
            sizes = client.preview_sizes()?;
            encrypted = Some(client);
        } else {
            let client = Client::connect(credentials)?;
            self.require_binding(client.vault_id())?;
            let mut cursor = 0;
            loop {
                let page = client.heads(cursor)?;
                if page.is_empty() {
                    break;
                }
                for head in page {
                    cursor = head.seq;
                    if let Some(size) = head.size {
                        sizes.insert(head.path, size);
                    } else {
                        sizes.remove(&head.path);
                    }
                }
            }
        }
        let remote_bytes = sizes
            .values()
            .try_fold(0u64, |sum, n| sum.checked_add(*n))
            .context(crate::t("Cannot calculate remote storage usage."))?;
        let local = self.local_files(self.listing(false)?)?;
        let files = local.stamps();
        let local_bytes: u64 = local.files.iter().map(|file| file.bytes).sum();
        let mut overlap = 0;
        let mut samples = vec![];
        for (path, _) in &files {
            let matches = if let Some(client) = &encrypted {
                sizes.contains_key(&client.preview_key(path))
            } else {
                sizes.contains_key(*path)
            };
            if matches {
                overlap += 1;
                if samples.len() < 10 {
                    samples.push(path);
                }
            }
        }
        let token = id();
        let inventory = hash(&serde_json::to_vec(&files)?);
        self.db.execute(
            "UPDATE sync_review SET token=?,inventory=?",
            params![token, inventory],
        )?;
        let action = if sizes.is_empty() {
            "create"
        } else if files.is_empty() {
            "open"
        } else {
            "merge"
        };
        Ok(
            json!({"token":token,"localCount":files.len(),"localBytes":local_bytes,
                  "remoteCount":sizes.len(),"remoteBytes":remote_bytes,"overlap":overlap,
                  "samples":samples,"action":action}),
        )
    }

    pub(super) fn approve_sync(&self, token: &str) -> Result<Value> {
        let _guard = self.sync_lock()?;
        let local = self.local_files(self.listing(false)?)?;
        let inventory = hash(&serde_json::to_vec(&local.stamps())?);
        ensure!(
            self.db.execute(
                "DELETE FROM sync_review WHERE token=? AND inventory=?
            AND vault=(SELECT vault FROM sync_meta)",
                params![token, inventory]
            )? == 1,
            crate::t("Files changed. Review sync again.")
        );
        Ok(Value::Null)
    }
}
