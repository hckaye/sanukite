//! Names for notes that a person started without choosing one.
use super::*;
use crate::markdown::emphasis;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

/// Long enough for a sentence, short enough for a list of notes and for the path limits of Windows.
const LONGEST: usize = 60;
/// Most file systems keep 255 bytes for a name. The rest is for " 2", ".md" and temporary names.
const MOST_BYTES: usize = 200;
/// Marks the draft of a note without a name. The time of its last change follows.
const NEW: &str = "new-";
/// A client finishes a note that rests for 30 seconds. An older draft was left by an app that ended.
const LEFT_BEHIND: u128 = 60_000;
/// The unnamed notes that this process has open, by the private folder of their Vault.
static OPEN: Mutex<BTreeMap<PathBuf, HashSet<String>>> = Mutex::new(BTreeMap::new());

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis())
}

impl Vault {
    /// Why no file or folder can take this path, so that a client can say it beside the field.
    pub(super) fn name_problem(&self, path: &str, from: Option<&str>) -> Option<String> {
        const REFUSED: [char; 9] = ['\\', ':', '*', '?', '"', '<', '>', '|', '\0'];
        for part in path.split('/') {
            let name = part.strip_suffix(".md").unwrap_or(part);
            if name.is_empty() {
                return Some(t("Enter a name.").into());
            }
            if let Some(refused) = part.chars().find(|c| REFUSED.contains(c)) {
                return Some(tr!("A name cannot contain “{0}”.", refused));
            }
            if name.starts_with('.') || name.ends_with('.') {
                return Some(t("A name cannot begin or end with a period.").into());
            }
            if !safe_component(part) {
                return Some(tr!("“{0}” cannot be a name.", name));
            }
        }
        if from == Some(path) {
            return None;
        }
        match self.walk(path, true) {
            _ if self.root.join(path).symlink_metadata().is_ok() => {
                Some(t("That name is already in use.").into())
            }
            Ok(_) => None,
            Err(problem) => Some(crate::plain(problem).to_string()),
        }
    }
}

/// The first line that can name the note, and whether the person has gone on to another line.
pub(crate) fn title(text: &str) -> (Option<String>, bool) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let mut front = 0;
    if lines.next().is_some_and(|line| line.trim_end() == "---") {
        // Properties that are still being written do not name a note.
        front = lines
            .position(|line| matches!(line.trim_end(), "---" | "..."))
            .map_or(usize::MAX, |at| at + 2);
    }
    for line in text.split_inclusive('\n').skip(front) {
        let name = plain(line.trim());
        if !name.is_empty() {
            return (Some(name), line.ends_with('\n'));
        }
    }
    (None, false)
}

/// What a line says, without its Markdown and without characters that some system refuses.
fn plain(line: &str) -> String {
    static CALLOUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:>\s*)*\[![^\]]*\][-+]?").unwrap());
    static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[a-z][a-z+]*://").unwrap());
    let line = CALLOUT.replace(line, "");
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_WIKILINKS;
    let (mut said, mut picture) = (String::new(), 0);
    let read = emphasis::readable(&line);
    for event in Parser::new_ext(&read, options).into_offset_iter() {
        let (event, _) = emphasis::original(&line, &read, event);
        match event {
            Event::Start(Tag::Image { .. }) => picture += 1,
            Event::End(TagEnd::Image) => picture -= 1,
            Event::Text(value) | Event::Code(value) if picture == 0 => said.push_str(&value),
            _ => (),
        }
    }
    let said = SCHEME.replace_all(&said, "").replace("==", "");
    let chars: Vec<char> = said.chars().collect();
    let digit = |at: Option<usize>| {
        at.and_then(|at| chars.get(at))
            .is_some_and(char::is_ascii_digit)
    };
    let mut name = String::new();
    for (at, c) in chars.iter().copied().enumerate() {
        match c {
            // A date or a time stays readable.
            '/' | ':' if digit(at.checked_sub(1)) && digit(Some(at + 1)) => name.push('-'),
            // The last five would end or split a link to the note.
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => {
                name.push(' ')
            }
            c if c.is_control()
                || matches!(c, '\u{200b}' | '\u{feff}' | '\u{202a}'..='\u{202e}') =>
            {
                name.push(' ')
            }
            c => name.push(c),
        }
    }
    let name = key_spaces(&name);
    let name = shorten(&name);
    name.trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_owned()
}
fn key_spaces(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let name: String = name.nfc().collect();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn shorten(name: &str) -> &str {
    let mut end = name.len();
    if let Some((at, _)) = name.char_indices().nth(LONGEST) {
        end = at;
    }
    while end > MOST_BYTES || !name.is_char_boundary(end) {
        end = name.floor_char_boundary(end.min(MOST_BYTES + 1) - 1);
    }
    if end == name.len() {
        return name;
    }
    // Prefer the end of a word or a clause over the middle of one.
    let half = name.char_indices().nth(LONGEST / 2).map_or(0, |(at, _)| at);
    let stop = |c: char| c.is_whitespace() || "。、，．！？…」』）,;.!?".contains(c);
    let cut = &name[..end];
    let cut = match cut.rfind(stop) {
        _ if name[end..].starts_with(stop) => cut,
        Some(at) if at >= half => &cut[..at],
        _ => cut,
    };
    // An emoji or an accented letter that was cut keeps no loose part.
    cut.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '、' | ',' | ';')
    })
}

impl Vault {
    /// Keeps a note that has no name yet. The text stays a draft of the provisional path until its
    /// first line is finished or the person leaves the note. Then the file gets its name, once.
    /// The version in the reply is empty while there is no file.
    pub fn save_new(&self, path: &str, text: &str, finished: bool) -> Result<Value> {
        ensure!(note_path(path), t("Select a Markdown file."));
        ensure!(
            !text.contains('\0'),
            t("The note contains invalid characters.")
        );
        let _guard = self.lock()?;
        let waiting = || Ok(json!({"path":path,"text":text,"version":""}));
        if text.trim().is_empty() {
            // A note without text needs no file and no recovery.
            self.forget_new(path)?;
            return waiting();
        }
        self.draft_new(path, text)?;
        let (name, ended) = title(text);
        if !finished && (name.is_none() || !ended) {
            return waiting();
        }
        let name = name.unwrap_or_else(|| t("Untitled").to_owned());
        let named = self.unused_name(path, &name)?;
        let saved = self.save_locked(&named, "", text);
        // The draft of the provisional path stays until the file exists.
        self.forget_new(if saved.is_ok() { path } else { &named })?;
        saved
    }
    /// The draft of a note that has no file and no name.
    pub(super) fn draft_new(&self, path: &str, text: &str) -> Result<()> {
        self.draft(path, "", text)?;
        self.db.execute(
            "UPDATE drafts SET id=? WHERE path=? AND version=''",
            params![format!("{NEW}{:013}-{}", now(), id()), path],
        )?;
        let mut open = OPEN.lock().unwrap_or_else(|open| open.into_inner());
        open.entry(self.state.clone())
            .or_default()
            .insert(path.to_owned());
        Ok(())
    }
    fn forget_new(&self, path: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM drafts WHERE path=? AND version=''", [path])?;
        let mut open = OPEN.lock().unwrap_or_else(|open| open.into_inner());
        if let Some(paths) = open.get_mut(&self.state) {
            paths.remove(path);
        }
        Ok(())
    }
    /// The unnamed note that is being written holds nothing back and needs no review.
    pub(crate) fn unnamed_drafts(&self) -> Result<i64> {
        let open = OPEN.lock().unwrap_or_else(|open| open.into_inner());
        let mut count = 0;
        for path in open.get(&self.state).into_iter().flatten() {
            let mut own = self
                .db
                .prepare_cached("SELECT 1 FROM drafts WHERE path=? AND version=''")?;
            count += i64::from(own.exists([path])?);
        }
        Ok(count)
    }
    /// Names the notes whose app ended before their first line was finished.
    pub(super) fn finish_left_behind(&self) -> Result<()> {
        let left = {
            let mut old = self
                .db
                .prepare("SELECT path,body FROM drafts WHERE version='' AND id>=?1 AND id<?2")?;
            let limit = format!("{NEW}{:013}", now().saturating_sub(LEFT_BEHIND));
            old.query_map([NEW, &limit], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(String, String)>>>()?
        };
        for (path, text) in left {
            let open = OPEN.lock().unwrap_or_else(|open| open.into_inner());
            let writing = open
                .get(&self.state)
                .is_some_and(|paths| paths.contains(&path));
            drop(open);
            if !writing {
                self.save_new(&path, &text, true)?;
            }
        }
        Ok(())
    }
    /// The first of "name", "name 2", … that no other note answers to, in any folder, so that a
    /// short link to an existing note keeps its meaning.
    fn unused_name(&self, provisional: &str, name: &str) -> Result<String> {
        let folder = provisional.rfind('/').map_or("", |at| &provisional[..=at]);
        // Refuses a folder that cannot hold a new note.
        let place = self.locate(provisional, true)?;
        let mut taken = HashSet::new();
        if let Some(place) = place.parent().filter(|place| place.is_dir()) {
            for entry in fs::read_dir(place)? {
                taken.insert(key(&entry?.file_name().to_string_lossy()));
            }
        }
        let index = self.index_db().ok();
        for count in 1..100_000 {
            let name = match count {
                1 => name.to_owned(),
                _ => format!("{name} {count}"),
            };
            let path = format!("{folder}{name}.md");
            let known =
                |db| Self::resolve_key(db, &key(&name)).is_ok_and(|found| !found.is_empty());
            if portable(&path)
                && !taken.contains(&key(&format!("{name}.md")))
                && !index.as_ref().is_some_and(known)
                && !self.has_unresolved_changes(&path)?
                && Self::tracked_body(&self.db, &path).ok().flatten().is_none()
            {
                return Ok(path);
            }
        }
        bail!(t("That name is already in use."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_what_the_first_line_says() {
        for (line, name) in [
            ("# 会議メモ", "会議メモ"),
            ("- [ ] **牛乳**を買う #買い物", "牛乳を買う 買い物"),
            ("[[仕事/会議|明日の会議]]について", "明日の会議について"),
            ("[料金](https://example.com/a)と`code`", "料金とcode"),
            ("2026/12/31 10:30 出発", "2026-12-31 10-30 出発"),
            ("費用: 往復/片道?", "費用 往復 片道"),
            ("https://example.com/a?b=1", "example.com a b=1"),
            ("> [!note] 前提", "前提"),
            ("...", ""),
            ("---", ""),
            ("![[pixel.png]]", ""),
            ("```rust", ""),
            ("==大事==な~~古い~~話", "大事な古い話"),
            ("  Notes  on   \"names\". ", "Notes on names"),
        ] {
            assert_eq!(plain(line.trim()), name, "{line}");
        }
    }
    #[test]
    fn a_long_line_ends_at_a_word_or_a_clause() {
        let line = "昨日の打ち合わせで決まったことを忘れないうちに書いておくと、来週の準備が楽になると思うので、担当と期限も一緒にまとめておきたい、できれば今日中に";
        assert_eq!(
            plain(line),
            "昨日の打ち合わせで決まったことを忘れないうちに書いておくと、来週の準備が楽になると思うので"
        );
        assert!(plain(&"あ".repeat(500)).chars().count() == 60);
        assert!(plain(&"👨‍👩‍👧‍👦".repeat(40)).len() <= MOST_BYTES);
        assert_eq!(plain(&"word ".repeat(30)).chars().count(), 59);
    }
    #[test]
    fn the_first_usable_line_counts_once_it_is_finished() {
        assert_eq!(title(""), (None, false));
        assert_eq!(title("# "), (None, false));
        assert_eq!(title("旅"), (Some("旅".into()), false));
        assert_eq!(title("旅\r\n"), (Some("旅".into()), true));
        assert_eq!(title("\n---\n\n旅\n本文"), (Some("旅".into()), true));
        assert_eq!(
            title("---\ntags: a\n---\n# 旅\n"),
            (Some("旅".into()), true)
        );
        assert_eq!(title("---\ntags: a\n"), (None, false));
    }
}
