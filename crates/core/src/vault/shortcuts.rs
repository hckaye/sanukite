use super::*;
use regex::Regex;
use std::sync::LazyLock;

const DATE_FORMATS: [&str; 4] = [
    "YYYY-MM-DD",
    "YYYYMMDD",
    "YYYY/MM/YYYY-MM-DD",
    "YYYY年MM月DD日",
];

impl Vault {
    // Older vaults already have a private state database. No metadata is added to Markdown.
    pub(super) fn upgrade_state(db: &Connection, found: i32) -> rusqlite::Result<()> {
        if found < 1 {
            db.execute_batch(include_str!("../state.sql"))?;
        }
        if found < 3 {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS bookmarks(path TEXT PRIMARY KEY);
                 CREATE TABLE IF NOT EXISTS note_options(name TEXT PRIMARY KEY,value TEXT NOT NULL);",
            )?;
        }
        db.execute_batch(include_str!("typing.sql"))?;
        db.execute_batch(include_str!("removed.sql"))
    }

    pub(crate) fn move_shortcuts(&self, from: &str, to: &str) -> Result<()> {
        // Use a literal prefix, including when a name contains SQL wildcard characters.
        let tx = writing(&self.db)?;
        tx.execute(
            "UPDATE OR REPLACE bookmarks SET path=?2 || substr(path,length(?1)+1)
             WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'",
            params![from, to],
        )?;
        tx.execute(
            "UPDATE note_options SET value=?2 || substr(value,length(?1)+1)
            WHERE name!='dateFormat' AND (value=?1 OR substr(value,1,length(?1)+1)=?1 || '/')",
            params![from, to],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn note_options(&self) -> Result<Value> {
        let mut values = json!({"dailyFolder":"","dailyTemplate":"","templateFolder":"","dateFormat":DATE_FORMATS[0]});
        let mut get = self.db.prepare("SELECT name,value FROM note_options")?;
        let mut rows = get.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(0)?.as_str()?;
            if values.get(name).is_some() {
                values[name] = json!(row.get_ref(1)?.as_str()?);
            }
        }
        Ok(values)
    }

    fn set_note_options(&self, request: &Value) -> Result<Value> {
        let _lock = self.lock()?;
        let saved = self.note_options()?;
        let tx = writing(&self.db)?;
        for name in [
            "dailyFolder",
            "dailyTemplate",
            "templateFolder",
            "dateFormat",
        ] {
            let value = field(request, name)?;
            // A saved folder that is gone does not hold back the others.
            if saved[name] == value {
                continue;
            }
            match name {
                "dateFormat" => ensure!(DATE_FORMATS.contains(&value), t("Invalid date format.")),
                _ if value.is_empty() => {}
                "dailyTemplate" => ensure!(
                    note_path(value) && self.locate(value, false)?.is_file(),
                    t("Note not found.")
                ),
                _ => ensure!(
                    self.walk_as(value, false, true)?.is_dir(),
                    t("Folder not found.")
                ),
            }
            tx.execute(
                "INSERT OR REPLACE INTO note_options VALUES(?,?)",
                params![name, value],
            )?;
        }
        tx.commit()?;
        self.note_options()
    }

    fn daily_note(&self, request: &Value, date: &str) -> Result<Value> {
        let _lock = self.lock()?;
        let options = self.note_options()?;
        let folder = field(&options, "dailyFolder")?;
        let pattern = field(&options, "dateFormat")?;
        ensure!(DATE_FORMATS.contains(&pattern), t("Invalid date format."));
        let mut path = format!("{}.md", format_date(pattern, date));
        if !folder.is_empty() {
            ensure!(
                self.walk_as(folder, false, true)?.is_dir(),
                t("Folder not found.")
            );
            path = format!("{folder}/{path}");
        }
        if !self.locate(&path, false)?.try_exists()? {
            ensure!(
                !self.has_unresolved_changes(&path)?,
                t("Check drafts or sync conflicts first.")
            );
            let template = field(&options, "dailyTemplate")?;
            let body = if template.is_empty() {
                String::new()
            } else {
                let title = path[..path.len() - 3].rsplit('/').next().unwrap();
                self.render_template(template, title, date, field(request, "time")?)?
            };
            self.commit(&path, "", Some(body.as_bytes()), true)?;
        }
        self.note(&path)
    }

    fn render_template(&self, path: &str, title: &str, date: &str, time: &str) -> Result<String> {
        ensure!(
            time.len() == 5
                && time < "24:00"
                && self
                    .db
                    .query_row("SELECT strftime('%H:%M',?1) IS ?1", [time], |r| r
                        .get::<_, bool>(0))?,
            t("Invalid time.")
        );
        ensure!(title.len() <= 1024, t("File name too long."));
        let note = self.note(path)?;
        expand_template(field(&note, "text")?, title, date, time)
    }

    pub(super) fn shortcuts(&self, op: &str, request: &Value) -> Result<Value> {
        match op {
            "noteOptions" => self.note_options(),
            "setNoteOptions" => self.set_note_options(request),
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
                let options = self.note_options()?;
                let root = field(&options, "templateFolder")?;
                if !root.is_empty() {
                    let prefix = format!("{root}/");
                    return Ok(json!(
                        all.iter()
                            .filter(|name| name.starts_with(&prefix))
                            .collect::<Vec<_>>()
                    ));
                }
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
                    return self.daily_note(request, date);
                }
                let text = self.render_template(
                    field(request, "path")?,
                    field(request, "title")?,
                    date,
                    field(request, "time")?,
                )?;
                Ok(json!({"text":text}))
            }
            _ => unreachable!(),
        }
    }
}

fn format_date(pattern: &str, date: &str) -> String {
    pattern
        .replace("YYYY", &date[..4])
        .replace("MM", &date[5..7])
        .replace("DD", &date[8..])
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
                &format_date(pattern.as_str(), date)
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
