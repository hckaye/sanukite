//! The order of notes and folders in every client: as people read names, not as bytes. Numbers
//! count as numbers, and capital letters stand beside small ones.
use super::*;
use std::{cmp::Ordering, iter::Peekable, str::Chars};

fn number(chars: &mut Peekable<Chars>) -> (usize, String) {
    let mut digits = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        digits.push(c);
    }
    let value = digits.trim_start_matches('0').to_owned();
    (digits.len(), value)
}

/// Compares two paths. A folder's own entries stay together.
pub fn compare(a: &str, b: &str) -> Ordering {
    // The ending of a note is no part of its name: "milk" stands before "milk 2".
    let name = |path: &'_ str| {
        path.len()
            - if path.to_lowercase().ends_with(".md") {
                3
            } else {
                0
            }
    };
    let (mut x, mut y) = (
        a[..name(a)].chars().peekable(),
        b[..name(b)].chars().peekable(),
    );
    let mut zeros = Ordering::Equal;
    loop {
        let (Some(&c), Some(&d)) = (x.peek(), y.peek()) else {
            // What a folder holds stands before a note with the name of the folder.
            let note = |path: &str, end: usize| end < path.len();
            match (x.peek(), y.peek()) {
                (None, Some('/')) if note(a, name(a)) => return Ordering::Greater,
                (Some('/'), None) if note(b, name(b)) => return Ordering::Less,
                _ => (),
            }
            let rest = x.peek().is_some().cmp(&y.peek().is_some());
            // Two names that read the same still have one order.
            return rest.then(zeros).then_with(|| a.cmp(b));
        };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let ((long, m), (other, n)) = (number(&mut x), number(&mut y));
            let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
            if order.is_ne() {
                return order;
            }
            zeros = zeros.then(long.cmp(&other));
            continue;
        }
        x.next();
        y.next();
        if c == d {
            continue;
        }
        match (c, d) {
            ('/', _) => return Ordering::Less,
            (_, '/') => return Ordering::Greater,
            _ => (),
        }
        let order = c.to_lowercase().cmp(d.to_lowercase());
        if order.is_ne() {
            return order;
        }
    }
}

impl Vault {
    /// The notes in the order a client asks for: "name", "nameDescending" or "changed" with the
    /// latest first.
    pub(super) fn ordered_files(&self, notes_only: bool, sort: Option<&str>) -> Result<Value> {
        let mut files = self.listing(notes_only)?.files;
        files.sort_by(|a, b| compare(&a.path, &b.path));
        match sort {
            None | Some("name") => (),
            Some("nameDescending") => files.reverse(),
            Some("changed") => {
                let time = |stamp: &str| -> u128 {
                    let nanos = stamp.split(':').next().unwrap_or_default();
                    nanos.parse().unwrap_or(0)
                };
                files.sort_by_key(|file| std::cmp::Reverse(time(&file.stamp)));
            }
            Some(other) => bail!(tr!("Unsupported action: {0}", other)),
        }
        Ok(json!(
            files.into_iter().map(|file| file.path).collect::<Vec<_>>()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::compare;

    #[test]
    fn names_follow_each_other_as_people_read_them() {
        let expected = [
            "日誌/2026-12-9.md",
            "日誌/2026-12-10.md",
            "日誌/2026-12-010.md",
            "日誌 2/a.md",
            "日誌2.md",
        ];
        let mut names = expected.to_vec();
        names.reverse();
        names.sort_by(|a, b| compare(a, b));
        assert_eq!(names, expected);
        let mut names = vec!["note 10", "b", "Note 2", "C", "a", "note 2", "note"];
        names.sort_by(|a, b| compare(a, b));
        assert_eq!(
            names,
            ["a", "b", "C", "note", "Note 2", "note 2", "note 10"]
        );
        let long = "9".repeat(60);
        assert!(compare(&long, &format!("1{long}")).is_lt());
        assert!(compare("same", "same").is_eq());
        assert!(compare("milk.md", "milk 2.md").is_lt());
        assert!(compare("milk/a.md", "milk.md").is_lt());
    }
}
