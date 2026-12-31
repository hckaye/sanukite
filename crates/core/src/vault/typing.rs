//! Which versions a run of quick saves keeps.
//!
//! The clients save whenever the typing pauses, so a minute of writing used to leave a hundred
//! copies of the whole note. A run keeps the version it started from and then one a minute.
//! Nothing that was already kept is ever removed.
use super::*;

const MINUTE: i64 = 60;
/// Text that a run may lose between two kept versions, in bytes.
const REMOVED: usize = 64;

/// How a staged change treats the version it replaces.
pub(super) const KEEP: i64 = 1;
pub(super) const PASS_OVER: i64 = 3;

/// The bytes of `old` that `new` no longer has around one edited place.
fn removed(old: &[u8], new: &[u8]) -> usize {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[same..]
        .iter()
        .rev()
        .zip(new[same..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    old.len() - same - tail
}

pub(super) struct Run {
    pub queued: i64,
    version: String,
    since: Option<i64>,
    removed: usize,
}

impl Vault {
    /// Only a version that this same run has just written may be passed over. A version from
    /// another program, another device or an approved proposal always stays.
    pub(super) fn typing(&self, path: &str, old: Option<&[u8]>, new: &[u8]) -> Result<Run> {
        let now: i64 = self
            .db
            .query_row("SELECT unixepoch()", [], |row| row.get(0))?;
        let fresh = Run {
            queued: KEEP,
            version: hash(new),
            // A new note has no earlier version. Its first text is kept by the next save.
            since: old.map(|_| now),
            removed: 0,
        };
        let Some(old) = old else { return Ok(fresh) };
        let run: Option<(i64, i64)> = self
            .db
            .query_row(
                "SELECT since,removed FROM typing WHERE path=? AND version=?",
                params![path, hash(old)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((since, before)) = run else {
            return Ok(fresh);
        };
        let removed = removed(old, new) + usize::try_from(before)?;
        if !(0..MINUTE).contains(&(now - since)) || removed > REMOVED {
            return Ok(fresh);
        }
        Ok(Run {
            queued: PASS_OVER,
            since: Some(since),
            removed,
            ..fresh
        })
    }
    pub(super) fn typed(&self, path: &str, run: &Run) -> Result<()> {
        let Some(since) = run.since else {
            self.db.execute("DELETE FROM typing WHERE path=?", [path])?;
            return Ok(());
        };
        self.db.execute(
            "INSERT OR REPLACE INTO typing VALUES(?,?,?,?)",
            params![path, run.version, since, i64::try_from(run.removed)?],
        )?;
        Ok(())
    }

    /// Up to 100 versions, the latest first, that are older than the version `before`.
    pub(super) fn earlier(&self, path: &str, before: Option<&str>) -> Result<Value> {
        let mut q = self.db.prepare(
            "SELECT h.id,h.version,h.body,r.at FROM history h LEFT JOIN replaced r ON r.id=h.id
             WHERE h.path=?1 AND (?2 IS NULL OR h.rowid<(SELECT rowid FROM history WHERE id=?2))
             ORDER BY h.rowid DESC",
        )?;
        let mut rows = q.query(params![path, before])?;
        let mut out = vec![];
        while out.len() < 100
            && let Some(row) = rows.next()?
        {
            out.push(json!({
                "id":row.get::<_,String>(0)?,
                "version":row.get::<_,String>(1)?,
                "text":text_of(&row.get::<_,Vec<u8>>(2)?)?,
                "until":row.get::<_,Option<i64>>(3)?,
            }));
        }
        Ok(Value::Array(out))
    }
}

#[cfg(test)]
mod tests {
    use super::removed;

    #[test]
    fn counts_the_text_that_an_edit_removes() {
        for (old, new, bytes) in [
            ("", "a", 0),
            ("abc", "abc", 0),
            ("abc", "abXc", 0),
            ("aaa", "aa", 1),
            ("aa", "aaa", 0),
            ("朝の記録", "昼の記録", 2),
            ("all of this", "", 11),
            ("one two three", "one 2 three", 3),
        ] {
            assert_eq!(
                removed(old.as_bytes(), new.as_bytes()),
                bytes,
                "{old} {new}"
            );
        }
    }
}
