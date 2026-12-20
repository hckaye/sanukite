use super::*;
use std::fmt::Write;

const API: &str = "https://api.dropboxapi.com/2/files";
const CONTENT: &str = "https://content.dropboxapi.com/2/files";

/// Dropbox-API-Arg is an HTTP header. Encode non-ASCII (including surrogate pairs).
fn arg(value: Value) -> String {
    let mut out = String::new();
    for unit in value.to_string().encode_utf16() {
        if (32..=126).contains(&unit) {
            out.push(unit as u8 as char);
        } else {
            write!(&mut out, "\\u{unit:04x}").expect("writing to String");
        }
    }
    out
}

fn entry(path: &str, meta: &Value) -> Result<Entry> {
    Ok(Entry {
        size: entry_size(meta),
        path: path.into(),
        id: text(meta, "id")?.into(),
        version: text(meta, "rev")?.into(),
    })
}

impl Client {
    fn dropbox(&self, endpoint: &str, params: Value) -> Result<Value> {
        self.json(self.http().post(format!("{API}/{endpoint}")).json(&params))
    }
    pub(crate) fn dropbox_create(&self) -> Result<()> {
        self.dropbox(
            "create_folder_v2",
            json!({"path":format!("/{}",self.root()),"autorename":false}),
        )?;
        Ok(())
    }

    pub(crate) fn dropbox_list(&self, previous: Option<&Snapshot>) -> Result<Listing> {
        let root = format!("/{}", self.root());
        let metadata = self.dropbox("get_metadata", json!({"path":root}))?;
        if metadata[".tag"] != "folder" {
            return Err(Error::Invalid);
        }
        let root_id = text(&metadata, "id")?;
        let prefix = format!("{}/", text(&metadata, "path_display")?);
        let mut listing = Listing {
            id: format!("dropbox:{root_id}"),
            ..Default::default()
        };
        if let Some(snapshot) = previous {
            if snapshot.id != listing.id {
                return Err(Error::Conflict);
            }
            for file in &snapshot.entries {
                listing.add(file.clone())?;
            }
            listing.cursor = snapshot.cursor.clone();
        }
        for _ in 0..10000 {
            let page = if let Some(cursor) = &listing.cursor {
                self.dropbox("list_folder/continue", json!({"cursor":cursor}))?
            } else {
                self.dropbox("list_folder",json!({"path":root_id,"recursive":true,"include_deleted":false,"include_non_downloadable_files":false}))?
            };
            for item in items(&page, "entries")? {
                let full = text(item, "path_display")?;
                let path = full.strip_prefix(&prefix).ok_or(Error::Conflict)?;
                if !path.split('/').all(safe_component) {
                    continue;
                }
                match text(item, ".tag")? {
                    "file" if allowed(path) => {
                        let current = entry(path, item)?;
                        listing
                            .files
                            .retain(|key, old| key != path && old.id != current.id);
                        listing.add(current)?;
                    }
                    "deleted" => {
                        let edge = format!("{path}/");
                        listing
                            .files
                            .retain(|key, _| key != path && !key.starts_with(&edge));
                    }
                    "file" | "folder" => (),
                    _ => return Err(Error::Incomplete),
                }
            }
            let cursor = text(&page, "cursor")?.to_owned();
            let more = page["has_more"].as_bool().ok_or(Error::Incomplete)?;
            if more && listing.cursor.as_ref() == Some(&cursor) {
                return Err(Error::Incomplete);
            }
            listing.cursor = Some(cursor);
            if !more {
                return Ok(listing);
            }
        }
        Err(Error::Incomplete)
    }
    pub(crate) fn dropbox_read(&self, entry: &Entry) -> Result<Vec<u8>> {
        let response = self
            .send(self.http().post(format!("{CONTENT}/download")).header(
                "Dropbox-API-Arg",
                arg(json!({"path":format!("rev:{}",entry.version)})),
            ))?
            .checked()?;
        let header = response
            .headers
            .get("dropbox-api-result")
            .ok_or(Error::Incomplete)?;
        let result: Value =
            serde_json::from_slice(header.as_bytes()).map_err(|_| Error::Incomplete)?;
        if result["id"] != entry.id || result["rev"] != entry.version {
            return Err(Error::Conflict);
        }
        Ok(response.bytes)
    }
    pub(crate) fn dropbox_write(
        &self,
        path: &str,
        base: Option<&Entry>,
        data: Option<&[u8]>,
    ) -> Result<Option<Entry>> {
        let root = self.dropbox("get_metadata", json!({"path":format!("/{}",self.root())}))?;
        if format!("dropbox:{}", text(&root, "id")?) != self.listing.borrow().id {
            return Err(Error::Conflict);
        }
        let target = format!("/{}/{path}", self.root());
        if let Some(bytes) = data {
            let mode = base
                .map(|old| json!({".tag":"update","update":old.version}))
                .unwrap_or(json!("add"));
            let params = json!({"path":target,"mode":mode,"autorename":false,"strict_conflict":true,"mute":true});
            let metadata = self.json(
                self.http()
                    .post(format!("{CONTENT}/upload"))
                    .header("Content-Type", "application/octet-stream")
                    .header("Dropbox-API-Arg", arg(params))
                    .body(bytes.to_vec()),
            )?;
            Ok(Some(entry(path, &metadata)?))
        } else {
            let prior = base.ok_or(Error::Invalid)?;
            self.dropbox(
                "delete_v2",
                json!({"path":prior.id,"parent_rev":prior.version}),
            )?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_header_round_trip() {
        let value = json!({"path":"/仕事/速度✈️ 🚀.md"});
        let hdr = arg(value.clone());
        assert!(hdr.is_ascii());
        assert_eq!(serde_json::from_str::<Value>(&hdr).unwrap(), value);
    }
}
