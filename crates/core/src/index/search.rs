//! Literal search uses the existing ranked FTS path. Explicit operators and grouped
//! terms share one matcher across vaults, desktop editors and mobile clients.
use super::*;
use regex::{Regex, RegexBuilder};
use std::{cell::OnceCell, ops::Range};

#[derive(Debug)]
pub(super) enum Field {
    File,
    Path,
    Content,
    Line,
    Section,
    Block,
    Tag,
    Task(Option<bool>),
    Property(String),
}

impl Field {
    fn named(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "file" => Self::File,
            "path" => Self::Path,
            "content" => Self::Content,
            "line" => Self::Line,
            "section" => Self::Section,
            "block" => Self::Block,
            "tag" => Self::Tag,
            "task" => Self::Task(None),
            "task-todo" => Self::Task(Some(false)),
            "task-done" => Self::Task(Some(true)),
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub(super) enum Expression {
    Term(Regex, Option<String>),
    Mentions {
        path: String,
        names: Regex,
        filter: Option<String>,
    },
    Scope(Field, Box<Expression>),
    Not(Box<Expression>),
    All(Vec<Expression>),
    Any(Vec<Expression>),
}

fn pattern(value: &str, literal: bool) -> Result<Expression> {
    let source = if literal {
        regex::escape(value)
    } else {
        value.to_string()
    };
    let regex = RegexBuilder::new(&source)
        .case_insensitive(true)
        .size_limit(1024 * 1024)
        .dfa_size_limit(512 * 1024)
        .build()
        .map_err(|_| anyhow::anyhow!(t("Invalid search expression.")))?;
    Ok(Expression::Term(regex, literal.then(|| value.to_string())))
}

struct Parser<'a> {
    input: &'a str,
    count: usize,
}

impl Parser<'_> {
    fn expr(&mut self, depth: u32) -> Result<Expression> {
        let mut disjunction = vec![];
        let mut terms = vec![];
        loop {
            self.input = self.input.trim_start();
            if self.input.is_empty() || self.input.starts_with(')') {
                break;
            }
            if !terms.is_empty()
                && self
                    .input
                    .strip_prefix("OR")
                    .is_some_and(|s| s.starts_with(char::is_whitespace) && !s.trim().is_empty())
            {
                self.input = &self.input[2..];
                disjunction.push(Self::all(std::mem::take(&mut terms)));
            }
            terms.push(self.atom(depth)?);
        }
        if disjunction.is_empty() {
            return Ok(Self::all(terms));
        }
        disjunction.push(Self::all(terms));
        Ok(Expression::Any(disjunction))
    }

    fn all(mut terms: Vec<Expression>) -> Expression {
        if terms.len() == 1 {
            terms.remove(0)
        } else {
            Expression::All(terms)
        }
    }

    fn atom(&mut self, depth: u32) -> Result<Expression> {
        self.input = self.input.trim_start();
        self.count += 1;
        ensure!(
            self.count <= 96 && depth <= 12,
            t("Invalid search expression.")
        );
        if let Some(rest) = self.input.strip_prefix('-')
            && !rest.is_empty()
            && !rest.starts_with(char::is_whitespace)
            && !rest.starts_with(')')
        {
            self.input = rest;
            return Ok(Expression::Not(Box::new(self.atom(depth + 1)?)));
        }
        if let Some(rest) = self.input.strip_prefix('(') {
            self.input = rest;
            let sub = self.expr(depth + 1)?;
            if let Some(tail) = self.input.strip_prefix(')') {
                self.input = tail;
            }
            return Ok(sub);
        }
        if let Some(rest) = self.input.strip_prefix('[')
            && !rest.starts_with('[')
            && let Some((field, after)) = rest.split_once(']')
            && !field.trim().is_empty()
        {
            let (name, raw) = field.split_once(':').unwrap_or((field, ""));
            self.input = raw;
            let inner = self.expr(depth + 1)?;
            self.input = after;
            return Ok(Expression::Scope(
                Field::Property(key(name.trim())),
                Box::new(inner),
            ));
        }
        if let Some((name, rest)) = self.input.split_once(':')
            && let Some(field) = Field::named(name)
        {
            self.input = rest;
            let sub = if rest.is_empty()
                || rest.starts_with(')')
                || rest.starts_with(char::is_whitespace)
            {
                Expression::All(vec![])
            } else {
                self.atom(depth + 1)?
            };
            return Ok(Expression::Scope(field, Box::new(sub)));
        }
        if let Some(quote @ ('"' | '/')) = self.input.chars().next() {
            let mut escaped = false;
            for (i, c) in self.input.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                    continue;
                }
                if c == '\\' {
                    escaped = true;
                    continue;
                }
                if c == quote
                    && self.input[i + 1..]
                        .chars()
                        .next()
                        .is_none_or(|ch| ch == ')' || ch.is_whitespace())
                {
                    let content = &self.input[1..i];
                    self.input = &self.input[i + 1..];
                    if quote == '/' {
                        return pattern(&content.replace("\\/", "/"), false);
                    }
                    return pattern(&content.replace("\\\"", "\"").replace("\\\\", "\\"), true);
                }
            }
        }
        let next = self
            .input
            .find(|c: char| c == ')' || c.is_whitespace())
            .unwrap_or(self.input.len());
        let term = &self.input[..next];
        self.input = &self.input[next..];
        pattern(term, true)
    }
}

pub(super) fn parse(input: &str) -> Result<Option<Expression>> {
    if !input.contains(char::is_whitespace)
        && !input.starts_with(['(', '[', '-', '"', '/'])
        && !input
            .split_once(':')
            .is_some_and(|(field, _)| Field::named(field).is_some())
    {
        return Ok(None);
    }
    let mut parser = Parser { input, count: 0 };
    let expr = parser.expr(0)?;
    // Literal punctuation, including half-typed operators, remains searchable.
    if !parser.input.is_empty()
        || matches!(&expr,Expression::All(v) if v.is_empty())
        || matches!(&expr,Expression::Term(_,Some(literal)) if input==literal)
    {
        return Ok(None);
    }
    Ok(Some(expr))
}

struct Note<'a> {
    path: &'a str,
    text: &'a str,
    parsed: OnceCell<markdown::Document>,
    properties: OnceCell<Vec<markdown::metadata::Property>>,
}
impl Note<'_> {
    fn document(&self) -> &markdown::Document {
        self.parsed
            .get_or_init(|| markdown::parse_at(self.text, Some(self.path)))
    }
    fn fields(&self) -> &[markdown::metadata::Property] {
        self.properties
            .get_or_init(|| markdown::metadata::properties(self.text))
    }
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Note,
    Text(&'a str, usize),
    Tag(&'a str, usize, usize),
    Property(&'a markdown::metadata::Property),
}

// An empty range means a name, property or negative match with no selection.
type Match = Option<Range<usize>>;

pub(super) fn phrase(literal: &str) -> String {
    format!("\"{}\"", literal.replace('"', "\"\""))
}

pub(super) fn literal(query: &str) -> Result<Regex> {
    Ok(RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build()?)
}

fn value_matches(text: &str, expected: &str) -> Option<bool> {
    let (op, operand) = ["<=", ">=", "<", ">", "="]
        .iter()
        .find_map(|op| expected.strip_prefix(op).map(|v| (*op, v)))?;
    let compare = |order: std::cmp::Ordering| match op {
        "<" => order.is_lt(),
        ">" => order.is_gt(),
        "<=" => order.is_le(),
        ">=" => order.is_ge(),
        _ => order.is_eq(),
    };
    if let Ok(target) = operand.parse::<f64>() {
        return Some(
            text.parse::<f64>()
                .ok()
                .and_then(|n| n.partial_cmp(&target))
                .is_some_and(compare),
        );
    }
    Some(compare(key(text).cmp(&key(operand))))
}

impl Expression {
    fn matches<'a>(&self, note: &'a Note<'a>, scope: Scope<'a>) -> Match {
        match self {
            Self::Mentions { path, names, .. } => {
                if note.path == path || !names.is_match(note.text) {
                    None
                } else {
                    markdown::mention(note.text, names)
                }
            }
            Self::Term(regex, literal) => {
                let locate = |text: &str, at: usize| {
                    regex
                        .find(text)
                        .map(|found| at + found.start()..at + found.end())
                };
                match scope {
                    Scope::Note => {
                        locate(note.text, 0).or_else(|| regex.is_match(note.path).then_some(0..0))
                    }
                    Scope::Text(s, i) => locate(s, i),
                    Scope::Tag(label, start, end) => {
                        let ok = if let Some(s) = literal {
                            let expected = key(s.trim_start_matches('#'));
                            let tag = key(label);
                            tag == expected
                                || tag
                                    .strip_prefix(&expected)
                                    .is_some_and(|s| s.starts_with('/'))
                        } else {
                            regex.is_match(label)
                        };
                        ok.then_some(start..end)
                    }
                    Scope::Property(p) => {
                        let ok = if let Some(s) = literal {
                            if s == "null" {
                                p.empty
                            } else {
                                p.values().any(|v| {
                                    value_matches(v, s).unwrap_or_else(|| regex.is_match(v))
                                })
                            }
                        } else {
                            p.values().any(|v| regex.is_match(v))
                        };
                        if !ok {
                            return None;
                        }
                        let raw = &note.text[p.range.clone()];
                        let skip = raw.find(':').map_or(0, |i| i + 1);
                        locate(&raw[skip..], p.range.start + skip)
                            .or(Some(p.range.start..p.range.start + skip))
                    }
                }
            }
            Self::All(terms) => {
                let mut hit = 0..0;
                for term in terms {
                    let next = term.matches(note, scope)?;
                    if hit.is_empty() {
                        hit = next;
                    }
                }
                Some(hit)
            }
            Self::Any(terms) => terms.iter().find_map(|q| q.matches(note, scope)),
            Self::Not(inner) => inner.matches(note, scope).is_none().then_some(0..0),
            Self::Scope(field, inner) => {
                let in_text =
                    |text: &'a str, offset: usize| inner.matches(note, Scope::Text(text, offset));
                match field {
                    Field::File => in_text(note.path.rsplit('/').next()?, 0).map(|_| 0..0),
                    Field::Path => in_text(note.path, 0).map(|_| 0..0),
                    Field::Content => in_text(note.text, 0),
                    Field::Property(name) => note
                        .fields()
                        .iter()
                        .filter(|p| key(&p.name) == *name)
                        .find_map(|p| {
                            inner.matches(note, Scope::Property(p)).map(|m| {
                                if m.is_empty() {
                                    p.range.start..p.range.start + p.name.len()
                                } else {
                                    m
                                }
                            })
                        }),
                    Field::Tag => tags::in_note(note.text, note.document(), note.fields())
                        .find_map(|(name, range)| {
                            inner
                                .matches(note, Scope::Tag(name, range.start, range.end))
                                .map(|m| if m.is_empty() { range } else { m })
                        }),
                    Field::Task(done) => note
                        .document()
                        .spans
                        .iter()
                        .filter(|s| {
                            s.kind == "task"
                                && done.is_none_or(|d| {
                                    d == (note.text.as_bytes()[s.start + 1] != b' ')
                                })
                        })
                        .find_map(|s| {
                            let line = note.text[s.end..].split('\n').next()?;
                            in_text(line, s.end)
                                .map(|m| if m.is_empty() { s.start..s.end } else { m })
                        }),
                    Field::Line | Field::Block => {
                        let separator = if matches!(field, Field::Line) {
                            "\n"
                        } else {
                            "\n\n"
                        };
                        let mut pos = 0;
                        note.text.split(separator).find_map(|line| {
                            let hit = in_text(line, pos);
                            pos += line.len() + separator.len();
                            hit
                        })
                    }
                    Field::Section => {
                        let mut pos = 0;
                        note.document()
                            .headings
                            .iter()
                            .map(|h| h.start)
                            .chain([note.text.len()])
                            .find_map(|end| {
                                let hit = (pos != end)
                                    .then(|| in_text(&note.text[pos..end], pos))
                                    .flatten();
                                pos = end;
                                hit
                            })
                    }
                }
            }
        }
    }

    // Use only necessary conditions. A missing term in one OR branch must not
    // suppress matches in another, and property values can be YAML-escaped.
    fn required_phrases(&self, phrases: &mut Vec<String>) {
        match self {
            Self::Mentions {
                filter: Some(filter),
                ..
            } => phrases.push(filter.clone()),
            Self::All(clauses) => {
                for clause in clauses {
                    clause.required_phrases(phrases);
                }
            }
            Self::Scope(Field::Tag | Field::Property(_), _) => {}
            Self::Scope(field, inner) => {
                if let Field::Task(state) = field {
                    phrases.push(
                        match state {
                            Some(false) => "body : \"[ ]\"",
                            Some(true) => "body : \"[x]\"",
                            None => "(body : \"[ ]\" OR body : \"[x]\")",
                        }
                        .to_owned(),
                    );
                }
                inner.required_phrases(phrases);
            }
            Self::Term(_, Some(s)) if s.chars().nth(2).is_some() => phrases.push(phrase(s)),
            _ => {}
        }
    }

    fn required_tag(&self) -> Option<String> {
        match self {
            Self::All(clauses) => clauses.iter().find_map(Self::required_tag),
            Self::Scope(Field::Tag, term) => match term.as_ref() {
                Self::Term(_, Some(s)) => Some(key(s.trim_start_matches('#'))),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn search(
        &self,
        db: &Connection,
        query: &str,
        mut rowid: i64,
        limit: usize,
        paged: bool,
    ) -> Result<Value> {
        let tag = self.required_tag();
        // When all the typed words occur together, navigate to the entire
        // phrase even if the first word also occurs earlier in the note.
        let together = match self {
            Self::All(terms) if terms.iter().all(|t| matches!(t, Self::Term(_, Some(_)))) => {
                Some(literal(query)?)
            }
            _ => None,
        };
        let sql = if tag.is_some() {
            "SELECT docs.rowid,docs.path,docs.body FROM tags JOIN files ON files.path=tags.path
             JOIN docs ON docs.rowid=files.rowid WHERE tags.name=?2 AND files.rowid>?1 ORDER BY files.rowid"
        } else {
            "SELECT rowid,path,body FROM docs WHERE rowid>?1 ORDER BY rowid"
        };
        let mut phrases = Vec::new();
        if tag.is_none() {
            self.required_phrases(&mut phrases);
        }
        let (sql, filter) = if phrases.is_empty() {
            (sql, tag)
        } else {
            (
                "SELECT rowid,path,body FROM docs WHERE rowid>?1 AND docs MATCH ?2 ORDER BY rowid",
                Some(phrases.join(" AND ")),
            )
        };
        let mut stmt = db.prepare(sql)?;
        let mut rows = if let Some(filter) = filter {
            stmt.query(params![rowid, filter])?
        } else {
            stmt.query([rowid])?
        };
        let mut out = Vec::with_capacity(limit);
        let mut more = false;
        while let Some(row) = rows.next()? {
            let path = row.get_ref(1)?.as_str()?;
            let text = row.get_ref(2)?.as_str()?;
            let note = Note {
                path,
                text,
                parsed: OnceCell::new(),
                properties: OnceCell::new(),
            };
            if let Some(location) = self.matches(&note, Scope::Note) {
                if out.len() == limit {
                    more = true;
                    break;
                }
                rowid = row.get(0)?;
                let hit = together
                    .as_ref()
                    .and_then(|phrase| phrase.find(text).map(|m| m.range()));
                out.push(result(path, text, hit.or(Some(location))));
                if !paged && out.len() == limit {
                    break;
                }
            }
        }
        if !paged {
            return Ok(Value::Array(out));
        }
        let next = more
            .then(|| serde_json::to_string(&(query, 4, "", rowid)))
            .transpose()?;
        Ok(json!({"items":out,"next":next}))
    }
}

pub(super) fn result(path: &str, text: &str, location: Match) -> Value {
    let place = location.clone().filter(|r| !r.is_empty());
    let [lead, name, tail] = markdown::found(text, place);
    let snippet = format!("{lead}{name}{tail}");
    let mut item = json!({"path":path,"snippet":snippet,"lead":lead,"name":name,"tail":tail});
    if let Some(r) = location.filter(|r| !r.is_empty())
        && let Some(hit) = text.get(r.clone())
    {
        item["matchStart"] = json!(r.start);
        item["matchEnd"] = json!(r.end);
        if hit.len() <= 4096 {
            item["matchText"] = json!(hit);
        }
    }
    item
}
