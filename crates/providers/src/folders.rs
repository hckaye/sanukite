use super::*;
use reqwest::blocking::multipart::{Form, Part};
use std::collections::{HashSet, VecDeque};

const GRAPH: &str = "https://graph.microsoft.com/v1.0/me/drive";
const BOX: &str = "https://api.box.com/2.0";
const GOOGLE: &str = "https://www.googleapis.com/drive/v3/files";
const GOOGLE_FOLDER: &str = "application/vnd.google-apps.folder";

fn basic(provider: Provider, value: &Value, path: &str) -> Result<Entry> {
    let key = match provider {
        Provider::Onedrive => "eTag",
        Provider::Google => "version",
        Provider::Box => "etag",
        _ => return Err(Error::Invalid),
    };
    Ok(Entry {
        size: entry_size(value),
        id: text(value, "id")?.into(),
        version: text(value, key)?.into(),
        path: path.into(),
    })
}

fn signed_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| Error::Invalid)?;
    if url.scheme() != "https"
        || url.domain().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::Invalid);
    }
    Ok(url)
}

impl Client {
    /// Call only after the user explicitly selects "create" in their provider's app folder.
    pub fn create_root(&self) -> Result<()> {
        match self.provider() {
            Provider::Dropbox => self.dropbox_create(),
            Provider::Onedrive => {
                let value = self.json(self.http().get(format!("{GRAPH}/special/approot")))?;
                self.create_folder(text(&value, "id")?, self.root())?;
                Ok(())
            }
            _ => Err(Error::Manual),
        }
    }

    fn folder_root(&self) -> Result<(String, String)> {
        let root = segment(self.root())?;
        let (prefix, value) = match self.provider() {
            Provider::Onedrive => {
                let value =
                    self.json(self.http().get(format!("{GRAPH}/special/approot:/{root}")))?;
                if !value["folder"].is_object() || !value["remoteItem"].is_null() {
                    return Err(Error::Invalid);
                }
                let drive = text(&value["parentReference"], "driveId")?;
                (format!("onedrive:{drive}"), value)
            }
            Provider::Google => {
                if self.root() == "root" {
                    return Err(Error::Invalid);
                }
                let value = self.json(
                    self.http()
                        .get(format!("{GOOGLE}/{root}?fields=id,mimeType,trashed")),
                )?;
                if value["mimeType"] != GOOGLE_FOLDER || value["trashed"] != false {
                    return Err(Error::Invalid);
                }
                ("google".into(), value)
            }
            Provider::Box => {
                if self.root() == "0" {
                    return Err(Error::Invalid);
                }
                let value = self.json(
                    self.http()
                        .get(format!("{BOX}/folders/{root}?fields=id,type")),
                )?;
                if value["type"] != "folder" {
                    return Err(Error::Invalid);
                }
                ("box".into(), value)
            }
            _ => return Err(Error::Invalid),
        };
        let id = text(&value, "id")?.to_owned();
        Ok((format!("{prefix}:{id}"), id))
    }

    fn folder_page(&self, id: &str, cursor: Option<&str>) -> Result<(Vec<Value>, Option<String>)> {
        let safe = segment(id)?;
        let (request, files, marker) = match self.provider() {
            Provider::Onedrive => {
                let req = if let Some(next) = cursor {
                    let url = signed_url(next)?;
                    if url.origin().ascii_serialization() != "https://graph.microsoft.com" {
                        return Err(Error::Invalid);
                    }
                    self.http().get(url)
                } else {
                    self.http().get(format!(
                        "{GRAPH}/items/{safe}/children?$select=id,name,eTag,folder,file,remoteItem,size"
                    ))
                };
                (req, "value", "@odata.nextLink")
            }
            Provider::Box => {
                let mut req = self.http().get(format!(
                    "{BOX}/folders/{safe}/items?fields=id,type,name,etag,size&usemarker=true&limit=1000"
                ));
                if let Some(next) = cursor {
                    req = req.query(&[("marker", next)]);
                }
                (req, "entries", "next_marker")
            }
            Provider::Google => {
                if !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                {
                    return Err(Error::Invalid);
                }
                let mut req = self.http().get(GOOGLE).query(&[
                    ("q", format!("'{id}' in parents and trashed=false")),
                    (
                        "fields",
                        "nextPageToken,incompleteSearch,files(id,name,version,mimeType,size)"
                            .into(),
                    ),
                    ("pageSize", "1000".into()),
                ]);
                if let Some(next) = cursor {
                    req = req.query(&[("pageToken", next)]);
                }
                (req, "files", "nextPageToken")
            }
            _ => return Err(Error::Invalid),
        };
        let mut value = self.json(request)?;
        if value["incompleteSearch"] == true {
            return Err(Error::Incomplete);
        }
        let entries = value[files].as_array_mut().ok_or(Error::Incomplete)?;
        let entries = std::mem::take(entries);
        let next = if value[marker].is_null() {
            None
        } else {
            Some(text(&value, marker)?.into())
        };
        Ok((entries, next))
    }

    pub(super) fn folder_list(&self) -> Result<Listing> {
        let (id, root) = self.folder_root()?;
        let mut listing = Listing {
            id,
            ..Default::default()
        };
        let mut pending = VecDeque::from([(String::new(), root)]);
        let mut visited = HashSet::new();
        while let Some((parent, id)) = pending.pop_front() {
            if !visited.insert(id.clone())
                || visited.len() > 100000
                || listing.files.contains_key(&parent)
                || listing.folders.insert(parent.clone(), id.clone()).is_some()
            {
                return Err(Error::Conflict);
            }
            let mut cursor = None;
            let mut seen = HashSet::new();
            loop {
                let (entries, next) = self.folder_page(&id, cursor.as_deref())?;
                for value in entries {
                    let name = text(&value, "name")?;
                    if name.starts_with('.') {
                        continue;
                    }
                    if !safe_component(name) {
                        return Err(Error::Manual);
                    }
                    let path = if parent.is_empty() {
                        name.into()
                    } else {
                        format!("{parent}/{name}")
                    };
                    let folder = match self.provider() {
                        Provider::Box => match text(&value, "type")? {
                            "folder" => true,
                            "file" => false,
                            _ => continue,
                        },
                        Provider::Onedrive => {
                            if !value["remoteItem"].is_null()
                                || (value["folder"].is_null() && value["file"].is_null())
                            {
                                continue;
                            }
                            value["folder"].is_object()
                        }
                        Provider::Google => {
                            let mime = text(&value, "mimeType")?;
                            if mime.starts_with("application/vnd.google-apps.")
                                && mime != GOOGLE_FOLDER
                            {
                                continue;
                            }
                            mime == GOOGLE_FOLDER
                        }
                        _ => return Err(Error::Invalid),
                    };
                    if folder {
                        pending.push_back((path, text(&value, "id")?.to_owned()));
                    } else if allowed(&path) {
                        listing.add(basic(self.provider(), &value, &path)?)?;
                    }
                }
                let Some(next) = next else { break };
                if !seen.insert(next.clone()) || seen.len() > 10000 {
                    return Err(Error::Incomplete);
                }
                cursor = Some(next);
            }
        }
        Ok(listing)
    }

    fn version_check(&self, file: &Entry) -> Result<()> {
        let id = segment(&file.id)?;
        let url = match self.provider() {
            Provider::Onedrive => format!("{GRAPH}/items/{id}?$select=id,eTag"),
            Provider::Google => format!("{GOOGLE}/{id}?fields=id,version"),
            Provider::Box => format!("{BOX}/files/{id}?fields=id,etag"),
            _ => return Err(Error::Invalid),
        };
        let value = self.json(self.http().get(url))?;
        if &basic(self.provider(), &value, &file.path)? != file {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub(super) fn folder_read(&self, file: &Entry) -> Result<Vec<u8>> {
        let id = segment(&file.id)?;
        let url = match self.provider() {
            Provider::Onedrive => format!("{GRAPH}/items/{id}/content"),
            Provider::Google => format!("{GOOGLE}/{id}?alt=media"),
            Provider::Box => format!("{BOX}/files/{id}/content"),
            _ => return Err(Error::Invalid),
        };
        self.version_check(file)?;
        let mut response = self.send(self.http().get(url))?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let location = response
                .headers
                .get("location")
                .and_then(|h| h.to_str().ok())
                .ok_or(Error::Incomplete)?;
            // A signed URL is already authorized. Never forward the OAuth header.
            response = self.net.send(self.http().get(signed_url(location)?))?;
        }
        if response.status == 202 {
            return Err(Error::Retry(5));
        }
        let bytes = response.checked()?.bytes;
        self.version_check(file)?;
        Ok(bytes)
    }

    fn create_folder(&self, parent: &str, name: &str) -> Result<String> {
        let value=match self.provider(){
            Provider::Onedrive=>self.json(self.http().post(format!("{GRAPH}/items/{}/children",segment(parent)?))
                .json(&json!({"name":name,"folder":{},"@microsoft.graph.conflictBehavior":"fail"})))?,
            Provider::Google=>self.json(self.http().post(GOOGLE)
                .json(&json!({"name":name,"mimeType":GOOGLE_FOLDER,"parents":[parent]})))?,
            Provider::Box=>self.json(self.http().post(format!("{BOX}/folders"))
                .json(&json!({"name":name,"parent":{"id":parent}})))?,
            _=>return Err(Error::Invalid)
        };
        Ok(text(&value, "id")?.into())
    }
    fn ensure_parent(&self, path: &str) -> Result<String> {
        let mut parent = self
            .listing
            .borrow()
            .folders
            .get("")
            .cloned()
            .ok_or(Error::Incomplete)?;
        let mut key = String::new();
        let Some((dir, _)) = path.rsplit_once('/') else {
            return Ok(parent);
        };
        for part in dir.split('/') {
            if !key.is_empty() {
                key.push('/');
            }
            key.push_str(part);
            let existing = self.listing.borrow().folders.get(&key).cloned();
            parent = match existing {
                Some(id) => id,
                None => {
                    let id = self.create_folder(&parent, part)?;
                    self.listing
                        .borrow_mut()
                        .folders
                        .insert(key.clone(), id.clone());
                    id
                }
            };
        }
        Ok(parent)
    }

    pub(super) fn folder_write(
        &self,
        path: &str,
        base: Option<&Entry>,
        data: Option<&[u8]>,
    ) -> Result<Option<Entry>> {
        if self.provider() == Provider::Google && base.is_some() {
            return Err(Error::Manual);
        }
        let Some(bytes) = data else {
            let base = base.ok_or(Error::Invalid)?;
            let id = segment(&base.id)?;
            let url = match self.provider() {
                Provider::Onedrive => format!("{GRAPH}/items/{id}"),
                Provider::Box => format!("{BOX}/files/{id}"),
                _ => return Err(Error::Manual),
            };
            self.send(self.http().delete(url).header("If-Match", &base.version))?
                .checked()?;
            return Ok(None);
        };
        let parent = self.ensure_parent(path)?;
        let name = path.rsplit('/').next().ok_or(Error::Invalid)?;
        let response = match self.provider() {
            Provider::Onedrive => self.onedrive_upload(&parent, name, base, bytes)?,
            Provider::Box => self.box_upload(&parent, name, base, bytes)?,
            Provider::Google => self.google_create(&parent, name, bytes)?,
            _ => return Err(Error::Invalid),
        };
        Ok(Some(basic(self.provider(), &response, path)?))
    }

    fn onedrive_upload(
        &self,
        parent: &str,
        name: &str,
        base: Option<&Entry>,
        bytes: &[u8],
    ) -> Result<Value> {
        let resource = if let Some(old) = base {
            format!("{GRAPH}/items/{}", segment(&old.id)?)
        } else {
            format!("{GRAPH}/items/{}:/{}:", segment(parent)?, segment(name)?)
        };
        if bytes.is_empty() {
            if base.is_some() {
                return Err(Error::Manual);
            }
            return self.json(
                self.http()
                    .put(format!(
                        "{resource}/content?@microsoft.graph.conflictBehavior=fail"
                    ))
                    .body(Vec::<u8>::new()),
            );
        }
        let mut req = self
            .http()
            .post(format!("{resource}/createUploadSession"))
            .json(&json!({"item":{"@microsoft.graph.conflictBehavior":"fail","name":name}}));
        if let Some(old) = base {
            req = req.header("If-Match", &old.version);
        }
        let session = self.json(req)?;
        let url = signed_url(text(&session, "uploadUrl")?)?;
        let size = bytes.len();
        let response = self.net.send(
            self.http()
                .put(url)
                .header("Content-Range", format!("bytes 0-{}/{size}", size - 1))
                .body(bytes.to_vec()),
        )?;
        if response.status == 202 {
            return Err(Error::Incomplete);
        }
        response.json()
    }

    fn box_upload(
        &self,
        parent: &str,
        name: &str,
        base: Option<&Entry>,
        bytes: &[u8],
    ) -> Result<Value> {
        let api = "https://upload.box.com/api/2.0/files";
        let (req, attributes) = match base {
            Some(old) => (
                self.http()
                    .post(format!("{api}/{}/content", segment(&old.id)?))
                    .header("If-Match", &old.version),
                json!({"name":name}),
            ),
            None => (
                self.http().post(format!("{api}/content")),
                json!({"name":name,"parent":{"id":parent}}),
            ),
        };
        let form = Form::new().text("attributes", attributes.to_string()).part(
            "file",
            Part::bytes(bytes.to_vec()).file_name(name.to_string()),
        );
        let value = self.json(req.multipart(form))?;
        items(&value, "entries")?
            .first()
            .cloned()
            .ok_or(Error::Incomplete)
    }

    fn google_create(&self, parent: &str, name: &str, bytes: &[u8]) -> Result<Value> {
        let mime = if sanukite_transport::note_path(name) {
            "text/markdown"
        } else {
            "application/octet-stream"
        };
        let session=self.send(self.http().post("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id,version")
            .header("X-Upload-Content-Type",mime).header("X-Upload-Content-Length",bytes.len())
            .json(&json!({"name":name,"parents":[parent],"mimeType":mime})))?.checked()?;
        let location = session
            .headers
            .get("location")
            .and_then(|h| h.to_str().ok())
            .ok_or(Error::Incomplete)?;
        let url = signed_url(location)?;
        if url.origin().ascii_serialization() != "https://www.googleapis.com" {
            return Err(Error::Invalid);
        }
        self.json(
            self.http()
                .put(url)
                .header("Content-Type", mime)
                .body(bytes.to_vec()),
        )
    }
}
