use crate::{markdown::key, *};
use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sanukite_transport::MAX_FILE;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use walkdir::WalkDir;
pub(crate) mod erase;
mod export;
mod folders;
pub(crate) mod naming;
mod place;
mod relink;
mod removed;
mod shortcuts;
mod typing;
use relink::Relink;

pub struct Vault {
    pub root: PathBuf,
    pub state: PathBuf,
    pub db: Connection,
    /// Paths that this vault had on this device before, the latest first.
    pub from: Vec<String>,
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn rev(bytes: Option<&[u8]>) -> String {
    bytes.map(hash).unwrap_or_default()
}
pub use sanukite_transport::note_path;
use sanukite_transport::{allowed, safe_component};
/// A note stays a note, and an attachment keeps what kind of file it is.
pub(crate) fn same_kind(path: &str, to: &str) -> Result<()> {
    if note_path(path) || note_path(to) {
        ensure!(
            note_path(path) && note_path(to),
            crate::t("Select a Markdown file.")
        );
        return Ok(());
    }
    ensure!(
        allowed(path) && allowed(to) && extension(path) == extension(to),
        crate::t("Select an attachment.")
    );
    Ok(())
}
fn check_entry(m: &fs::Metadata) -> Result<()> {
    ensure!(!m.is_symlink(), crate::t("Cannot open symbolic links."));
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            m.file_attributes() & 0x400 == 0,
            crate::t("Cannot open reparse points.")
        );
    }
    ensure!(
        m.is_file() || m.is_dir(),
        crate::t("A regular file is required.")
    );
    Ok(())
}
/// A file that an existing Vault may contain. A name outside safe_component opens here, but
/// the other systems may not be able to store it. New names always follow safe_component.
fn local_component(name: &str) -> bool {
    safe_component(name)
        || cfg!(not(windows))
            && !name.is_empty()
            && !name.starts_with('.')
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
}
/// Whether every supported system can store a file under this path.
pub(crate) fn portable(path: &str) -> bool {
    path.split('/').all(safe_component)
}
pub(crate) struct Found {
    pub path: String,
    pub stamp: String,
    pub bytes: u64,
}
#[derive(Default)]
pub(crate) struct Listing {
    pub files: Vec<Found>,
    /// Entries that could not be examined or opened under their name.
    pub unreadable: Vec<String>,
}
pub fn text_of(bytes: &[u8]) -> Result<String> {
    let s = std::str::from_utf8(bytes)
        .map_err(|_| anyhow::anyhow!(crate::t("This file is not UTF-8 text.")))?
        .trim_start_matches('\u{feff}');
    ensure!(!s.contains('\0'), crate::t("Binary data."));
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}
pub(crate) fn original_style(text: &str, old: &[u8]) -> Vec<u8> {
    let mut output = String::new();
    if old.starts_with(&[0xef, 0xbb, 0xbf]) {
        output.push('\u{feff}');
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    // Preserve even mixed line endings by ordinal, falling back to the first for added lines.
    let mut endings = old.iter().enumerate().filter_map(|(i, b)| match b {
        b'\r' if old.get(i + 1) == Some(&b'\n') => Some("\r\n"),
        b'\r' => Some("\r"),
        b'\n' if i == 0 || old[i - 1] != b'\r' => Some("\n"),
        _ => None,
    });
    let first = endings.clone().next().unwrap_or("\n");
    for line in normalized.split_inclusive('\n') {
        if let Some(part) = line.strip_suffix('\n') {
            output.push_str(part);
            output.push_str(endings.next().unwrap_or(first));
        } else {
            output.push_str(line);
        }
    }
    output.into_bytes()
}
// Formats a native image decoder may render inline. Other attachments open in the OS viewer.
pub const IMAGE_TYPES: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif", "svg",
];
fn attachable(path: &str) -> Result<()> {
    ensure!(allowed(path), crate::t("This file type can’t be attached."));
    Ok(())
}
fn extension(path: &str) -> String {
    path.rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}
// The extension is user-controlled. Hand a decoder only bytes that start like that format.
fn image_content(kind: &str, bytes: &[u8]) -> bool {
    match kind {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        "bmp" => bytes.starts_with(b"BM"),
        "heic" | "avif" => bytes.get(4..8) == Some(b"ftyp"),
        "svg" => text_of(bytes).is_ok_and(|text| text.contains("<svg")),
        _ => false,
    }
}
/// The name under which a save writes the new content before it renames the file. It comes
/// from the id of the change, so the next start finds what an interrupted save left.
fn partial(change: &str) -> String {
    format!(".sanukite-{change}.tmp")
}
pub fn state_home() -> Result<PathBuf> {
    Ok(ProjectDirs::from("org", "Sanukite", "Sanukite")
        .context(crate::t("App storage unavailable."))?
        .data_local_dir()
        .to_owned())
}
/// Opens a database, and brings it to the version first. `prepare` gets the version that it
/// finds, zero for a new file.
pub(crate) fn db(
    path: &Path,
    version: i32,
    prepare: impl Fn(&Connection, i32) -> rusqlite::Result<()>,
) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let current = |db: &Connection| db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0));
    if current(&db)? < version {
        // Turning on the write-ahead log reports a busy database at once, without the wait
        // set above, when another connection opens the same new file. On a slow disk, the wait
        // also ends too early for connections that all prepare the file one after another.
        // One connection at a time does so here, and the others find it prepared.
        let gate = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))?;
        gate.lock()?;
        let found = current(&db)?;
        if found < version {
            if found == 0 {
                db.execute_batch("PRAGMA journal_mode=WAL;")?;
            }
            let tx = writing(&db)?;
            prepare(&tx, found)?;
            tx.pragma_update(None, "user_version", version)?;
            tx.commit()?;
        }
    }
    Ok(db)
}
/// A transaction that writes. It takes the write lock when it begins and waits there for
/// another writer. One that began by reading is refused at its first write, without a
/// wait, when another connection has written in between.
pub fn writing(db: &Connection) -> rusqlite::Result<Transaction<'_>> {
    Transaction::new_unchecked(db, TransactionBehavior::Immediate)
}
/// The photo of a phone has up to about 15 MiB. A larger file opens in the viewer of the OS.
const MAX_PICTURE: usize = 24 * 1024 * 1024;

impl Vault {
    pub fn open(r: &Value) -> Result<Self> {
        let path = Path::new(field(r, "root")?);
        ensure!(
            path.is_absolute() && path.is_dir(),
            crate::t("Vault not found.")
        );
        let root = path.canonicalize()?;
        let home = match r.get("stateDir").and_then(Value::as_str) {
            Some(p) => PathBuf::from(p),
            None => state_home()?,
        };
        ensure!(
            home.is_absolute(),
            crate::t("App storage requires an absolute path.")
        );
        fs::create_dir_all(&home)?;
        let home = home.canonicalize()?;
        ensure!(
            !home.starts_with(&root),
            crate::t("A vault cannot contain app storage.")
        );
        let (state, from) = place::locate(&home, &root, field(r, "root")?)?;
        fs::create_dir_all(&state)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&state, fs::Permissions::from_mode(0o700))?;
        }
        let db = db(&state.join("state.sqlite"), 5, Self::upgrade_state)?;
        let v = Self {
            root,
            state,
            db,
            from,
        };
        if v.db.prepare("SELECT 1 FROM staged")?.exists([])? {
            let _lock = v.lock()?;
            v.recover()?;
        }
        if v.db
            .prepare("SELECT 1 FROM deletions WHERE ready=0")?
            .exists([])?
        {
            let _lock = v.lock()?;
            v.finish_deletions()?;
        }
        // The text stays a draft when it cannot become a file now, as in a folder without access.
        let _ = v.finish_left_behind();
        Ok(v)
    }
    pub fn lock(&self) -> Result<File> {
        let f = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.state.join("edits.lock"))?;
        f.lock()?;
        Ok(f)
    }
    pub fn locate(&self, path: &str, creating: bool) -> Result<PathBuf> {
        ensure!(allowed(path), crate::t("Invalid path."));
        self.walk(path, creating)
    }
    // Follows a relative path below the root and refuses links on the way. The caller
    // decides which file types it accepts.
    pub(crate) fn walk(&self, path: &str, creating: bool) -> Result<PathBuf> {
        self.walk_as(path, creating, false)
    }
    fn walk_as(&self, path: &str, creating: bool, directory: bool) -> Result<PathBuf> {
        let valid = if creating {
            safe_component
        } else {
            local_component
        };
        ensure!(path.split('/').all(valid), crate::t("Invalid path."));
        let mut p = self.root.clone();
        let mut pieces = path.split('/').peekable();
        while let Some(part) = pieces.next() {
            if creating && p.is_dir() {
                for e in fs::read_dir(&p)? {
                    let name = e?.file_name();
                    if name != part && key(&name.to_string_lossy()) == key(part) {
                        bail!(crate::t("That name is already in use."))
                    }
                }
            }
            p.push(part);
            match fs::symlink_metadata(&p) {
                Ok(m) => {
                    check_entry(&m)?;
                    ensure!(
                        m.is_dir() == (directory || pieces.peek().is_some()),
                        crate::t("File type mismatch.")
                    )
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(p)
    }
    pub fn files(&self, notes_only: bool) -> Result<Vec<String>> {
        Ok(self
            .listing(notes_only)?
            .files
            .into_iter()
            .map(|file| file.path)
            .collect())
    }
    fn relative_path(&self, path: &Path) -> Result<String> {
        Ok(path
            .strip_prefix(&self.root)?
            .to_str()
            .context(t("File name is not Unicode."))?
            .replace(std::path::MAIN_SEPARATOR, "/"))
    }
    /// The files in the folder. One entry that cannot be read never hides the others.
    pub(crate) fn listing(&self, notes_only: bool) -> Result<Listing> {
        let mut list = Listing::default();
        let mut entries = WalkDir::new(&self.root).follow_links(false).into_iter();
        while let Some(entry) = entries.next() {
            let e = match entry {
                Ok(e) => e,
                Err(e) if e.depth() == 0 => return Err(e.into()),
                Err(e) => {
                    if let Some(path) = e.path() {
                        list.unreadable.push(self.shown_path(path));
                    }
                    continue;
                }
            };
            let folder = e.file_type().is_dir();
            if e.depth() > 0 && e.file_name().to_string_lossy().starts_with('.') {
                if folder {
                    entries.skip_current_dir();
                }
                continue;
            }
            if e.file_type().is_symlink() || !folder && !e.file_type().is_file() {
                continue;
            }
            let shown = self.shown_path(e.path());
            if !folder && (!allowed(&shown) || (notes_only && !note_path(&shown))) {
                continue;
            }
            let Ok(m) = e
                .metadata()
                .map_err(Into::into)
                .and_then(|m| check_entry(&m).map(|()| m))
            else {
                if folder {
                    entries.skip_current_dir();
                }
                list.unreadable.push(shown);
                continue;
            };
            if folder {
                continue;
            }
            match self.relative_path(e.path()) {
                Ok(path) if path.split('/').all(local_component) => {
                    let stamp = format!(
                        "{}:{}",
                        m.modified()?
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos(),
                        m.len()
                    );
                    list.files.push(Found {
                        path,
                        stamp,
                        bytes: m.len(),
                    });
                }
                _ => list.unreadable.push(shown),
            }
        }
        list.files.sort_by(|a, b| a.path.cmp(&b.path));
        list.unreadable.sort();
        Ok(list)
    }
    pub(crate) fn shown_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    }
    pub fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>> {
        self.bounded_read(path, MAX_FILE)
    }
    fn bounded_read(&self, path: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let p = self.locate(path, false)?;
        Self::read_file(&p, limit)
    }
    pub(crate) fn read_file(p: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
        let file = match File::open(p) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= limit as u64,
            crate::t("File too large or not a regular file.")
        );
        let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
        file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= limit, crate::t("File too large."));
        Ok(Some(bytes))
    }
    // Resolve a link target to an attachment. "./" marks an exact Vault path, as produced
    // for Markdown links. A bare wiki name may live in any folder and has to be unique.
    /// Where a new attachment goes. The same file is not stored twice, and another file of that
    /// name keeps it: the new one gets a number.
    fn attachment_name(&self, path: &str, bytes: &[u8]) -> Result<String> {
        // These signs would end or split the link to the file.
        let (folder, name) = path.split_at(path.rfind('/').map_or(0, |at| at + 1));
        let words: Vec<_> = name
            .split(['#', '^', '[', ']', '|'])
            .flat_map(str::split_whitespace)
            .collect();
        let clean = folder.to_owned() + &words.join(" ").replace(" .", ".");
        let path = if name.contains(['#', '^', '[', ']', '|']) {
            &clean
        } else {
            path
        };
        let (stem, ending) = path.rsplit_once('.').unwrap_or((path, ""));
        for number in 1..1000 {
            let name = match (number, ending) {
                (1, _) => path.to_owned(),
                (_, "") => format!("{stem} {number}"),
                _ => format!("{stem} {number}.{ending}"),
            };
            if self.bytes(&name)?.is_none_or(|old| old == bytes) {
                return Ok(name);
            }
        }
        bail!(crate::t("That name is already in use."))
    }
    pub(crate) fn attachment(&self, target: &str) -> Result<String> {
        let whole = target.trim();
        let name = if allowed(whole) {
            whole
        } else {
            // "file.pdf#page=2" and size hints after "|" address the same file.
            whole.split(['#', '|']).next().unwrap_or_default().trim()
        };
        let exact = name.strip_prefix("./");
        let path = exact.unwrap_or(name);
        ensure!(
            allowed(path) && !note_path(path),
            crate::t("Select an attachment.")
        );
        if exact.is_some() || self.locate(path, false)?.is_file() {
            return Ok(path.to_owned());
        }
        let wanted = key(path);
        let suffix = format!("/{wanted}");
        let mut found = self.files(false)?.into_iter().filter(|file| {
            let name = key(file);
            !note_path(file) && (name == wanted || name.ends_with(&suffix))
        });
        let first = found.next().context(crate::t("Attachment not found."))?;
        ensure!(
            found.next().is_none(),
            crate::t("Several attachments have this name.")
        );
        Ok(first)
    }
    pub fn note(&self, path: &str) -> Result<Value> {
        self.read_note(path, false)
    }
    fn read_note(&self, path: &str, allow_deletion: bool) -> Result<Value> {
        ensure!(note_path(path), crate::t("Select a Markdown file."));
        let Some(data) = self.bytes(path)? else {
            // Losing access to a folder must never close the editor as if a peer deleted a note.
            if allow_deletion
                && !self.has_unresolved_changes(path)?
                && self
                    .db
                    .prepare(
                        "SELECT 1 FROM outbox WHERE path=?1 AND body IS NULL
                     UNION ALL SELECT 1 FROM shadow WHERE path=?1 AND body IS NULL
                       AND NOT EXISTS(SELECT 1 FROM outbox WHERE path=?1)",
                    )?
                    .exists([path])?
            {
                return Ok(Value::Null);
            }
            bail!(crate::t("Note not found."))
        };
        Ok(json!({"path":path,"text":text_of(&data)?,"version":hash(&data)}))
    }
    pub(crate) fn has_unresolved_changes(&self, path: &str) -> Result<bool> {
        Ok(self
            .db
            .prepare(
                "SELECT 1 FROM drafts WHERE path=?1 UNION SELECT 1 FROM conflicts WHERE path=?1",
            )?
            .exists([path])?)
    }
    // The location may be empty because of a rename or an external removal. Never
    // infer a deletion to send to peers, or write a file just by listing it.
    fn missing_notes(&self, attachments: bool) -> Result<Value> {
        let mut paths = self.db.prepare(
            "SELECT path FROM history
             UNION SELECT path FROM outbox WHERE body IS NOT NULL
             UNION SELECT path FROM shadow WHERE body IS NOT NULL
             ORDER BY path",
        )?;
        let mut missing = vec![];
        for row in paths.query_map([], |row| row.get::<_, String>(0))? {
            let path = row?;
            if (attachments || note_path(&path))
                && let Ok(file) = self.locate(&path, false)
                && matches!(file.try_exists(), Ok(false))
            {
                missing.push(path);
            }
        }
        if attachments {
            missing.extend(self.kept_files()?);
            missing.sort();
            missing.dedup();
        }
        Ok(json!(missing))
    }
    // A queued deletion supersedes the server copy. Its previous bytes already
    // belong to history, even if the server has not seen the deletion yet.
    pub(crate) fn tracked_body(db: &Connection, path: &str) -> Result<Option<Vec<u8>>> {
        Ok(db
            .prepare_cached(
                "SELECT CASE WHEN EXISTS(SELECT 1 FROM outbox WHERE path=?1)
                THEN (SELECT body FROM outbox WHERE path=?1)
                ELSE (SELECT body FROM shadow WHERE path=?1) END",
            )?
            .query_row([path], |row| row.get(0))?)
    }
    // Replacing a file outside the editor, or reusing a missing path, can
    // otherwise erase the only copy of a pending edit. Return whether it changed.
    pub(crate) fn record_external_change(
        tx: &Transaction<'_>,
        path: &str,
        data: &[u8],
    ) -> Result<bool> {
        if let Some(previous) = Self::tracked_body(tx, path)? {
            if previous == data {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO history VALUES(?,?,?,?)",
                params![id(), path, hash(&previous), previous],
            )?;
        }
        Ok(true)
    }
    fn missing_note(&self, path: &str, restore: Option<&str>) -> Result<Value> {
        let _lock = self.lock()?;
        if let Some(found) = self.kept_file(path, restore)? {
            return Ok(found);
        }
        ensure!(allowed(path), crate::t("Invalid path."));
        ensure!(
            !self.locate(path, false)?.try_exists()?,
            crate::t("A note already exists at the original location.")
        );
        let bytes = match Self::tracked_body(&self.db, path)? {
            Some(bytes) => bytes,
            None => self
                .db
                .query_row(
                    "SELECT body FROM history WHERE path=?1 ORDER BY rowid DESC LIMIT 1",
                    [path],
                    |row| row.get(0),
                )
                .optional()?
                .context(crate::t("No local version available to restore."))?,
        };
        let version = hash(&bytes);
        let text = note_path(path).then(|| text_of(&bytes)).transpose()?;
        if let Some(expected) = restore {
            ensure!(version == expected, crate::t("Review the version again."));
            ensure!(
                !self.has_unresolved_changes(path)?,
                crate::t("Check drafts or sync conflicts first.")
            );
            self.commit(path, "", Some(&bytes), true)?;
        }
        let mut found = json!({"path":path,"version":version,"text":text});
        if text.is_none() {
            found["size"] = json!(bytes.len());
        }
        Ok(found)
    }
    pub fn draft(&self, path: &str, version: &str, text: &str) -> Result<()> {
        ensure!(
            note_path(path) && text.len() <= MAX_FILE,
            crate::t("Draft too large or invalid.")
        );
        self.locate(path, false)?;
        self.db.execute("INSERT INTO drafts VALUES(?,?,?,?) ON CONFLICT(path,version) DO UPDATE SET body=excluded.body",params![id(),path,version,text])?;
        Ok(())
    }
    /// Where a note is that is no longer at its path: its own path when it came back, or that of
    /// the only file with the same content, which another program gave a new name. Else null.
    fn moved(&self, path: &str, version: &str, text: Option<&str>) -> Result<Value> {
        ensure!(note_path(path), crate::t("Select a Markdown file."));
        if self.bytes(path)?.is_some() {
            return Ok(json!(path));
        }
        let Some(text) = text else {
            return self.moved_unread(path);
        };
        // The file can have a mark at its start and two characters at each end of a line.
        let least = text.len() as u64;
        let most = least + text.matches('\n').count() as u64 + 3;
        let (mut found, index) = (vec![], self.index_db()?);
        for file in self.listing(true)?.files {
            if least == 0 || file.bytes < least || file.bytes > most {
                continue;
            }
            let same = self.bytes(&file.path)?.is_some_and(|b| hash(&b) == version)
                && self.may_be_moved(&index, path, &file.path)?;
            if same {
                found.push(file.path);
            }
        }
        Ok(json!(index::the_one(path, found)))
    }
    /// Saves a text over a version that another program or device wrote meanwhile, when both
    /// changed different lines of `base`. What the file held stays in the history.
    pub fn save_merged(&self, path: &str, version: &str, base: &str, text: &str) -> Result<Value> {
        ensure!(note_path(path), crate::t("Select a Markdown file."));
        for _ in 0..3 {
            let now = self.read_note(path, false)?;
            let (theirs, found) = (field(&now, "text")?, field(&now, "version")?);
            let merged = if found == version || theirs == base {
                text.to_owned()
            } else {
                let Ok(merged) = diffy::merge(base, text, theirs) else {
                    bail!(crate::t("The file changed. Compare the two versions."))
                };
                merged
            };
            match self.save(path, found, &merged) {
                // Written once more in between.
                Err(_) if self.bytes(path)?.is_some_and(|b| hash(&b) != found) => (),
                Err(error) => return Err(error),
                Ok(saved) => {
                    // The save that failed kept its text as a draft, which is part of the note now.
                    self.db.execute(
                        "DELETE FROM drafts WHERE path=? AND version=?",
                        params![path, version],
                    )?;
                    return Ok(saved);
                }
            }
        }
        bail!(crate::t("The file changed. Compare the two versions."))
    }
    pub fn save(&self, path: &str, version: &str, text: &str) -> Result<Value> {
        ensure!(
            !text.contains('\0'),
            crate::t("The note contains invalid characters.")
        );
        let _guard = self.lock()?;
        self.save_locked(path, version, text)
    }
    fn save_locked(&self, path: &str, version: &str, text: &str) -> Result<Value> {
        if version.is_empty() && text.is_empty() {
            // Creating a file from the tree must not replace an unsaved draft
            // or leave an empty draft behind when the name is already taken.
            ensure!(note_path(path), t("Select a Markdown file."));
            ensure!(
                !self.has_unresolved_changes(path)?,
                t("Check drafts or sync conflicts first.")
            );
            ensure!(
                self.bytes(path)?.is_none(),
                t("That name is already in use.")
            );
        } else {
            self.draft(path, version, text)?;
        }
        let old = self.bytes(path)?;
        let data = original_style(text, old.as_deref().unwrap_or_default());
        let run = self.typing(path, old.as_deref(), &data)?;
        self.commit_as(path, version, Some(&data), run.queued)?;
        if old.as_ref() != Some(&data) {
            self.typed(path, &run)?;
        }
        Ok(json!({"path":path,"version":hash(&data),"text":text_of(&data)?}))
    }
    // Caller holds the OS-level edit lock. No network work inside this section.
    pub fn commit(
        &self,
        path: &str,
        version: &str,
        data: Option<&[u8]>,
        queue: bool,
    ) -> Result<()> {
        self.commit_as(path, version, data, if queue { typing::KEEP } else { 0 })
    }
    fn commit_as(&self, path: &str, version: &str, data: Option<&[u8]>, queued: i64) -> Result<()> {
        let queue = queued != 0;
        ensure!(
            data.is_none_or(|b| b.len() <= MAX_FILE),
            crate::t("File too large.")
        );
        // A peer's file is stored as received, like one that another program writes here.
        if queue
            && note_path(path)
            && let Some(b) = data
        {
            text_of(b)?;
        }
        let old = self.bytes(path)?;
        ensure!(
            old.is_some() || version.is_empty() || data.is_none(),
            crate::t("The file is no longer in its folder.")
        );
        ensure!(
            rev(old.as_deref()) == version,
            crate::t("The file changed. Compare the two versions.")
        );
        if old.as_deref() == data {
            if queue {
                self.db.execute(
                    "DELETE FROM drafts WHERE path=? AND version=?",
                    params![path, version],
                )?;
            }
            return Ok(());
        }
        let p = self.locate(path, old.is_none())?;
        let change = id();
        self.db.execute(
            "INSERT INTO staged VALUES(?,?,?,?,?,?)",
            params![path, change, version, old, data, queued],
        )?;
        if let Err(problem) = self.write_staged(path, &p, &change, old.as_deref(), data) {
            // The one who asked is told and still has the text. It would come back as a draft
            // each time that the same note cannot be saved.
            if self.bytes(path).is_ok_and(|now| now == old) {
                self.db
                    .execute("DELETE FROM staged WHERE id=?", [&change])?;
            }
            return Err(problem);
        }
        self.finish(path)?;
        // Search is disposable. A failed index update must not invalidate a durable save.
        let _ = self.update_index(path, data);
        Ok(())
    }
    fn write_staged(
        &self,
        path: &str,
        p: &Path,
        change: &str,
        old: Option<&[u8]>,
        data: Option<&[u8]>,
    ) -> Result<()> {
        if let Some(bytes) = data {
            let parent = p.parent().context(crate::t("Destination not found."))?;
            fs::create_dir_all(parent)?;
            let mut tmp = tempfile::Builder::new()
                .prefix(&partial(change))
                .rand_bytes(0)
                .tempfile_in(parent)?;
            if old.is_some() {
                tmp.as_file().set_permissions(p.metadata()?.permissions())?;
            }
            tmp.write_all(bytes)?;
            tmp.as_file().sync_all()?;
            ensure!(
                self.bytes(path)?.as_deref() == old,
                crate::t("The file changed before it could be saved.")
            );
            if old.is_some() {
                tmp.persist(p)?;
            } else {
                tmp.persist_noclobber(p)?;
            }
        } else {
            ensure!(
                self.bytes(path)?.as_deref() == old,
                crate::t("The file changed before deletion.")
            );
            fs::remove_file(p)?;
        }
        #[cfg(unix)]
        if let Some(parent) = p.parent() {
            File::open(parent)?.sync_all()?;
        }
        Ok(())
    }
    fn finish(&self, path: &str) -> Result<()> {
        let tx = writing(&self.db)?;
        {
            let mut created = tx.prepare(
                "SELECT body FROM staged WHERE path=? AND old IS NULL AND body IS NOT NULL",
            )?;
            let mut rows = created.query([path])?;
            while let Some(row) = rows.next()? {
                Self::record_external_change(&tx, path, row.get_ref(0)?.as_blob()?)?;
            }
        }
        tx.execute(
            "INSERT OR IGNORE INTO history SELECT id,path,version,old FROM staged
            WHERE path=? AND old IS NOT NULL AND queued<>3",
            [path],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO outbox SELECT path,id,body FROM staged
            WHERE path=? AND queued<>0",
            [path],
        )?;
        if !portable(path) {
            tx.execute("DELETE FROM outbox WHERE path=?", [path])?;
        }
        tx.execute(
            "DELETE FROM drafts WHERE path=?1 AND version=(
                SELECT version FROM staged WHERE path=?1 AND queued IN (1,3) AND body IS NOT NULL)",
            [path],
        )?;
        tx.execute("DELETE FROM staged WHERE path=?", [path])?;
        tx.commit()?;
        Ok(())
    }
    fn recover(&self) -> Result<()> {
        self.finish_moves()?;
        let mut q = self
            .db
            .prepare("SELECT path,id,version,queued FROM staged")?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(q);
        for (path, change, version, queued) in rows {
            let body =
                self.db
                    .query_row("SELECT body FROM staged WHERE path=?", [&path], |row| {
                        row.get::<_, Option<Vec<u8>>>(0)
                    })?;
            // A save that ended between writing and renaming left its file beside the target.
            if let Ok(target) = self.walk(&path, false)
                && let Some(parent) = target.parent()
            {
                let _ = fs::remove_file(parent.join(partial(&change)));
            }
            if self.bytes(&path)? == body {
                self.finish(&path)?;
            } else {
                if queued != 2
                    && note_path(&path)
                    && let Some(b) = body
                    && let Ok(text) = text_of(&b)
                {
                    self.draft(&path, &version, &text)?;
                }
                self.db.execute("DELETE FROM staged WHERE path=?", [path])?;
            }
        }
        Ok(())
    }
    pub fn local_ops(&self, op: &str, r: &Value) -> Result<Value> {
        let p = || field(r, "path");
        let version = || field(r, "version");
        match op {
            "exportVault" => self.export(field(r, "directory")?),
            "list" => self.ordered_files(r["includeAttachments"] != true, r["sort"].as_str()),
            "bookmarks" | "setBookmark" | "dailyNote" | "templateList" | "templateText"
            | "noteOptions" | "setNoteOptions" => self.shortcuts(op, r),
            "folders" | "createFolder" | "deleteFolder" | "moveFolder" | "folderContents" => {
                self.folder_op(op, r)
            }
            "deletedFolders" => self.deleted_folders(),
            "restoreFolder" => {
                let _sync = self.sync_lock()?;
                let _lock = self.lock()?;
                self.restore_folder(field(r, "id")?)
            }
            "undoMove" => self.undo_move(r),
            "read" => self.note(p()?),
            "readCurrent" => {
                let _guard = self.lock()?;
                self.read_note(p()?, true)
            }
            "checkName" => Ok(json!(self.name_problem(p()?, r["from"].as_str()))),
            "movedFrom" => Ok(json!(self.from)),
            "missingNotes" => self.missing_notes(r["includeAttachments"] == true),
            "moved" => self.moved(p()?, version()?, r["text"].as_str()),
            "missingNote" => self.missing_note(p()?, None),
            "restoreMissing" => {
                let note = self.missing_note(p()?, Some(version()?))?;
                self.give_bookmark(p()?)?;
                self.leave_deletion(p()?)?;
                Ok(note)
            }
            "eraseWarning" => self.erase_warning(p()?),
            "eraseMissing" => self.erase_missing(p()?, version()?),
            "save" => self.save(p()?, version()?, field(r, "text")?),
            "saveMerged" => {
                self.save_merged(p()?, version()?, field(r, "base")?, field(r, "text")?)
            }
            "saveNew" => self.save_new(p()?, field(r, "text")?, r["finished"] == true),
            "draft" => {
                let _lock = self.lock()?;
                match version()? {
                    "" => self.draft_new(p()?, field(r, "text")?)?,
                    version => self.draft(p()?, version, field(r, "text")?)?,
                }
                Ok(Value::Null)
            }
            "drafts" => {
                let mut q = self
                    .db
                    .prepare("SELECT id,path,version,body FROM drafts ORDER BY rowid DESC")?;
                Ok(Value::Array(q.query_map([],|row|Ok(json!({"id":row.get::<_,String>(0)?,"path":row.get::<_,String>(1)?,"version":row.get::<_,String>(2)?,"text":row.get::<_,String>(3)?})))?.collect::<rusqlite::Result<_>>()?))
            }
            "discard" => {
                self.db
                    .execute("DELETE FROM drafts WHERE id=?", [field(r, "id")?])?;
                Ok(Value::Null)
            }
            "history" => self.earlier(p()?, r["before"].as_str()),
            "delete" => {
                let _lock = self.lock()?;
                ensure!(!version()?.is_empty(), crate::t("Select a version."));
                ensure!(
                    !self.has_unresolved_changes(p()?)?,
                    t("Check drafts or sync conflicts first.")
                );
                if self.large_version(p()?)?.is_some() {
                    self.remove_large(p()?, version()?)?;
                } else {
                    self.commit(p()?, version()?, None, true)?;
                }
                self.take_bookmarks(p()?)?;
                Ok(Value::Null)
            }
            "rename" => {
                let to = field(r, "to")?;
                same_kind(p()?, to)?;
                let links = Relink::asked(r);
                let preview = if links.wanted {
                    links.preview(self.index_ops("renamePreview", r)?)
                } else {
                    json!([])
                };
                let _lock = self.lock()?;
                self.rename_locked(p()?, version()?, to, preview, links.at_once)
            }
            "duplicate" => {
                let to = field(r, "to")?;
                same_kind(p()?, to)?;
                let _lock = self.lock()?;
                self.copy_file(p()?, version()?, to)
            }
            "image" => {
                use base64::Engine;
                let path = self.attachment(p()?)?;
                let kind = extension(&path);
                ensure!(
                    IMAGE_TYPES.contains(&kind.as_str()),
                    crate::t("Unsupported image format.")
                );
                let bytes = self
                    .bounded_read(&path, MAX_PICTURE)?
                    .context(crate::t("Image not found."))?;
                ensure!(
                    image_content(&kind, &bytes),
                    crate::t("Image format mismatch.")
                );
                Ok(
                    json!({"path":path,"type":kind,"base64":base64::engine::general_purpose::STANDARD.encode(bytes)}),
                )
            }
            "attachmentFile" => {
                let path = self.attachment(p()?)?;
                let file = self.locate(&path, false)?;
                let meta = fs::symlink_metadata(&file)?;
                check_entry(&meta)?;
                ensure!(meta.is_file(), crate::t("Attachment not found."));
                let file = file
                    .to_str()
                    .context(crate::t("File name is not Unicode."))?;
                // Shell APIs and other applications expect a plain drive path on Windows.
                let file = match file.strip_prefix(r"\\?\") {
                    Some(plain) if !plain.starts_with("UNC\\") => plain,
                    _ => file,
                };
                let mut found =
                    json!({"path":path,"type":extension(&path),"size":meta.len(),"file":file});
                // Reading all of a large file only for its version takes time.
                if r["version"] == true {
                    found["version"] = json!(match self.large_version(&path)? {
                        Some(version) => version,
                        None => rev(self.bytes(&path)?.as_deref()),
                    });
                }
                Ok(found)
            }
            "attachStaged" => {
                let path = p()?;
                attachable(path)?;
                ensure!(!note_path(path), crate::t("Select an attachment."));
                let name = field(r, "staged")?;
                let token = name
                    .strip_prefix(".sanukite-")
                    .and_then(|s| s.strip_suffix(".new"))
                    .context(crate::t("Invalid temporary attachment name."))?;
                ensure!(
                    uuid::Uuid::parse_str(token)?.hyphenated().to_string() == token,
                    crate::t("Invalid temporary attachment name.")
                );
                let staged = self.root.join(name);
                let meta = fs::symlink_metadata(&staged)?;
                check_entry(&meta)?;
                ensure!(meta.is_file(), crate::t("Temporary attachment not found."));
                let bytes = Self::read_file(&staged, MAX_FILE)?
                    .context(crate::t("Temporary attachment not found."))?;
                let digest = hash(&bytes);
                ensure!(
                    digest == field(r, "expected")?,
                    crate::t("Attachment changed during import.")
                );
                let _lock = self.lock()?;
                self.commit(path, version()?, Some(&bytes), true)?;
                Ok(json!({"path":path,"version":digest}))
            }
            "attach" => {
                use base64::Engine;
                let _lock = self.lock()?;
                attachable(p()?)?;
                ensure!(!note_path(p()?), crate::t("Select an attachment."));
                let bytes =
                    base64::engine::general_purpose::STANDARD.decode(field(r, "base64")?)?;
                let path = if r["number"] == true {
                    self.attachment_name(p()?, &bytes)?
                } else {
                    p()?.to_owned()
                };
                if self.bytes(&path)?.as_deref() != Some(&bytes) {
                    self.commit(&path, "", Some(&bytes), true)?;
                }
                Ok(json!({"path":path}))
            }
            _ => bail!(crate::tr!("Unsupported action: {0}", op)),
        }
    }
}
