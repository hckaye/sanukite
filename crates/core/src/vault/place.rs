//! Which folder a private state belongs to.
//!
//! The state used to be found by the path alone, so drafts, history and the sync connection
//! went out of sight when the folder was renamed or moved. A note for each opened path now
//! keeps the identity that the file system gives the folder. It stays the same when the
//! folder gets another name or another parent on the same disk. Nothing is written to the
//! vault.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
struct Place {
    /// The folder below "vaults".
    state: String,
    /// The resolved path, and the path as the client passed it.
    root: PathBuf,
    given: String,
    identity: String,
    #[serde(default)]
    from: Vec<Origin>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Origin {
    given: String,
    key: String,
}
impl Place {
    /// Where the vault was, once it has left this place.
    fn left(self, home: &Path) -> Vec<Origin> {
        let key = key_of(home, &self.root);
        let mut from = self.from;
        from.retain(|origin| origin.given != self.given);
        from.insert(
            0,
            Origin {
                given: self.given,
                key,
            },
        );
        from.truncate(8);
        from
    }
}

/// Numbers that a folder keeps while it moves within a disk. The time of its creation tells
/// it apart from a later folder that got the same number.
fn identity(root: &Path) -> String {
    let created = |m: &fs::Metadata| {
        m.created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|time| time.as_nanos())
            .filter(|&nanos| nanos > 0)
    };
    let Ok(meta) = fs::metadata(root) else {
        return String::new();
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // The number of a disk can change when it is connected again. Without a creation
        // time it is still needed, since every disk uses the same few numbers for folders.
        match created(&meta) {
            Some(time) => format!("{}:{time}", meta.ino()),
            None => format!("{}@{}", meta.ino(), meta.dev()),
        }
    }
    #[cfg(windows)]
    {
        let info =
            winapi_util::Handle::from_path_any(root).and_then(winapi_util::file::information);
        match (info, created(&meta)) {
            (Ok(info), Some(time)) if info.file_index() > 0 => format!(
                "{}:{}:{time}",
                info.volume_serial_number(),
                info.file_index()
            ),
            _ => String::new(),
        }
    }
}

fn read(file: &Path) -> Option<Place> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}
fn store(places: &Path, key: &str, place: &Place) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(places)?;
    serde_json::to_writer(&mut tmp, place)?;
    tmp.as_file().sync_all()?;
    tmp.persist(places.join(format!("{key}.json")))?;
    Ok(())
}
/// A folder beside the state moves together with it, as when iOS gives an app another
/// container. Only the last part of its path identifies it.
fn key_of(home: &Path, root: &Path) -> String {
    match home.parent().and_then(|app| root.strip_prefix(app).ok()) {
        Some(inside) if !inside.as_os_str().is_empty() => {
            hash(&[b"beside\0", inside.as_os_str().as_encoded_bytes()].concat())
        }
        _ => hash(root.as_os_str().as_encoded_bytes()),
    }
}

/// The state folder for a vault, and where the vault was before.
pub(super) fn locate(home: &Path, root: &Path, given: &str) -> Result<(PathBuf, Vec<String>)> {
    let places = home.join("places");
    let vaults = home.join("vaults");
    let key = key_of(home, root);
    let file = |key: &str| places.join(format!("{key}.json"));
    let identity = identity(root);
    let finish = |place: Place| {
        // Another vault may use an old path by now. Its session is none of ours.
        let from = place
            .from
            .into_iter()
            .filter(|origin| origin.given != place.given)
            .filter(|origin| origin.key == key || !file(&origin.key).exists())
            // A command-line call passes the resolved form of a Windows path.
            .map(|origin| match origin.given.strip_prefix(r"\\?\") {
                Some(plain) if !plain.starts_with("UNC\\") => plain.to_owned(),
                _ => origin.given,
            })
            .collect();
        (vaults.join(place.state), from)
    };
    if let Some(place) = read(&file(&key))
        && place.identity == identity
        && place.root == root
    {
        return Ok(finish(place));
    }

    fs::create_dir_all(&places)?;
    let gate = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(places.join("lock"))?;
    gate.lock()?;
    let known = read(&file(&key));
    let mut others = vec![];
    for entry in fs::read_dir(&places)? {
        let name = entry?.file_name();
        if let Some(other) = name.to_str().and_then(|name| name.strip_suffix(".json"))
            && other != key
            && let Some(place) = read(&file(other))
        {
            others.push((other.to_owned(), place));
        }
    }
    let mut left = None;
    let mut found = None;
    if known
        .as_ref()
        .is_none_or(|place| place.identity != identity)
        && !identity.is_empty()
    {
        for (other, place) in &others {
            if place.identity != identity {
                continue;
            }
            if self::identity(&place.root) != identity {
                // The folder that was there is now here.
                left = Some(other.clone());
                found = Some((place.state.clone(), place.clone().left(home)));
                break;
            }
            if same_file::is_same_file(&place.root, root)? {
                // One folder with two paths, such as a bind mount.
                found = Some((place.state.clone(), vec![]));
                break;
            }
            // A copy of a whole disk has the same numbers. It is another vault.
        }
    }
    if let (Some((state, _)), Some(old)) = (&found, &known)
        && state != &old.state
    {
        // The vault that was here moved as well. Leave a note that its folder can match.
        store(&places, &id(), old)?;
    }
    let (state, from) = match (found, known) {
        (Some(found), _) => found,
        // The same path with other numbers: a restored backup, or a disk without stable ones.
        (None, Some(place)) if place.root == root => (place.state, place.from),
        (None, Some(place)) => (place.state.clone(), place.left(home)),
        (None, None) => {
            // Before these notes existed, the path alone named the state.
            let first = hash(root.as_os_str().as_encoded_bytes());
            let taken = others.iter().any(|(_, place)| place.state == first);
            (if taken { id() } else { first }, vec![])
        }
    };
    let place = Place {
        state,
        root: root.to_owned(),
        given: given.to_owned(),
        identity,
        from,
    };
    store(&places, &key, &place)?;
    if let Some(other) = left {
        fs::remove_file(file(&other))?;
    }
    Ok(finish(place))
}
