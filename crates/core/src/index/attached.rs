//! The links that lead to an attachment.
use super::*;

/// A file that is no note, among all others. A wiki link may name it by the end of its path when
/// no other file ends like that, and `./` marks the whole path.
pub(super) struct Attached {
    path: String,
    /// The other attachments as they are compared.
    others: BTreeSet<String>,
}

impl Attached {
    pub fn new(vault: &Vault, path: &str) -> Result<Self> {
        let others = vault.files(false)?.into_iter();
        Ok(Self {
            path: path.to_owned(),
            others: others
                .filter(|file| file != path && !note_path(file))
                .map(|file| key(&file))
                .collect(),
        })
    }
    /// Whether a link with this target leads to exactly this file.
    pub fn found_by(&self, target: &str) -> bool {
        let own = key(&self.path);
        let name = key(target.trim());
        if let Some(exact) = name.strip_prefix("./") {
            return exact == own;
        }
        own == name || self.ends(&own, &name) && self.free(&name)
    }
    fn ends(&self, path: &str, name: &str) -> bool {
        path.strip_suffix(name)
            .is_some_and(|rest| rest.ends_with('/'))
    }
    // No other file answers to this name.
    fn free(&self, name: &str) -> bool {
        !name.is_empty()
            && !self
                .others
                .iter()
                .any(|other| other == name || self.ends(other, name))
    }
    pub fn inbound(&self, db: &Connection) -> Result<BTreeSet<String>> {
        let own = key(&self.path);
        let ends = own
            .match_indices('/')
            .map(|(at, _)| own[at + 1..].to_owned());
        let names = [own.clone(), format!("./{own}")].into_iter().chain(ends);
        let mut q = db.prepare("SELECT path FROM links WHERE target=?")?;
        let mut found = BTreeSet::new();
        for name in names.filter(|name| self.found_by(name)) {
            for entry in q.query_map([target_key(&name)], |r| r.get::<_, String>(0))? {
                found.insert(entry?);
            }
        }
        Ok(found)
    }
    /// The target of a wiki link after the file got a new path. A short name stays short while it
    /// still leads to this file alone.
    pub fn renamed(&self, original: &str, to: &str) -> String {
        if original.starts_with("./") {
            return format!("./{to}");
        }
        let name = to.rsplit('/').next().unwrap_or(to);
        if !original.contains('/') && self.free(&key(name)) {
            return name.to_owned();
        }
        to.to_owned()
    }
}
