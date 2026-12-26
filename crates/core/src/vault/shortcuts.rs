use super::*;
use regex::Regex;
use std::sync::LazyLock;

impl Vault {
    // Older vaults already have a private state database. No metadata is added to Markdown.
    pub(super) fn upgrade_state(db: &Connection) -> Result<()> {
        if db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))? < 2 {
            db.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS bookmarks(path TEXT PRIMARY KEY);
                 PRAGMA user_version=2;
                 COMMIT;",
            )?;
        }
        Ok(())
    }

    pub(super) fn move_bookmarks(&self, from: &str, to: &str) -> Result<()> {
        // Use a literal prefix, including when a name contains SQL wildcard characters.
        self.db.execute(
            "UPDATE OR REPLACE bookmarks SET path=?2 || substr(path,length(?1)+1)
             WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'",
            params![from, to],
        )?;
        Ok(())
    }

    pub(super) fn shortcuts(&self, op: &str, request: &Value) -> Result<Value> {
        match op {
            "bookmarks" | "setBookmark" => {
                if op == "setBookmark" {
                    let _lock = self.lock()?;
                    let path = field(request, "path")?;
                    ensure!(note_path(path), t("Select a Markdown file."));
                    if request["enabled"]
                        .as_bool()
                        .context(t("Invalid bookmark setting."))?
                    {
                        ensure!(self.locate(path, false)?.is_file(), t("Note not found."));
                        self.db
                            .execute("INSERT OR IGNORE INTO bookmarks VALUES(?)", [path])?;
                    } else {
                        self.db
                            .execute("DELETE FROM bookmarks WHERE path=?", [path])?;
                    }
                }
                let mut query = self
                    .db
                    .prepare("SELECT path FROM bookmarks ORDER BY rowid")?;
                let mut entries = Vec::new();
                for path in query.query_map([], |row| row.get::<_, String>(0))? {
                    let path = path?;
                    if self.locate(&path, false).is_ok_and(|p| p.is_file()) {
                        entries.push(path);
                    }
                }
                Ok(json!(entries))
            }
            "templateList" => {
                let all = self.files(true)?;
                let templates = all
                    .iter()
                    .filter(|name| {
                        name.split_once('/').is_some_and(|(dir, _)| {
                            dir.eq_ignore_ascii_case("Templates") || dir == "テンプレート"
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(if templates.is_empty() {
                    json!(all)
                } else {
                    json!(templates)
                })
            }
            "dailyNote" | "templateText" => {
                // The native client supplies local calendar values, independent of the server time zone.
                let date = field(request, "date")?;
                ensure!(
                    date.len() == 10
                        && self
                            .db
                            .query_row("SELECT date(?1, '+0 days') IS ?1", [date], |r| r
                                .get::<_, bool>(0))?,
                    t("Invalid date.")
                );
                if op == "dailyNote" {
                    let path = format!("{date}.md");
                    let _lock = self.lock()?;
                    if !self.locate(&path, false)?.try_exists()? {
                        ensure!(
                            !self.has_unresolved_changes(&path)?,
                            t("Check drafts or sync conflicts first.")
                        );
                        self.commit(&path, "", Some(&[]), true)?;
                    }
                    return self.note(&path);
                }
                let time = field(request, "time")?;
                ensure!(
                    time.len() == 5
                        && time < "24:00"
                        && self
                            .db
                            .query_row("SELECT strftime('%H:%M',?1) IS ?1", [time], |r| r
                                .get::<_, bool>(0))?,
                    t("Invalid time.")
                );
                let title = field(request, "title")?;
                ensure!(title.len() <= 1024, t("File name too long."));
                let note = self.note(field(request, "path")?)?;
                let text = expand_template(field(&note, "text")?, title, date, time)?;
                Ok(json!({"text":text}))
            }
            _ => unreachable!(),
        }
    }
}

fn expand_template(source: &str, title: &str, date: &str, time: &str) -> Result<String> {
    // Expand the saved template once. Neither inserted values nor unknown expressions are evaluated.
    static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\{\{(title|date|time)(?::((?:YYYY|MM|DD|HH|mm|[-/:., _年月日時分])+))?\}\}")
            .unwrap()
    });
    let mut out = String::with_capacity(source.len());
    let mut offset = 0;
    for token in VARIABLE.captures_iter(source) {
        let full = token.get(0).unwrap();
        out.push_str(&source[offset..full.start()]);
        match (&token[1], token.get(2)) {
            ("title", None) => out.push_str(title),
            ("date", None) => out.push_str(date),
            ("time", None) => out.push_str(time),
            ("date" | "time", Some(pattern)) => out.push_str(
                &pattern
                    .as_str()
                    .replace("YYYY", &date[..4])
                    .replace("MM", &date[5..7])
                    .replace("DD", &date[8..])
                    .replace("HH", &time[..2])
                    .replace("mm", &time[3..]),
            ),
            _ => out.push_str(full.as_str()),
        }
        ensure!(out.len() <= MAX_FILE, t("File too large."));
        offset = full.end();
    }
    out.push_str(&source[offset..]);
    ensure!(out.len() <= MAX_FILE, t("File too large."));
    Ok(out)
}
