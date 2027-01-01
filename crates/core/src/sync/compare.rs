//! What differs between the two versions of a conflict, line by line. Every client shows the
//! texts as they are and only adds the colours.
use super::*;

const AROUND: usize = 3;
const MAX_ROWS: usize = 1000;
/// Beyond this many pairs of lines, one block replaces the other instead of a search for the
/// smallest difference.
const MAX_PAIRS: usize = 25_000_000;

struct Rows(Vec<Value>);
impl Rows {
    fn add(&mut self, kind: &str, line: &str) {
        self.0
            .push(json!({"kind":kind,"text":line.trim_end_matches('\n')}));
    }
    fn gap(&mut self, count: usize) {
        if count > 0 {
            self.add("gap", &crate::tr!("Same lines: {0}", count));
        }
    }
}

/// What a change of a text removes and adds, for the review of proposals and of earlier versions.
pub(crate) fn change(before: &str, after: &str) -> Value {
    let (rows, gone, new) = difference(before, after);
    let summary = if rows.is_empty() {
        crate::t("Both texts have the same lines.").to_owned()
    } else {
        crate::tr!("Lines removed: {0} · Lines added: {1}", gone, new)
    };
    json!({"summary":summary,"rows":rows})
}

pub(super) fn compare(local: &Body, remote: &Body) -> Option<Value> {
    let (local, remote) = (
        text_of(local.as_deref()?).ok()?,
        text_of(remote.as_deref()?).ok()?,
    );
    let (rows, here, there) = difference(&local, &remote);
    let summary = if rows.is_empty() {
        crate::t("The words are the same. Only line breaks or the encoding differ.").to_owned()
    } else {
        crate::tr!(
            "Lines only on this device: {0} · Lines only at the sync destination: {1}",
            here,
            there
        )
    };
    Some(json!({
        "summary":summary,
        "legend":crate::t("− This device   + Sync destination"),
        "rows":rows,
    }))
}

/// The rows to show, and how many lines only the first and only the second text has.
fn difference(local: &str, remote: &str) -> (Vec<Value>, usize, usize) {
    // A last line without a line break is no different line to a person.
    let lines = |text: &str| {
        let mut text = text.to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text
    };
    let (local, remote) = (lines(local), lines(remote));
    let a: Vec<_> = local.split_inclusive('\n').collect();
    let b: Vec<_> = remote.split_inclusive('\n').collect();
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a_rest, b_rest) = (&a[head..], &b[head..]);
    let tail = a_rest
        .iter()
        .rev()
        .zip(b_rest.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (gone, new) = (
        &a_rest[..a_rest.len() - tail],
        &b_rest[..b_rest.len() - tail],
    );
    let mut rows = Rows(vec![]);
    let (mut here, mut there) = (0, 0);
    if !gone.is_empty() || !new.is_empty() {
        let before = head.min(AROUND);
        rows.gap(head - before);
        for line in &a[head - before..head] {
            rows.add("same", line);
        }
        if gone.len().saturating_mul(new.len()) > MAX_PAIRS {
            (here, there) = (gone.len(), new.len());
            for line in gone.iter().take(MAX_ROWS) {
                rows.add("local", line);
            }
            for line in new.iter().take(MAX_ROWS) {
                rows.add("remote", line);
            }
        } else {
            let (old, new) = (gone.concat(), new.concat());
            let mut options = diffy::DiffOptions::new();
            options.set_context_len(AROUND);
            let patch = options.create_patch(&old, &new);
            let mut seen = 0;
            for hunk in patch.hunks() {
                // Ranges count from one. An empty one names the line before it.
                let range = hunk.old_range();
                let start = range.start() - usize::from(!range.is_empty());
                rows.gap(start - seen);
                seen = start + range.len();
                for line in hunk.lines() {
                    match line {
                        diffy::Line::Context(line) => rows.add("same", line),
                        diffy::Line::Delete(line) => {
                            here += 1;
                            rows.add("local", line)
                        }
                        diffy::Line::Insert(line) => {
                            there += 1;
                            rows.add("remote", line)
                        }
                    }
                }
            }
            rows.gap(gone.len() - seen);
        }
        let end = a.len() - tail;
        let after = tail.min(AROUND);
        for line in &a[end..end + after] {
            rows.add("same", line);
        }
        rows.gap(tail - after);
    }
    let mut rows = rows.0;
    if rows.len() > MAX_ROWS {
        rows.truncate(MAX_ROWS);
        rows.push(json!({"kind":"gap","text":crate::t("The rest is not shown.")}));
    }
    (rows, here, there)
}

impl Vault {
    /// Keep both versions of every conflict. This loses nothing, so it needs no look at each
    /// file. What changed meanwhile or has a draft stays in the list.
    pub(super) fn keep_all(&self) -> Result<Value> {
        let _sync = self.sync_lock()?;
        let _lock = self.lock()?;
        let entries: Vec<String> = self
            .db
            .prepare("SELECT id FROM conflicts ORDER BY path")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let (mut kept, mut left) = (0, 0);
        for entry in entries {
            match self.settle_conflict(&json!({"id":entry,"choice":"both"})) {
                Ok(()) => kept += 1,
                Err(_) => left += 1,
            }
        }
        let note = (left > 0).then(|| {
            crate::tr!(
                "Files that changed meanwhile or have a draft: {0}. Review them one by one.",
                left
            )
        });
        Ok(json!({"kept":kept,"left":left,"note":note}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english(a: Body, b: Body) -> Option<Value> {
        crate::i18n::with_language(&json!({"language":"en"}), || compare(&a, &b))
    }
    fn rows(a: &str, b: &str) -> Vec<String> {
        let result = english(Some(a.into()), Some(b.into())).unwrap();
        let rows = result["rows"].as_array().unwrap();
        rows.iter()
            .map(|r| {
                let mark = match r["kind"].as_str().unwrap() {
                    "local" => "-",
                    "remote" => "+",
                    "gap" => "@",
                    _ => " ",
                };
                format!("{mark}{}", r["text"].as_str().unwrap())
            })
            .collect()
    }

    #[test]
    fn only_the_lines_that_differ_and_their_surroundings_are_listed() {
        let text = |line: usize, other: &str| -> String {
            (1..=40)
                .map(|n| {
                    if n == line {
                        format!("{other}\n")
                    } else {
                        format!("line {n}\n")
                    }
                })
                .collect()
        };
        assert_eq!(
            rows(&text(20, "ここ"), &text(20, "そこ")),
            [
                "@Same lines: 16",
                " line 17",
                " line 18",
                " line 19",
                "-ここ",
                "+そこ",
                " line 21",
                " line 22",
                " line 23",
                "@Same lines: 17",
            ]
        );
        assert_eq!(rows("a\nb\n", "b\n"), ["-a", " b"]);
        assert_eq!(rows("b\n", "b\nc"), [" b", "+c"]);
        assert_eq!(rows("", "new"), ["+new"]);
    }

    #[test]
    fn a_change_says_what_it_removes_and_adds() {
        crate::i18n::with_language(&json!({"language":"en"}), || {
            let result = change("a\nb\nc", "a\nx\ny\nc");
            assert_eq!(result["summary"], "Lines removed: 1 · Lines added: 2");
            let kinds: Vec<_> = result["rows"].as_array().unwrap().iter().collect();
            assert_eq!(kinds[1], &json!({"kind":"local","text":"b"}));
            assert_eq!(kinds[2], &json!({"kind":"remote","text":"x"}));
            let same = change("a\n", "a");
            assert_eq!(same["summary"], "Both texts have the same lines.");
            assert_eq!(same["rows"], json!([]));
        });
    }

    #[test]
    fn every_line_is_listed_or_counted_once() {
        // Far apart and close changes, at both ends too.
        let mut a: Vec<String> = (0..200).map(|n| format!("line {}", n % 7)).collect();
        let mut b = a.clone();
        for n in [0, 1, 50, 53, 57, 120, 199] {
            a[n] = format!("here {n}");
        }
        b.insert(90, "there".into());
        b.remove(150);
        let listed = rows(&(a.join("\n") + "\n"), &(b.join("\n") + "\n"));
        for (mark, lines) in [('-', &a), ('+', &b)] {
            let mut at = 0;
            for row in &listed {
                let (kind, text) = (row.chars().next().unwrap(), &row[1..]);
                if kind == '@' {
                    at += text.rsplit(' ').next().unwrap().parse::<usize>().unwrap();
                } else if kind == ' ' || kind == mark {
                    assert_eq!(text, lines[at], "{mark} line {at}");
                    at += 1;
                }
            }
            assert_eq!(at, lines.len());
        }
    }

    #[test]
    fn line_breaks_alone_are_explained_and_long_or_unreadable_notes_stay_quick() {
        let result = english(Some("\u{feff}a\r\nb".into()), Some("a\nb\n".into())).unwrap();
        assert_eq!(result["rows"], json!([]));
        assert!(result["summary"].as_str().unwrap().contains("line breaks"));
        assert!(compare(&None, &Some("a".into())).is_none());
        assert!(compare(&Some(vec![0x93, 0xfa]), &Some("a".into())).is_none());

        let long = |word: &str| {
            (0..60_000)
                .map(|n| format!("{word} {n}\n"))
                .collect::<String>()
        };
        let started = std::time::Instant::now();
        let listed = rows(&long("a"), &long("b"));
        assert!(started.elapsed().as_secs() < 5);
        assert_eq!(listed.len(), MAX_ROWS + 1);
        assert_eq!(listed[MAX_ROWS], "@The rest is not shown.");
    }
}
