//! Changing files that are already in Google Drive.
//!
//! Drive API v3 has no conditional update. Version 2 still gives every file an ETag, and an
//! upload with a stale one in If-Match is refused with 412. Google does not document that
//! refusal, so nothing here relies on it alone: the version is compared right before the
//! change, and the revisions of the file are read after it. Text that another device saved
//! in between is taken out of the revisions and handed to the caller.
use super::*;

const FILES: &str = "https://www.googleapis.com/drive/v3/files";
const V2: &str = "https://www.googleapis.com/drive/v2/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v2/files";
/// The largest upload that Drive takes in one request.
const SIMPLE: usize = 5 * 1024 * 1024;

struct Head {
    etag: String,
    revision: String,
    mime: String,
}

/// 403 stands for a missing permission, but also for a full Drive and for too many requests.
fn checked(response: Response) -> Result<Response> {
    match response.status {
        // The file went away, or it left the folder that was shared with the app.
        404 => Err(Error::Conflict),
        403 => {
            let reply: Value = serde_json::from_slice(&response.bytes).unwrap_or_default();
            Err(match reply["error"]["errors"][0]["reason"].as_str() {
                Some("rateLimitExceeded" | "userRateLimitExceeded") => Error::Retry(60),
                Some("insufficientFilePermissions" | "appNotAuthorizedToFile") => Error::Manual,
                _ => Error::Http(403),
            })
        }
        _ => response.checked(),
    }
}

impl Client {
    fn google(&self, request: RequestBuilder) -> Result<Value> {
        serde_json::from_slice(&checked(self.send(request)?)?.bytes).map_err(|_| Error::Incomplete)
    }

    /// The state to change. The ETag is read first and the version of the listing is
    /// compared after it, so an ETag that belongs to a newer version is never used.
    fn google_head(&self, id: &str, base: &Entry) -> Result<Head> {
        let value = self.google(
            self.http()
                .get(format!("{V2}/{id}?fields=etag,headRevisionId,mimeType")),
        )?;
        let now = self.google(
            self.http()
                .get(format!("{FILES}/{id}?fields=version,trashed")),
        )?;
        if text(&now, "version")? != base.version || now["trashed"] != false {
            return Err(Error::Conflict);
        }
        Ok(Head {
            etag: text(&value, "etag")?.into(),
            revision: text(&value, "headRevisionId")?.into(),
            mime: text(&value, "mimeType")?.into(),
        })
    }

    pub(super) fn google_update(&self, base: &Entry, bytes: &[u8]) -> Result<Entry> {
        let id = segment(&base.id)?;
        let head = self.google_head(&id, base)?;
        let fields = "newRevision=true&fields=version,headRevisionId";
        let request = if bytes.len() <= SIMPLE {
            self.http()
                .put(format!("{UPLOAD}/{id}?uploadType=media&{fields}"))
        } else {
            let session = checked(
                self.send(
                    self.http()
                        .put(format!("{UPLOAD}/{id}?uploadType=resumable&{fields}"))
                        .header("If-Match", &head.etag)
                        .header("X-Upload-Content-Type", &head.mime)
                        .header("X-Upload-Content-Length", bytes.len()),
                )?,
            )?;
            self.http().put(google_session(&session)?)
        };
        let saved = self.google(
            request
                .header("If-Match", &head.etag)
                .header("Content-Type", &head.mime)
                .body(bytes.to_vec()),
        )?;
        let revision = text(&saved, "headRevisionId")?;
        self.google_displaced(&id, &head.revision, revision)?;
        // Another device may already have saved again. Then its version must not be taken for
        // the one written here: without a version the next sync reads the file.
        let version = self
            .google(
                self.http()
                    .get(format!("{FILES}/{id}?fields=version,headRevisionId")),
            )
            .ok()
            .filter(|now| now["headRevisionId"] == revision)
            .and_then(|now| Some(now["version"].as_str()?.to_owned()))
            .unwrap_or_default();
        Ok(Entry {
            version,
            size: Some(bytes.len() as u64),
            ..base.clone()
        })
    }

    /// Keep what was saved between the version that this change replaces and the change itself.
    fn google_displaced(&self, id: &str, before: &str, after: &str) -> Result<()> {
        let mut found = vec![];
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let mut request = self.http().get(format!("{FILES}/{id}/revisions")).query(&[
                ("fields", "nextPageToken,revisions(id)"),
                ("pageSize", "1000"),
            ]);
            if let Some(next) = &cursor {
                request = request.query(&[("pageToken", next)]);
            }
            let page = self.google(request)?;
            for revision in items(&page, "revisions")? {
                found.push(text(revision, "id")?.to_owned());
            }
            cursor = page["nextPageToken"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        // The revisions are listed from the oldest to the latest.
        let position = |id: &str| found.iter().position(|r| r == id);
        let (Some(first), Some(last)) = (position(before), position(after)) else {
            return Ok(());
        };
        for revision in found.iter().take(last).skip(first + 1) {
            let url = format!("{FILES}/{id}/revisions/{}", segment(revision)?);
            // Drive removes older revisions after a while, and only offers the content of
            // those it was told to keep.
            self.google(self.http().patch(&url).json(&json!({"keepForever":true})))?;
            let content = checked(self.send(self.http().get(format!("{url}?alt=media")))?)?.bytes;
            self.displaced.borrow_mut().push(content);
        }
        Ok(())
    }

    /// Move the file to the trash, where the person can restore it for 30 days.
    pub(super) fn google_trash(&self, base: &Entry) -> Result<()> {
        let id = segment(&base.id)?;
        let head = self.google_head(&id, base)?;
        self.google(
            self.http()
                .post(format!("{V2}/{id}/trash?fields=id"))
                .header("If-Match", &head.etag)
                .body(""),
        )?;
        let now = self.google(
            self.http()
                .get(format!("{FILES}/{id}?fields=headRevisionId")),
        )?;
        if now["headRevisionId"] != head.revision {
            // Someone saved the file in between. Bring it back and let the person decide.
            self.google(
                self.http()
                    .patch(format!("{FILES}/{id}?fields=id"))
                    .json(&json!({"trashed":false})),
            )?;
            return Err(Error::Conflict);
        }
        Ok(())
    }
}

/// An upload session of Drive itself. Its address is already authorized.
pub(super) fn google_session(response: &Response) -> Result<Url> {
    let location = response
        .headers
        .get("location")
        .and_then(|h| h.to_str().ok())
        .ok_or(Error::Incomplete)?;
    let url = Url::parse(location).map_err(|_| Error::Invalid)?;
    if url.origin().ascii_serialization() != "https://www.googleapis.com" {
        return Err(Error::Invalid);
    }
    Ok(url)
}
