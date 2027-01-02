use super::*;
use base64::Engine;
use gtk::gdk_pixbuf::{PixbufLoader, prelude::PixbufLoaderExt};
use sanukite::markdown;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Source,
    Live,
    Read,
    Split,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => t("Source"),
            Self::Live => t("Live preview"),
            Self::Read => t("Reading view"),
            Self::Split => t("Split view"),
        }
    }
    pub fn action(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Live => "live",
            Self::Read => "read",
            Self::Split => "split",
        }
    }
    pub fn for_action(action: &str) -> Option<Self> {
        [Self::Source, Self::Live, Self::Read, Self::Split]
            .into_iter()
            .find(|mode| mode.action() == action)
    }
    pub fn shows_reader(self) -> bool {
        matches!(self, Self::Read | Self::Split)
    }
}

struct Style {
    tag: &'static str,
    start: i32,
    end: i32,
}

#[derive(Clone)]
pub(crate) struct Link {
    start: i32,
    end: i32,
    pub target: String,
    pub image: bool,
    pub note_embed: bool,
    /// The width that the source asks for, as in `![[a.png|300]]`.
    pub width: Option<i32>,
    /// It stands in a table.
    framed: bool,
}

/// A picture that was read for the reading view.
pub(crate) struct Photo {
    texture: gdk::Texture,
    size: (i32, i32),
    /// The length and the time of its file.
    stamp: Option<Stamp>,
    fresh: bool,
}
type Stamp = (u64, std::time::SystemTime);

#[derive(Clone, PartialEq, Deserialize)]
pub(crate) struct EmbeddedNote {
    target: String,
    path: String,
    text: String,
    truncated: bool,
}

impl EmbeddedNote {
    fn words(&self) -> String {
        let more = if self.truncated { "…" } else { "" };
        format!("{}{more}", self.text.trim_end())
    }

    fn show(
        &self,
        reader: &gtk::TextView,
        link: &Link,
        ink: embed::Ink,
        room: i32,
        drawn: impl Fn(&markdown::Formula) -> Option<Drawing>,
        follow: impl Fn(Way) + Clone + 'static,
    ) {
        let block = gtk::Box::new(Vertical, 3);
        block.add_css_class("note-embed");
        let open = button("", &self.path);
        speak_as(&open, &self.target);
        let title = caption(&self.target);
        title.add_css_class("heading");
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.set_max_width_chars(24);
        open.set_child(Some(&title));
        let target = self.target.clone();
        let title = follow.clone();
        open.connect_clicked(move |_| title(Way::Note(target.clone())));
        block.append(&open);
        let space = embed::Room {
            view: reader,
            width: room,
        };
        let (text, ways, pages) =
            embed::markup(&self.words(), &self.path, ink, true, Some(space), &drawn);
        let body = gtk::Label::new(None);
        body.set_markup(&text);
        let holder = canvas::Words::new(&body);
        holder.show(&text, embed::places(&body.text(), pages));
        let path = self.path.clone();
        body.connect_activate_link(move |_, link| {
            match link.parse().ok().and_then(|n: usize| ways.get(n)) {
                // A heading of the note that the card shows.
                Some(Way::Note(target)) if target.starts_with('#') => {
                    follow(Way::Note(format!(
                        "{}{target}",
                        explorer::note_title(&path)
                    )));
                }
                Some(way) => follow(way.clone()),
                None => {}
            }
            glib::Propagation::Stop
        });
        body.set_max_width_chars(50);
        body.set_xalign(0.);
        body.set_wrap(true);
        body.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        body.set_selectable(true);
        block.append(&holder);
        link.preview(&reader.buffer(), |iter| {
            let anchor = reader.buffer().create_child_anchor(iter);
            reader.add_child_at_anchor(&block, &anchor);
        });
    }
}

impl Link {
    // Both kinds of preview replace a single character. Link, task and search
    // positions in the read-only buffer still refer to the original source.
    fn preview(&self, buffer: &gtk::TextBuffer, replace: impl FnOnce(&mut gtk::TextIter)) {
        cover(buffer, self.start, self.end, replace);
    }
}

fn cover(buffer: &gtk::TextBuffer, start: i32, end: i32, replace: impl FnOnce(&mut gtk::TextIter)) {
    let mut at = buffer.iter_at_offset(start);
    buffer.delete(&mut at, &mut buffer.iter_at_offset(start + 1));
    replace(&mut at);
    buffer.apply_tag_by_name("covered", &buffer.iter_at_offset(start), &at);
    buffer.apply_tag_by_name("preview-tail", &at, &buffer.iter_at_offset(end));
}

#[derive(Clone, PartialEq)]
enum InlineAction {
    Task(i32),
    Link(i32),
    /// A link in a drawn table.
    Cell(Way),
}

/// A press on a link in the text that opens it, unless it becomes a drag or a double click. Until
/// that is clear the text looks as if nobody had touched it.
pub(crate) struct Press {
    version: u64,
    link: i32,
    /// The caret and the other end of the selection before the press.
    place: (i32, i32),
    /// Nothing tells yet that it is more than a click.
    click: bool,
}

/// How long a click on a link waits for a second one, in milliseconds.
const SECOND_CLICK: u64 = 250;
/// What opens a link when no second click comes.
type Opening = Rc<RefCell<Option<glib::SourceId>>>;

/// A picture, a file or a note that stands in the text.
struct Named {
    start: i32,
    end: i32,
    name: (i32, i32),
    /// None for what is never shown in its place, such as a sound.
    target: Option<String>,
}

/// A heading as the outline shows it.
pub(crate) struct Heading {
    pub title: String,
    pub level: u8,
    pub start: i32,
}

#[derive(Default)]
pub(crate) struct Presentation {
    generation: u64,
    styles: Vec<Style>,
    tasks: Vec<(i32, i32)>,
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
    web: Vec<(i32, i32, String)>,
    // Only the reader has these. The editor keeps the indentation of the source.
    reading: Vec<Style>,
    // Only the editor has these: the marks of quotes and code blocks, on the lines that the
    // caret is not on.
    marks: Vec<Style>,
    // Quotes and code blocks look the same on every line of them, also where the caret is.
    frames: Vec<Style>,
    // Only the editor has these: the look of callouts, also on the line of the caret.
    tints: Vec<Style>,
    // Only the editor has these: how deep a list item stands and where its next row begins.
    lists: Vec<Style>,
    tables: Vec<(i32, i32, markdown::Table)>,
    // The part of the source that makes a table, and where its cells begin in it.
    grids: Vec<(String, Vec<Vec<i32>>)>,
    // Where the name of a character stands, and which one it is.
    signs: Vec<(i32, i32, char)>,
    math: Vec<(i32, i32, markdown::Formula)>,
    pub callouts: Vec<crate::reader::Area>,
    pub folds: Vec<folds::Fold>,
    // Whole lines that hold nothing but a comment. A reader does not see them.
    pub empty: Vec<(i32, i32)>,
    // Pictures, files and notes in the text, and the part of the source that names them.
    embeds: Vec<Named>,
    // The end of the name of a picture that cannot be shown, and why.
    pub lost: Vec<(i32, i32, String)>,
    // The length of the text that all of this belongs to.
    length: i32,
    // The colour of the callout whose title comes next.
    tone: usize,
    visible: Option<(i32, i32)>,
    // The lines of the selection, and the marker of a list item that the caret touches.
    // Then which pictures and formulas it touches.
    active: Option<(i32, i32, i32, i64)>,
}

// Sparse UTF-8 checkpoints bound each conversion to about 256 bytes. A 1 MiB
// note needs ~64 KiB of temporary indices instead of a 4 MiB per-byte table.
struct Offsets<'a> {
    text: &'a str,
    anchors: Vec<(usize, i32)>,
}
impl<'a> Offsets<'a> {
    const STEP: usize = 256;
    fn new(text: &'a str) -> Self {
        let mut anchors = Vec::with_capacity(text.len() / Self::STEP + 1);
        let (mut prev, mut count) = (0, 0);
        for target in (0..=text.len()).step_by(Self::STEP) {
            let byte = text.floor_char_boundary(target);
            count += text[prev..byte].chars().count() as i32;
            anchors.push((byte, count));
            prev = byte;
        }
        Self { text, anchors }
    }
    fn at(&self, byte: usize) -> i32 {
        let (anchor, base) = self.anchors[byte / Self::STEP];
        base + self.text[anchor..byte].chars().count() as i32
    }
}

// Only syntax confirmed by the shared parser receives display tags. GTK indices
// count Unicode scalars. Keep the original UTF-8 bytes solely for inspecting delimiters.
impl Presentation {
    /// What the note links to, each once.
    fn targets(&self) -> Vec<&str> {
        let mut seen = std::collections::HashSet::new();
        let all = self.links.iter().map(|link| link.target.as_str());
        all.filter(|target| seen.insert(*target)).take(70).collect()
    }
    fn mark_missing(&mut self, targets: &std::collections::HashSet<String>) {
        self.styles.retain(|style| style.tag != "missing");
        for link in &self.links {
            if targets.contains(&link.target) {
                self.styles.push(Style {
                    tag: "missing",
                    start: link.start,
                    end: link.end,
                });
            }
        }
        self.styles.sort_by_key(|style| style.start);
    }
    /// Puts the name of what cannot be shown in the place of its source. `lost` has the targets
    /// that were asked for, and why nothing came.
    fn name_embeds(&mut self, lost: &std::collections::HashMap<String, String>) {
        self.styles
            .retain(|style| !matches!(style.tag, "around" | "name"));
        self.lost.clear();
        for embed in &self.embeds {
            let why = embed.target.as_ref().map(|target| lost.get(target));
            if matches!(why, Some(None)) {
                continue;
            }
            if let Some(why) = why.flatten().filter(|why| !why.is_empty()) {
                self.lost.push((embed.start, embed.name.1, why.clone()));
            }
            for (tag, start, end) in [
                ("around", embed.start, embed.name.0),
                ("name", embed.name.0, embed.name.1),
                ("around", embed.name.1, embed.end),
            ] {
                if start < end {
                    self.styles.push(Style { tag, start, end });
                }
            }
        }
        self.styles.sort_by_key(|style| style.start);
    }
    /// What tells apart which pictures and formulas between other words the caret or the
    /// selection touches. Those show their source.
    fn touched(&self, from: i32, to: i32) -> i64 {
        let first = self.links.partition_point(|link| link.end < from);
        let links = self.links[first..]
            .iter()
            .take_while(|link| link.start <= to);
        let links = links.filter(|link| link.image).map(|link| link.start);
        let first = self.math.partition_point(|math| math.1 < from);
        let math = self.math[first..].iter().take_while(|math| math.0 <= to);
        let folds = self.folds.iter().filter(|fold| fold.touches(from, to));
        let first = self.signs.partition_point(|sign| sign.1 < from);
        let signs = self.signs[first..].iter().take_while(|sign| sign.0 <= to);
        links
            .chain(math.map(|math| math.0))
            .chain(folds.map(|fold| fold.title))
            .chain(signs.map(|sign| sign.0))
            .fold(0, |all, start| all * 31 + i64::from(start) + 1)
    }
    /// Whether a place is in code, in the properties at the top or in a table.
    fn literal(&self, at: i32) -> bool {
        let framed = |s: &Style| match s.tag {
            "properties" => s.start <= at && at <= s.end,
            "block" | "listing" => s.start < at && at <= s.end,
            _ => false,
        };
        self.frames.iter().any(framed)
            || (self.styles.iter()).any(|s| s.tag == "code" && s.start < at && at < s.end)
            || self.tables.iter().any(|t| t.0 <= at && at <= t.1)
    }
    // Where the bullet or the box begins that the caret touches, or -1.
    fn marker_at(&self, caret: i32) -> i32 {
        let after = self.styles.partition_point(|s| s.start <= caret + 2);
        let near = self.styles[..after].iter().rev().take(8);
        near.filter(|s| matches!(s.tag, "dot" | "box"))
            .find(|s| {
                let lead = if s.tag == "box" { 2 } else { 0 };
                caret >= s.start - lead && caret <= s.end
            })
            .map_or(-1, |s| s.start)
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// How long the text was when it was parsed.
    pub fn length(&self) -> i32 {
        self.length
    }
    /// What is no prose between two places: code, formulas, tags, and the signs and names that
    /// only Markdown needs. The places can lie inside of each other.
    pub fn no_prose(&self, from: i32, to: i32) -> Vec<(i32, i32)> {
        let first = |list: &[Style]| list.partition_point(|s| s.start < from).saturating_sub(12);
        let names = |tag: &str| matches!(tag, "property" | "footnote");
        let marks = |tag: &str| matches!(tag, "syntax" | "code" | "task");
        let styles = &self.styles[first(&self.styles)..];
        let styles = styles.iter().filter(|s| marks(s.tag));
        let reading = self.reading[first(&self.reading)..].iter();
        // A block can begin far above.
        let blocks = self.frames.iter().filter(|s| s.tag == "block");
        let near = |s: &&Style| s.start < to;
        let places = (styles.take_while(near))
            .chain(reading.take_while(near).filter(|s| names(s.tag)))
            .chain(blocks.take_while(near))
            .map(|s| (s.start, s.end));
        let math = self.math.iter().map(|m| (m.0, m.1));
        let all = places.chain(math.take_while(|m| m.0 < to));
        all.filter(|place| place.1 > from).collect()
    }
    /// The links, pictures and addresses between two places.
    pub fn link_places(&self, from: i32, to: i32) -> Vec<(i32, i32)> {
        let links = self.links.iter().map(|link| (link.start, link.end));
        let web = self.web.iter().map(|web| (web.0, web.1));
        let near = |place: &(i32, i32)| place.0 < to;
        let all = links.take_while(near).chain(web.take_while(near));
        all.filter(|place| place.1 > from).collect()
    }
    /// The properties at the top of the note.
    pub fn properties(&self) -> Option<(i32, i32)> {
        let top = self.frames.iter().find(|s| s.tag == "properties");
        top.map(|s| (s.start, s.end))
    }
    pub fn parse(source: &str, path: &str, generation: u64) -> Self {
        let doc = markdown::layout_at(source, Some(path));
        let offsets = Offsets::new(source);
        let mut view = Self {
            generation,
            styles: Vec::with_capacity(doc.spans.len()),
            ..Default::default()
        };
        let covered = |at: usize| doc.tables.iter().any(|t| (t.start..t.end).contains(&at));
        for range in doc.hidden.iter().filter(|r| !covered(r.start)) {
            view.reading.push(Style {
                tag: "syntax",
                start: offsets.at(range.start),
                end: offsets.at(range.end),
            });
        }
        view.length = offsets.at(source.len());
        for range in doc.comments.iter().filter(|r| !covered(r.start)) {
            let (start, end) = (offsets.at(range.start), offsets.at(range.end));
            if source[..range.start].ends_with('\n') || range.start == 0 && end > start {
                view.empty.push((start, end));
            }
            view.reading.push(Style {
                tag: "syntax",
                start,
                end,
            });
        }
        let mut names = std::collections::HashMap::<&str, usize>::new();
        for fold in &doc.folds {
            let above = &source[..fold.start - 1];
            let line = above.rfind('\n').map_or(0, |i| i + 1);
            let name = above[line..].trim();
            let count = names.entry(name).or_default();
            *count += 1;
            let end = offsets.at(fold.end);
            view.folds.push(folds::Fold {
                title: offsets.at(line),
                start: offsets.at(fold.start),
                end,
                last: end - i32::from(source[..fold.end].ends_with('\n')),
                closed: fold.closed,
                key: (name.to_owned(), *count),
            });
        }
        let insets = insets(source, &doc.spans);
        let inset = |at: usize| {
            let after = insets.partition_point(|inset| inset.start <= at);
            let near = after.checked_sub(1).map(|index| &insets[index]);
            near.filter(|inset| at < inset.end)
        };
        for part in &insets {
            let (start, end) = (offsets.at(part.start), offsets.at(part.end));
            view.lists.push(Style {
                tag: INSETS[part.depth.clamp(1, INSETS.len()) - 1],
                start,
                end,
            });
            view.reading.push(Style {
                tag: "continued",
                start,
                end,
            });
        }
        for sign in &doc.entities {
            let mut letters = sign.text.chars();
            if let (Some(letter), None) = (letters.next(), letters.next())
                && !letter.is_control()
            {
                let start = offsets.at(sign.start);
                view.signs.push((start, offsets.at(sign.end), letter));
                view.reading.push(Style {
                    tag: "syntax",
                    start: start + 1,
                    end: offsets.at(sign.end),
                });
            }
        }
        let blocks: Vec<_> = doc
            .spans
            .iter()
            .filter(|s| s.kind == "block")
            .map(|s| s.start..s.end)
            .collect();
        for range in &doc.hidden {
            // One range can hold the mark of a quote and the fence after it.
            let after = blocks.partition_point(|b| b.start < range.end);
            if after > 0 && range.start < blocks[after - 1].end {
                let listed = inset(blocks[after - 1].start);
                let first = listed.map_or(blocks[after - 1].start, |inset| {
                    inset.start.min(blocks[after - 1].start)
                });
                let start = range.start.max(first);
                view.marks.push(Style {
                    // Its fences show while the caret is anywhere in the block, and so do the
                    // spaces that place it below an item.
                    tag: if listed.is_some() || source[start..range.end].starts_with(['`', '~']) {
                        "fences"
                    } else {
                        "syntax"
                    },
                    start: offsets.at(start),
                    end: offsets.at(range.end),
                });
            }
        }
        // Backslashes and tags of HTML that say how the words between them look.
        for range in doc.hidden.iter().filter(|r| !covered(r.start)) {
            let after = blocks.partition_point(|b| b.start <= range.start);
            if after > 0 && range.end <= blocks[after - 1].end {
                continue;
            }
            if let Some(at) = source[range.clone()].find(['\\', '<']) {
                let (start, end) = (offsets.at(range.start + at), offsets.at(range.end));
                view.style("syntax", start, end);
            }
        }
        // The marks of the title of a callout, and those of a footnote.
        let titles = doc.spans.iter().filter(|s| s.kind == "callout-title");
        let notes = doc.spans.iter().filter(|s| s.kind == "footnote");
        let lines = titles.map(|s| {
            let start = source[..s.start].rfind('\n').map_or(0, |i| i + 1);
            let lead = source[start..].trim_start_matches([' ', '\t', '>']);
            let end = source[s.end..]
                .find('\n')
                .map_or(source.len(), |i| s.end + i);
            source.len() - lead.len()..end
        });
        for part in lines.chain(notes.map(|s| s.start..s.end)) {
            let first = doc.hidden.partition_point(|r| r.end <= part.start);
            let inside = doc.hidden[first..].iter().take_while(|r| r.end <= part.end);
            for range in inside {
                // One range can hold the mark of the quote and that of the title.
                view.marks.push(Style {
                    tag: "syntax",
                    start: offsets.at(range.start.max(part.start)),
                    end: offsets.at(range.end),
                });
            }
        }
        // The properties at the top of a note are no code, though they stand in a block.
        let top = doc.spans.iter().find(|s| s.kind == "properties");
        let top = top.map(|s| s.start..s.end);
        if let Some(top) = &top {
            let text = &source[top.clone()];
            let first = text.find('\n').map_or(text.len(), |i| i + 1);
            let last = text.rfind('\n').map_or(0, |i| i + 1);
            for (a, b) in [(0, first), (last, text.len())] {
                for list in [&mut view.marks, &mut view.reading] {
                    list.push(Style {
                        tag: "fence",
                        start: offsets.at(top.start + a),
                        end: offsets.at((top.start + b + usize::from(a > 0)).min(source.len())),
                    });
                }
            }
        }
        // The ends of the quotes around the current place.
        let mut quotes: Vec<usize> = vec![];
        for span in doc.spans {
            if top.as_ref().is_some_and(|top| top.start == span.start)
                && matches!(span.kind.as_str(), "block" | "code")
            {
                continue;
            }
            if span.kind == "quote" {
                quotes.retain(|end| *end > span.start);
                quotes.push(span.end);
                let start = inset(span.start).map_or(span.start, |i| i.start.min(span.start));
                view.quote(&offsets, &span, quotes.len(), start);
            } else if span.kind == "code" && blocks.iter().any(|b| b.start == span.start) {
                // The text of a whole block, which has no delimiters of its own here.
                view.frames.push(Style {
                    tag: "listing",
                    start: offsets.at(span.start),
                    end: offsets.at(span.end),
                });
            } else if span.kind == "continued" && inset(span.start).is_some() {
                // The whole quote or block has this margin.
            } else {
                view.span(&offsets, span);
            }
        }
        // Its ground begins with the spaces in front of the first fence.
        for part in &insets {
            let start = offsets.at(part.start);
            for tag in ["block", "listing"] {
                let mut frames = view.frames.iter_mut();
                let frame = frames.find(|s| s.tag == tag && s.start >= start);
                if let Some(frame) = frame.filter(|s| s.start < offsets.at(part.end)) {
                    let lead = &source[part.start..];
                    if lead.trim_start().starts_with(['`', '~']) {
                        frame.start = start;
                    }
                }
            }
        }
        let embeds: Vec<_> = (doc.embeds.into_iter())
            .filter(|embed| !covered(embed.start))
            .collect();
        // A list item can begin on the line of its indentation.
        view.reading.sort_by_key(|s| s.start);
        view.frames.sort_by_key(|s| s.start);
        for style in &view.reading {
            let Style { tag, start, end } = *style;
            if matches!(tag, "footnote" | "titlecase") {
                view.marks.push(Style { tag, start, end });
            } else if matches!(tag, "property" | "comment")
                || tag.starts_with("callout-")
                || INNER.contains(&tag)
                || TITLES.contains(&tag)
            {
                view.tints.push(Style { tag, start, end });
            }
        }
        // Those of code came first, wherever they stand.
        view.tints.sort_by_key(|s| s.start);
        view.marks.sort_by_key(|s| s.start);
        view.lists.sort_by_key(|s| s.start);
        view.grids = doc
            .tables
            .iter()
            .map(|t| {
                let start = offsets.at(t.start);
                let cells = t.rows.iter().map(|row| {
                    let place = |cell: &markdown::Cell| offsets.at(cell.end) - start;
                    row.iter().map(place).collect()
                });
                (source[t.start..t.end].to_owned(), cells.collect())
            })
            .collect();
        view.tables = doc
            .tables
            .into_iter()
            .map(|t| (offsets.at(t.start), offsets.at(t.end), t))
            .collect();
        view.math = doc
            .math
            .into_iter()
            .map(|m| (offsets.at(m.start), offsets.at(m.end), m))
            .collect();
        view.headings = doc
            .headings
            .into_iter()
            .take(outline::MOST)
            .map(|h| Heading {
                title: h.plain,
                level: h.level,
                start: offsets.at(h.start),
            })
            .collect();
        view.links = doc
            .links
            .into_iter()
            .map(|link| Link {
                start: offsets.at(link.start),
                end: offsets.at(link.end),
                note_embed: link.wiki
                    && source[link.start..link.end].starts_with("![[")
                    && !is_file(&link.target)
                    && loader_for(&kind_of(&link.target)).is_none(),
                width: picture_width(&source[link.start..link.end]),
                framed: {
                    let at = offsets.at(link.start);
                    let after = view.tables.partition_point(|t| t.0 <= at);
                    after > 0 && at < view.tables[after - 1].1
                },
                target: link.target,
                image: source[link.start..link.end].starts_with('!'),
            })
            .collect();
        view.web = doc
            .web
            .into_iter()
            .map(|web| (offsets.at(web.start), offsets.at(web.end), web.address))
            .collect();
        view.embeds = embeds
            .iter()
            .map(|embed| {
                let start = offsets.at(embed.start);
                let link = view.links.binary_search_by_key(&start, |link| link.start);
                let link = link.ok().map(|index| &view.links[index]);
                let shown = link.filter(|link| live::drawable(link));
                Named {
                    start,
                    end: offsets.at(embed.end),
                    name: (offsets.at(embed.name.start), offsets.at(embed.name.end)),
                    target: shown.map(|link| link.target.clone()),
                }
            })
            .collect();
        view.styles.sort_unstable_by_key(|m| m.start);
        view.name_embeds(&Default::default());
        view
    }
    fn style(&mut self, tag: &'static str, start: i32, end: i32) {
        if start < end {
            self.styles.push(Style { tag, start, end });
        }
    }
    /// The first line of a list item. However many spaces the source has for a level, each level
    /// is as wide as in the reading view: three steps, of which one is half as wide as the text is
    /// high. A wrapped line begins below the text.
    fn item(&mut self, offsets: &Offsets<'_>, at: usize, level: usize) {
        let source = offsets.text;
        let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
        let line = source[start..].lines().next().unwrap_or_default();
        let text = line.trim_start_matches([' ', '\t']);
        let lead = line.len() - text.len();
        // Spaces inside a quote follow its marks and stay as they are.
        let marker = match text.split(' ').next().unwrap_or_default() {
            "-" | "*" | "+" => match text.get(2..5) {
                Some("[ ]" | "[x]" | "[X]") => 3,
                _ => 1,
            },
            number if number.ends_with(['.', ')']) => number.len(),
            _ => return,
        };
        let spaces = match level {
            1 => 4,
            _ => ((lead + level / 2 - 1) / (level - 1)).clamp(1, DEPTHS.len()),
        };
        self.lists.push(Style {
            tag: DEPTHS[spaces - 1],
            start: offsets.at(start),
            end: offsets.at(start + lead),
        });
        self.lists.push(Style {
            tag: HANGS[(lead * 3 / spaces + marker - 1).min(HANGS.len() - 1)],
            start: offsets.at(start),
            end: offsets.at(start + line.len()),
        });
        if line[..lead].contains('\t') {
            self.reading.push(Style {
                tag: "tabless",
                start: offsets.at(start),
                end: offsets.at(start + line.len()),
            });
        }
        self.reading.push(Style {
            tag: HANGS[marker.min(HANGS.len()) - 1],
            start: offsets.at(start),
            end: offsets.at(start + line.len()),
        });
    }
    fn quote(
        &mut self,
        offsets: &Offsets<'_>,
        span: &markdown::Span,
        depth: usize,
        outside: usize,
    ) {
        let text = &offsets.text[span.start..span.end];
        // A quote inside a quote begins after the marks of the outer one. The line takes its
        // margin from its first character.
        let line = offsets.text[..span.start].rfind('\n').map_or(0, |i| i + 1);
        let marks = &offsets.text[line..span.start];
        let first = if marks.trim_matches([' ', '\t', '>']).is_empty() {
            line
        } else {
            span.start
        };
        self.frames.push(Style {
            tag: QUOTES[(depth - 1).min(QUOTES.len() - 1)],
            start: offsets.at(first),
            end: offsets.at(span.start + text.trim_end().len()),
        });
        if depth > 1 {
            // The outermost quote has the marks of all.
            return;
        }
        let mut at = outside;
        for line in offsets.text[outside..span.end].split_inclusive('\n') {
            let lead = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
            if let Some(last) = line[..lead].rfind('>') {
                let end = last + 1 + usize::from(line[last + 1..].starts_with(' '));
                self.marks.push(Style {
                    tag: "syntax",
                    start: offsets.at(at),
                    end: offsets.at(at + end),
                });
            }
            at += line.len();
        }
    }
    fn span(&mut self, offsets: &Offsets<'_>, span: markdown::Span) {
        let source = offsets.text;
        let (a, b) = (span.start, span.end);
        let (start, end) = (offsets.at(a), offsets.at(b));
        let raw = &source[a..b];
        let kind = span.kind.as_str();
        let tag = match kind {
            s if s.starts_with("heading") => {
                let trimmed = raw.trim_start_matches('#');
                if trimmed.starts_with([' ', '\t']) {
                    let n = (raw.len() - trimmed.len()) as i32;
                    self.style("syntax", start, start + n + 1);
                }
                match s {
                    "heading1" => "title",
                    "heading2" => "head",
                    "heading3" => "third",
                    _ => "bold",
                }
            }
            "task" if matches!(raw, "[ ]" | "[x]" | "[X]") => {
                if a >= 2
                    && source.as_bytes()[a - 1] == b' '
                    && b"-*+".contains(&source.as_bytes()[a - 2])
                {
                    self.style("lead", start - 2, start);
                }
                self.tasks.push((start, end));
                "box"
            }
            "link" => {
                if raw.starts_with('!') {
                    return;
                }
                if raw.starts_with("[[") && raw.ends_with("]]") {
                    let skip = raw
                        .find('|')
                        .map(|i| offsets.at(a + i) + 1)
                        .unwrap_or(start + 2);
                    self.style("syntax", start, skip);
                    self.style("syntax", end - 2, end);
                } else if raw.starts_with('<') && raw.ends_with('>') {
                    self.style("syntax", start, start + 1);
                    self.style("syntax", end - 1, end);
                } else if raw.starts_with('[')
                    && raw.ends_with(')')
                    && let Some(i) = raw.find("](")
                {
                    self.style("syntax", start, start + 1);
                    self.style("syntax", offsets.at(a + i), end);
                }
                "ref"
            }
            "strong" | "italic" | "strike" | "code" | "mark" | "underline" => {
                let n = match kind {
                    // Tags of HTML are among the hidden parts of the source.
                    _ if raw.starts_with('<') => 0,
                    "code" => (raw.len() - raw.trim_start_matches(char::from(96)).len()) as i32,
                    "italic" => 1,
                    _ => 2,
                };
                if end - start > n * 2 {
                    self.style("syntax", start, start + n);
                    self.style("syntax", end - n, end);
                }
                match kind {
                    "code" => "code",
                    "italic" => "italic",
                    "strike" => "strike",
                    "mark" => "mark",
                    "underline" => "underline",
                    _ => "bold",
                }
            }
            "tag" => "task",
            "bullet" => "dot",
            "rule" => "line",
            "block" => {
                // A block that is still written has no last fence. The empty lines at its end are
                // part of it.
                let fence = raw.trim_start_matches(['`', '~']);
                let fence = &raw[..raw.len() - fence.len()];
                let last = raw.rsplit('\n').next().unwrap_or_default();
                let last = last.trim_matches([' ', '\t', '>']);
                let closed = raw.contains('\n')
                    && last.starts_with(fence)
                    && last.trim_matches(['`', '~']).is_empty();
                let end = if fence.len() > 2 && !closed && source[b..].trim().is_empty() {
                    offsets.at(source.len())
                } else {
                    end
                };
                return self.frames.push(Style {
                    tag: "block",
                    start,
                    end,
                });
            }
            "properties" => {
                return self.frames.push(Style {
                    tag: "properties",
                    start,
                    end,
                });
            }
            "footnote" | "continued" | "property" | "comment" | "titlecase" => {
                let tag = match kind {
                    "footnote" => "footnote",
                    "continued" => "continued",
                    "comment" => "comment",
                    "titlecase" => "titlecase",
                    _ => "property",
                };
                return self.reading.push(Style { tag, start, end });
            }
            "callout-title" => {
                let tag = TITLES[self.tone];
                return self.reading.push(Style { tag, start, end });
            }
            s if s.starts_with("callout-") => {
                if let Some(tone) = CALLOUTS.iter().position(|(tag, ..)| *tag == s) {
                    self.tone = tone;
                    let tag = CALLOUTS[tone].0;
                    self.reading.push(Style { tag, start, end });
                    let around = self.callouts.iter().filter(|a| a.1 > start).count();
                    for tag in INNER.iter().take(around) {
                        self.reading.push(Style { tag, start, end });
                    }
                    self.callouts.push((start, end, tone));
                }
                return;
            }
            s if s.starts_with("code-") => {
                if let Some((tag, ..)) = CODE.iter().find(|(tag, ..)| *tag == s) {
                    self.reading.push(Style { tag, start, end });
                    self.tints.push(Style { tag, start, end });
                }
                return;
            }
            _ => {
                let depth = kind.strip_prefix("item").and_then(|n| n.parse().ok());
                if let Some(level) = depth
                    && let Some(&tag) = ITEMS.get(level - 1)
                {
                    self.reading.push(Style { tag, start, end });
                    self.item(offsets, a, level);
                }
                return;
            }
        };
        self.style(tag, start, end);
    }
}

const TAGS: &[&str] = &[
    "syntax",
    "fences",
    "tabless",
    "lead",
    "title",
    "head",
    "third",
    "ref",
    "missing",
    "bold",
    "strike",
    "italic",
    "underline",
    "code",
    "mark",
    "around",
    "name",
    "property",
    "comment",
    "titlecase",
    "fence",
    "task",
    "box",
    "dot",
    "line",
    "footnote",
    "item1",
    "item2",
    "item3",
    "item4",
    "item5",
    "item6",
    "continued",
    "code-keyword",
    "code-string",
    "code-comment",
    "code-number",
    "code-name",
    "code-added",
    "code-removed",
    "callout-blue",
    "callout-teal",
    "callout-green",
    "callout-orange",
    "callout-red",
    "callout-purple",
    "callout-gray",
    "inner1",
    "inner2",
    "inner3",
    "title-blue",
    "title-teal",
    "title-green",
    "title-orange",
    "title-red",
    "title-purple",
    "title-gray",
];
const INNER: [&str; 3] = ["inner1", "inner2", "inner3"];
const TITLES: [&str; 7] = [
    "title-blue",
    "title-teal",
    "title-green",
    "title-orange",
    "title-red",
    "title-purple",
    "title-gray",
];
/// The colours of callouts on a light and on a dark page. Every client uses the same ones.
pub const CALLOUTS: [(&str, &str, &str); 7] = [
    ("callout-blue", "#1d5a9e", "#92c1f5"),
    ("callout-teal", "#0b6b5e", "#7ed9c8"),
    ("callout-green", "#2b6a2b", "#a3d39c"),
    ("callout-orange", "#8f4300", "#f0b37e"),
    ("callout-red", "#b3261e", "#ff9d94"),
    ("callout-purple", "#8a2fa8", "#d6a5ef"),
    ("callout-gray", "#5c6763", "#9aa7a1"),
];
/// The colours of code on a light and on a dark page. Every client uses the same ones.
pub const CODE: [(&str, &str, &str); 7] = [
    ("code-keyword", "#8a2fa8", "#d6a5ef"),
    ("code-string", "#2b6a2b", "#a3d39c"),
    ("code-comment", "#5c6763", "#9aa7a1"),
    ("code-number", "#8f4300", "#f0b37e"),
    ("code-name", "#1d5a9e", "#92c1f5"),
    ("code-added", "#2b6a2b", "#a3d39c"),
    ("code-removed", "#b3261e", "#ff9d94"),
];
// These stay on a line when the caret comes to it.
const FRAMES: &[&str] = &[
    "quote1",
    "quote2",
    "quote3",
    "block",
    "properties",
    "listing",
];
pub(crate) const HANGS: [&str; 16] = [
    "hang1", "hang2", "hang3", "hang4", "hang5", "hang6", "hang7", "hang8", "hang9", "hang10",
    "hang11", "hang12", "hang13", "hang14", "hang15", "hang16",
];
pub(crate) const DEPTHS: [&str; 4] = ["depth1", "depth2", "depth3", "depth4"];
/// The margins of what stands below the text of a list item, by the depth of the item.
pub(crate) const INSETS: [&str; 6] = ["inset1", "inset2", "inset3", "inset4", "inset5", "inset6"];
const QUOTES: [&str; 3] = ["quote1", "quote2", "quote3"];
pub(crate) const ITEMS: [&str; 6] = ["item1", "item2", "item3", "item4", "item5", "item6"];

// A table keeps the order and the alignment of its columns. A wide one scrolls by itself.
/// The text of a cell for Pango. A link is a span of this colour, or one that a label follows.
pub(crate) fn cell_markup(cell: &markdown::Cell, link: Option<&str>, dark: bool) -> String {
    cell_words(cell, link, dark, &mut |_| None).0
}

/// The formulas in the text of a cell: the byte of the letter that keeps the room, and the picture.
pub(crate) type Signs = Vec<(u32, Drawing)>;
pub(crate) const SIGN: &str = "\u{fffc}";

/// The same with the letter of a picture for each formula that is drawn already.
pub(crate) fn cell_words(
    cell: &markdown::Cell,
    link: Option<&str>,
    dark: bool,
    formula: &mut dyn FnMut(&str) -> Option<Drawing>,
) -> (String, Signs) {
    let safe = |text: &str| glib::markup_escape_text(text).to_string();
    if cell.pieces.is_empty() {
        return (safe(cell.text.trim()), vec![]);
    }
    let (mut out, mut signs, mut at) = (String::new(), vec![], 0);
    for (index, piece) in cell.pieces.iter().enumerate() {
        let drawn = piece.look.contains(&"math").then(|| formula(&piece.text));
        let drawn = drawn.flatten();
        let words = if drawn.is_some() { SIGN } else { &piece.text };
        let mut text = safe(words);
        if let Some(page) = drawn.clone() {
            signs.push((at as u32, page));
        }
        at += words.len();
        for look in &piece.look {
            if *look == "math" || drawn.is_some() && *look == "code" {
                continue;
            }
            if *look == "mark" {
                text = format!("<span background=\"{}\">{text}</span>", embed::marker(dark));
                continue;
            }
            let name = match *look {
                "strong" => "b",
                "italic" => "i",
                "strike" => "s",
                "underline" => "u",
                _ => "tt",
            };
            text = format!("<{name}>{text}</{name}>");
        }
        if piece.target.is_some() || piece.web.is_some() {
            text = match link {
                Some(color) => {
                    format!("<span foreground=\"{color}\" underline=\"single\">{text}</span>")
                }
                None => format!("<a href=\"{index}\">{text}</a>"),
            };
        }
        out.push_str(&text);
    }
    (out, signs)
}

/// Keeps the room of each formula in the words.
pub(crate) fn sign_rooms(signs: &Signs) -> gtk::pango::AttrList {
    let list = gtk::pango::AttrList::new();
    let units = |n: f64| (n * f64::from(gtk::pango::SCALE)).round() as i32;
    for (byte, page) in signs {
        let (up, side) = (page.height - page.depth, page.width + 2.);
        let area = gtk::pango::Rectangle::new(0, -units(up), units(side), units(page.height));
        let mut room = gtk::pango::AttrShape::new(&area, &area);
        room.set_start_index(*byte);
        room.set_end_index(*byte + SIGN.len() as u32);
        list.insert(room);
    }
    list
}

/// Draws the formulas at their places in the words.
pub(crate) fn draw_signs(to: &gtk::Snapshot, layout: &gtk::pango::Layout, signs: &Signs) {
    let pixels = |n: i32| n as f32 / gtk::pango::SCALE as f32;
    for (byte, page) in signs {
        let mut line = layout.iter();
        while line
            .line_readonly()
            .is_some_and(|line| line.start_index() + line.length() <= *byte as i32)
            && line.next_line()
        {}
        let x = pixels(layout.index_to_pos(*byte as i32).x()) + 1.;
        let y = pixels(line.baseline()) - (page.height - page.depth) as f32;
        let (width, height) = (page.width as f32, page.height as f32);
        let area = gtk::graphene::Rect::new(x, y, width, height);
        to.append_texture(&page.texture, &area);
    }
}

/// A formula in a cell as the core takes it.
pub(crate) fn cell_formula(tex: &str) -> markdown::Formula {
    markdown::Formula {
        start: 0,
        end: 0,
        display: false,
        alone: false,
        heading: 0,
        tex: tex.to_owned(),
    }
}

/// A quote or a block of code below the text of a list item: whole lines, and how deep the item is.
struct Inset {
    start: usize,
    end: usize,
    depth: usize,
}

fn insets(source: &str, spans: &[markdown::Span]) -> Vec<Inset> {
    let mut found: Vec<Inset> = vec![];
    let mut items: Vec<(usize, usize)> = vec![];
    for span in spans {
        while items.last().is_some_and(|(end, _)| *end <= span.start) {
            items.pop();
        }
        if let Some(depth) = span.kind.strip_prefix("item") {
            items.push((span.end, depth.parse().unwrap_or(1)));
            continue;
        }
        let Some((_, depth)) = items.last() else {
            continue;
        };
        if !matches!(span.kind.as_str(), "quote" | "block")
            || found.last().is_some_and(|last| span.start < last.end)
        {
            continue;
        }
        let line = source[..span.start].rfind('\n').map_or(0, |i| i + 1);
        // After the marker of the item it is the next line that needs a margin.
        let start = if source[line..span.start]
            .trim_matches([' ', '\t'])
            .is_empty()
        {
            line
        } else {
            let next = source[span.start..span.end].find('\n');
            next.map_or(span.end, |i| span.start + i + 1)
        };
        if start < span.end {
            let end = span.end;
            let depth = *depth;
            found.push(Inset { start, end, depth });
        }
    }
    found
}

/// The picture that a cell holds and nothing else, with the width that its source asks for.
pub(crate) fn cell_picture(cell: &markdown::Cell, raw: &str) -> Option<(String, Option<i32>)> {
    let raw = raw.trim();
    let [piece] = &cell.pieces[..] else {
        return None;
    };
    let target = piece.target.clone()?;
    let whole = raw.starts_with('!') && loader_for(&kind_of(&target)).is_some();
    whole.then(|| (target, picture_width(raw)))
}

/// How large a picture is in a cell.
pub(crate) fn cell_size((width, height): (i32, i32), asked: Option<i32>) -> (i32, i32) {
    let wanted = width.min(asked.unwrap_or(240)).max(1);
    let height = f64::from(height) * f64::from(wanted) / f64::from(width.max(1));
    (wanted, (height.round() as i32).max(1))
}

/// A cell of a table in the reading view that waits for its picture.
pub(crate) struct Frame {
    target: String,
    asked: Option<i32>,
    label: gtk::Label,
}

/// Where a link in a table leads.
#[derive(Clone, PartialEq)]
pub(crate) enum Way {
    Note(String),
    Web(String),
}

impl Way {
    pub fn of(piece: &markdown::Piece) -> Option<Self> {
        let note = piece.target.clone().map(Self::Note);
        note.or_else(|| piece.web.clone().map(Self::Web))
    }
}

fn grid(
    table: &markdown::Table,
    source: &str,
    frames: &mut Vec<Frame>,
    words: &mut Vec<(canvas::Words, usize, usize)>,
    dark: bool,
    follow: impl Fn(Way) + Clone + 'static,
) -> gtk::Widget {
    let grid = gtk::Grid::new();
    grid.add_css_class("table");
    for (y, row) in table.rows.iter().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            let label = gtk::Label::new(None);
            label.set_markup(&cell_markup(cell, None, dark));
            label.set_wrap(true);
            label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            label.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
            let (at, lines) = match table.align.get(x) {
                Some(&"center") => (0.5, gtk::Justification::Center),
                Some(&"right") => (1., gtk::Justification::Right),
                _ => (0., gtk::Justification::Left),
            };
            label.set_xalign(at);
            label.set_justify(lines);
            label.set_selectable(true);
            let ways: Vec<Option<Way>> = cell.pieces.iter().map(Way::of).collect();
            let follow = follow.clone();
            label.connect_activate_link(move |_, link| {
                let way = link.parse().ok().and_then(|n: usize| ways.get(n)?.clone());
                if let Some(way) = way {
                    follow(way);
                }
                glib::Propagation::Stop
            });
            label.add_css_class(if y == 0 { "table-head" } else { "table-cell" });
            let raw = source.get(cell.start - table.start..cell.end - table.start);
            if let Some((target, asked)) = raw.and_then(|raw| cell_picture(cell, raw)) {
                let label = label.clone();
                frames.push(Frame {
                    target,
                    asked,
                    label,
                });
            }
            if cell.pieces.iter().any(|piece| piece.look.contains(&"math")) {
                let holder = canvas::Words::new(&label);
                grid.attach(&holder, x as i32, y as i32, 1, 1);
                words.push((holder, y, x));
                continue;
            }
            grid.attach(&label, x as i32, y as i32, 1, 1);
        }
    }
    let area = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(&grid)
        .build();
    area.upcast()
}

// A text view gives a widget its smallest size. Every column asks for the width of its longest
// cell; when the table is too wide, the widest columns wrap first.
fn fit(area: &gtk::ScrolledWindow, available: i32) {
    const NARROWEST: i32 = 84;
    let Some(grid) = area
        .child()
        .and_then(|port| port.first_child())
        .and_downcast::<gtk::Grid>()
    else {
        return;
    };
    let mut columns: Vec<i32> = vec![];
    let mut cells = vec![];
    let mut next = grid.first_child();
    while let Some(cell) = next {
        next = cell.next_sibling();
        let column = grid.query_child(&cell).0 as usize;
        // The longest cell reports its full width also after an earlier request.
        let (_, wanted, _, _) = cell.measure(Horizontal, -1);
        columns.resize(columns.len().max(column + 1), 0);
        columns[column] = columns[column].max(wanted);
        cells.push((cell, column));
    }
    let mut limit = columns.iter().copied().max().unwrap_or(0);
    while limit > NARROWEST && columns.iter().map(|w| w.min(&limit)).sum::<i32>() > available - 3 {
        limit -= 4;
    }
    let request = |widget: &gtk::Widget, width: i32| {
        if widget.width_request() != width {
            widget.set_size_request(width, -1);
        }
    };
    for (cell, column) in cells {
        request(&cell, columns[column].min(limit));
    }
    let width = columns.iter().map(|w| w.min(&limit)).sum::<i32>() + 3;
    request(area.upcast_ref(), width.min(available));
}
impl Ui {
    pub fn wire_display(&self) {
        self.wire_tasks();
        self.wire_scroll();
        self.wire_folds();
        self.wire_text_menu();
        let buffer = &self.text();
        for name in ["syntax", "fences", "lead", "around", "preview-tail"] {
            // In GTK 4.14 an invisible range inside a wrapped multibyte
            // paragraph can leave text layout with an invalid byte index.
            // Keep all glyphs in its layout and collapse only the delimiters.
            if gtk::minor_version() == 14 {
                buffer.create_tag(
                    Some(name),
                    &[("scale", &0.001f64), ("foreground", &"rgba(0,0,0,0)")],
                );
            } else {
                buffer.create_tag(Some(name), &[("invisible", &true)]);
            }
        }
        for (name, scale, above) in [
            ("title", 1.7f64, 16i32),
            ("head", 1.4, 14),
            ("third", 1.2, 10),
        ] {
            buffer.create_tag(
                Some(name),
                &[
                    ("weight", &700i32),
                    ("scale", &scale),
                    ("pixels-above-lines", &above),
                ],
            );
        }
        for name in ["ref", "name", "underline"] {
            buffer.create_tag(Some(name), &[("underline", &gtk::pango::Underline::Single)]);
        }
        buffer.create_tag(Some("missing"), &[]);
        buffer.create_tag(Some("task"), &[("weight", &700i32)]);
        buffer.create_tag(Some("bold"), &[("weight", &700i32)]);
        buffer.create_tag(Some("italic"), &[("style", &gtk::pango::Style::Italic)]);
        for name in QUOTES {
            // The margins of a quote inside a quote add up. The bar stands in each.
            buffer.create_tag(
                Some(name),
                &[("left-margin", &18i32), ("accumulative-margin", &true)],
            );
        }
        // The ground of code begins where the other text does.
        buffer.create_tag(
            Some("block"),
            &[
                ("pixels-inside-wrap", &2i32),
                ("left-margin", &12i32),
                ("right-margin", &12i32),
                ("accumulative-margin", &true),
            ],
        );
        buffer.create_tag(
            Some("listing"),
            &[("family", &"monospace"), ("scale", &0.9f64)],
        );
        buffer.create_tag(
            Some("code"),
            &[("family", &"monospace"), ("scale", &0.94f64)],
        );
        buffer.create_tag(Some("strike"), &[("strikethrough", &true)]);
        for name in ["mark", "properties", "property", "comment"] {
            buffer.create_tag(Some(name), &[]);
        }
        buffer.create_tag(
            Some("titlecase"),
            &[("text-transform", &gtk::pango::TextTransform::Capitalize)],
        );
        // Whole lines are never laid out, so the fault of GTK 4.14 does not concern them.
        buffer.create_tag(Some("gone"), &[("invisible", &true)]);
        // The lines around the properties are room and no more.
        buffer.create_tag(
            Some("fence"),
            &[
                ("scale", &0.3f64),
                ("pixels-above-lines", &0i32),
                ("pixels-below-lines", &0i32),
            ],
        );
        // The view draws a box, a dot or a line in the place of these. A box is as wide for an
        // open task as for a done one.
        // Pango takes an alpha of zero for a color without one, so a trace of it stays.
        let clear = "rgba(0,0,0,0.004)";
        buffer.create_tag(
            Some("box"),
            &[
                ("family", &"monospace"),
                ("scale", &0.76f64),
                ("foreground", &clear),
            ],
        );
        // A tab has the width up to its stop, however small its letter is.
        let mut stops = gtk::pango::TabArray::new(2, true);
        stops.set_tab(0, gtk::pango::TabAlign::Left, 1);
        stops.set_tab(1, gtk::pango::TabAlign::Left, 2);
        buffer.create_tag(Some("tabless"), &[("tabs", &stops)]);
        for name in HANGS {
            buffer.create_tag(Some(name), &[]);
        }
        for name in DEPTHS.iter().chain(&INSETS) {
            let name = *name;
            buffer.create_tag(Some(name), &[("accumulative-margin", &true)]);
        }
        buffer.create_tag(Some("dot"), &[("foreground", &clear)]);
        buffer.create_tag(Some("line"), &[("foreground", &clear)]);
        buffer.create_tag(Some("footnote"), &[("rise", &5000i32), ("scale", &0.76f64)]);
        for name in ITEMS {
            // Margins of nested items add up, and a wrapped line starts below the text. The
            // first level stands at the edge, as in the editor. The size of the text decides how
            // wide the others are.
            buffer.create_tag(
                Some(name),
                &[("left-margin", &0i32), ("accumulative-margin", &true)],
            );
        }
        // Another line of the same item starts below its text, not below its marker.
        buffer.create_tag(
            Some("continued"),
            &[
                ("left-margin", &14i32),
                ("accumulative-margin", &true),
                ("indent", &0i32),
            ],
        );
        for (name, ..) in CALLOUTS {
            // The words of a callout are no quotation.
            buffer.create_tag(Some(name), &[("style", &gtk::pango::Style::Normal)]);
        }
        for name in INNER {
            buffer.create_tag(
                Some(name),
                &[("left-margin", &18i32), ("accumulative-margin", &true)],
            );
        }
        for name in TITLES {
            buffer.create_tag(Some(name), &[("weight", &700i32)]);
        }
        for (name, ..) in CODE {
            buffer.create_tag(Some(name), &[]);
        }
        buffer.create_tag(
            Some("formula"),
            &[("justification", &gtk::Justification::Center)],
        );
        // A picture or a card in the place of a link is not underlined.
        buffer.create_tag(
            Some("covered"),
            &[("underline", &gtk::pango::Underline::None)],
        );
        buffer.create_tag(Some("long"), &[]);
        self.wire_spelling();
        let preview = gtk::TextBuffer::new(Some(&buffer.tag_table()));
        mark_long(&preview);
        preview.set_enable_undo(false);
        self.reader.set_buffer(Some(&preview));
        for (reading, pane) in [(false, &self.source_pane), (true, &self.read_pane)] {
            let ui = self.clone();
            pane.vadjustment().connect_value_changed(move |_| {
                ui.schedule_styles();
                ui.spell_soon();
                ui.place_suggestions();
                ui.mark_soon();
                ui.scroll_along(reading);
            });
            let ui = self.clone();
            pane.vadjustment().connect_page_size_notify(move |_| {
                ui.schedule_styles();
                ui.spell_soon();
            });
            let ui = self.clone();
            pane.hadjustment()
                .connect_page_size_notify(move |_| ui.update_margins());
        }
        let click = gtk::GestureClick::new();
        click.set_button(1);
        let ui = self.clone();
        click.connect_released(move |_, count, x, y| {
            if count != 1 || ui.reader.buffer().has_selection() {
                return;
            }
            if let Some(fold) = ui.fold_at(&ui.reader, x as i32, y as i32)
                && ui
                    .offset_at(&ui.reader, x as i32, y as i32)
                    .is_none_or(|at| {
                        ui.target_at(at).is_none() && ui.marker_between(at, at + 1).is_none()
                    })
            {
                ui.turn_fold(true, &fold);
                return;
            }
            let (x, y) =
                ui.reader
                    .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            if let Some(iter) = ui.reader.iter_at_location(x, y)
                && iter.child_anchor().is_none()
            {
                let offset = iter.offset();
                if let Some(marker) = ui.marker_between(offset, offset + 1) {
                    ui.toggle_marker(marker);
                } else {
                    ui.follow_at(offset);
                }
            }
        });
        self.reader.add_controller(click);
    }

    fn wire_tasks(&self) {
        // Intercept shortcuts only inside the editor. In particular, leave
        // Enter handling for the IME, search field and AI panel untouched.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            ui.key_pressed();
            ui.forget_press();
            let modifiers = state & gtk::accelerator_get_default_mod_mask();
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && modifiers == gdk::ModifierType::CONTROL_MASK
                && !ui.composing.get()
            {
                ui.activate_line(true);
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::Menu && modifiers.is_empty()
                || key == gdk::Key::F10 && modifiers == gdk::ModifierType::SHIFT_MASK
            {
                ui.text_menu(None);
                return glib::Propagation::Stop;
            }
            // The keys of these commands came first. Without them these keys do nothing, as GTK
            // would change the places of lines and not their numbers.
            if modifiers == gdk::ModifierType::ALT_MASK
                && matches!(key, gdk::Key::Up | gdk::Key::Down)
            {
                return glib::Propagation::Stop;
            }
            if modifiers.is_empty() && !ui.composing.get() {
                let handled = match key {
                    gdk::Key::BackSpace => ui.step_left(),
                    gdk::Key::Up | gdk::Key::Down => ui.step_completion(key == gdk::Key::Down),
                    gdk::Key::Tab => ui.complete(None) || ui.format("indent"),
                    gdk::Key::Return | gdk::Key::KP_Enter => {
                        let continues = ui.preferences.borrow().continue_lists;
                        // A cell that Tab chose is no text to replace with a line break.
                        ui.complete(None) || (continues || ui.in_table()) && ui.format("enter")
                    }
                    gdk::Key::Escape => ui.decline_suggestions(),
                    _ => false,
                };
                if handled {
                    return glib::Propagation::Stop;
                }
            }
            if key == gdk::Key::ISO_Left_Tab
                && modifiers == gdk::ModifierType::SHIFT_MASK
                && !ui.composing.get()
            {
                ui.format("outdent");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.edit.add_controller(keys);

        // Claim the press before TextView moves the caret and reveals hidden
        // Markdown. A drag, cancellation or a reparse of edited text invalidates it.
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let pending = Rc::new(Cell::new(None));
        let opening = Opening::default();
        let press = pending.clone();
        let waits = opening.clone();
        let ui = self.clone();
        click.connect_pressed(move |gesture, count, x, y| {
            press.take();
            if count == 1 {
                ui.forget_press();
            } else if let Some(press) = &mut *ui.pressed.borrow_mut() {
                // The signs of the line wait for the end of this one too.
                press.click = false;
            }
            if let Some(timer) = waits.take() {
                timer.remove();
            }
            let plain = gesture.current_event_state() & gtk::accelerator_get_default_mod_mask();
            if count == 1
                && plain.is_empty()
                && let Some(fold) = ui.fold_at(ui.edit.upcast_ref(), x as i32, y as i32)
                && gesture.set_state(gtk::EventSequenceState::Claimed)
            {
                ui.turn_fold(false, &fold);
                return;
            }
            if count == 1
                && plain.is_empty()
                && let Some(action) = ui.plain_link(x as i32, y as i32)
            {
                let version = ui.generation.get();
                if let InlineAction::Link(link) = action {
                    // The text view goes on with it, as it may become a selection.
                    let (text, ends) = (ui.text(), ui.text().selection_bound());
                    let place = (text.cursor_position(), text.iter_at_mark(&ends).offset());
                    ui.pressed.replace(Some(Press {
                        version,
                        link,
                        place,
                        click: true,
                    }));
                } else if gesture.set_state(gtk::EventSequenceState::Claimed) {
                    press.set(Some((version, action)));
                }
                return;
            }
            if count == 1
                && plain.is_empty()
                && let Some(place) = ui.block_at(x as i32, y as i32)
                && gesture.set_state(gtk::EventSequenceState::Claimed)
            {
                // The source comes back with the caret in it.
                ui.edit.grab_focus();
                ui.text().place_cursor(&ui.text().iter_at_offset(place));
                ui.hold_at(place, y);
                return;
            }
            let modifiers = gesture.current_event_state() & gtk::accelerator_get_default_mod_mask();
            if count == 1
                && (modifiers.is_empty() || modifiers == gdk::ModifierType::CONTROL_MASK)
                && let Some(action) = ui.inline_action(x as i32, y as i32, !modifiers.is_empty())
                && gesture.set_state(gtk::EventSequenceState::Claimed)
            {
                press.set(Some((ui.generation.get(), action)));
            }
        });
        let release = pending.clone();
        let ui = self.clone();
        click.connect_released(move |gesture, _, x, y| {
            let held = gesture.current_event_state() & gtk::accelerator_get_default_mod_mask();
            let (x, y) = (x as i32, y as i32);
            if ui.pressed.borrow().is_some() {
                ui.release_link(x, y, &opening);
            }
            let Some((version, action)) = release.take() else {
                return;
            };
            if version != ui.generation.get() {
                return;
            }
            let link = !matches!(action, InlineAction::Task(_));
            if ui.inline_action(x, y, link).as_ref() != Some(&action) {
                return;
            }
            match action {
                InlineAction::Task(marker) => ui.toggle_marker(marker),
                InlineAction::Cell(way) if held.is_empty() => {
                    ui.open_soon(&opening, move |ui| ui.go_along(way));
                }
                InlineAction::Cell(way) => ui.go_along(way),
                InlineAction::Link(offset) => {
                    ui.follow_at(offset);
                }
            }
        });
        let ui = self.clone();
        click.connect_stopped(move |_| {
            pending.take();
            if let Some(press) = &mut *ui.pressed.borrow_mut() {
                press.click = false;
            }
        });
        // The signs of the line come when a drag is over, not under the pointer.
        let end = gtk::EventControllerLegacy::new();
        end.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        end.connect_event(move |_, event| {
            use gdk::EventType::{ButtonRelease, TouchCancel, TouchEnd};
            let over = matches!(event.event_type(), ButtonRelease | TouchCancel | TouchEnd);
            if over && ui.pressed.borrow().is_some() {
                let ui = ui.clone();
                glib::idle_add_local_once(move || {
                    let click = ui
                        .pressed
                        .borrow()
                        .as_ref()
                        .is_some_and(|press| press.click);
                    if !click {
                        ui.forget_press();
                    }
                });
            }
            glib::Propagation::Proceed
        });
        self.edit.add_controller(end);
        self.edit.add_controller(click);
        self.edit.set_has_tooltip(true);
        let ui = self.clone();
        self.edit
            .connect_query_tooltip(move |_, x, y, keyboard, tip| {
                if !keyboard && ui.inline_action(x, y, false).is_some() {
                    tip.set_text(Some(&format!("{}   Ctrl+Enter", t("Toggle task"))));
                    return true;
                }
                // Hidden marks leave only the text of a link, so its target stands here.
                if !keyboard && let Some(action) = ui.plain_link(x, y) {
                    let target = match action {
                        InlineAction::Cell(Way::Note(target) | Way::Web(target)) => Some(target),
                        InlineAction::Link(link) => ui.target_at(link).map(|(_, target)| target),
                        InlineAction::Task(_) => None,
                    };
                    tip.set_text(target.as_deref());
                    return true;
                }
                let place = ui.offset_at(ui.edit.upcast_ref(), x, y);
                if !keyboard && let Some((_, target)) = place.and_then(|at| ui.target_at(at)) {
                    tip.set_text(Some(&format!("{target}\n{}", t("Ctrl+click to open"))));
                    return true;
                }
                false
            });
        self.reader.set_has_tooltip(true);
        let ui = self.clone();
        self.reader
            .connect_query_tooltip(move |_, x, y, keyboard, tip| {
                let place = ui.offset_at(&ui.reader, x, y);
                if !keyboard && let Some((_, target)) = place.and_then(|at| ui.target_at(at)) {
                    tip.set_text(Some(&target));
                    return true;
                }
                false
            });
        // The pointer says where a click does something.
        for view in [self.edit.upcast_ref::<gtk::TextView>(), &self.reader] {
            let motion = gtk::EventControllerMotion::new();
            let ui = self.clone();
            let last = Cell::new("text");
            motion.connect_motion(move |motion, x, y| {
                let Some(view) = motion.widget().and_downcast::<gtk::TextView>() else {
                    return;
                };
                let held = motion.current_event_state() & gtk::accelerator_get_default_mod_mask();
                let plain = held.is_empty();
                let held = held.contains(gdk::ModifierType::CONTROL_MASK);
                let reading = view == ui.reader;
                let acts = ui.offset_at(&view, x as i32, y as i32).is_some_and(|at| {
                    (reading || held) && ui.target_at(at).is_some()
                        || (reading || ui.mode.get() == Mode::Live)
                            && ui.marker_between(at, at + 1).is_some()
                });
                let acts = acts
                    || ui.fold_at(&view, x as i32, y as i32).is_some()
                    || !reading && plain && ui.plain_link(x as i32, y as i32).is_some();
                let name = if acts { "pointer" } else { "text" };
                if last.replace(name) != name {
                    view.set_cursor_from_name(Some(name));
                }
            });
            view.add_controller(motion);
        }
    }

    /// The character under a point of a view, and nothing in the empty space beside the text.
    fn offset_at(&self, view: &gtk::TextView, x: i32, y: i32) -> Option<i32> {
        let (x, y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        Some(view.iter_at_location(x, y)?.offset())
    }

    /// Where a link begins and what it opens.
    fn target_at(&self, offset: i32) -> Option<(i32, String)> {
        let layout = self.display.borrow();
        if layout.generation != self.generation.get() {
            return None;
        }
        let web = layout.web.iter();
        let mut web = web.filter(|w| w.0 <= offset && offset < w.1);
        web.next().map(|w| (w.0, w.2.clone())).or_else(|| {
            let mut links = layout.links.iter();
            links
                .find(|link| link.start <= offset && offset < link.end)
                .map(|link| (link.start, link.target.clone()))
        })
    }

    /// The ends of the link or the picture that this place is within.
    pub fn link_around(&self, offset: i32) -> Option<(i32, i32)> {
        let layout = self.display.borrow();
        if layout.generation != self.generation.get() {
            return None;
        }
        let links = layout.links.iter().map(|link| (link.start, link.end));
        let web = layout.web.iter().map(|web| (web.0, web.1));
        let mut all = links.chain(web);
        all.find(|(start, end)| *start < offset && offset < *end)
    }

    fn inline_action(&self, x: i32, y: i32, link: bool) -> Option<InlineAction> {
        if !self.can_edit() || !link && self.mode.get() != Mode::Live {
            return None;
        }
        if link && let Some(way) = self.block_link(x, y, true) {
            return Some(InlineAction::Cell(way));
        }
        let (x, y) = self
            .edit
            .window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let offset = self.edit.iter_at_position(x, y)?.0.offset();
        if link {
            self.target_at(offset)
                .map(|(start, _)| InlineAction::Link(start))
        } else {
            self.marker_between(offset, offset + 1)
                .map(InlineAction::Task)
        }
    }

    /// The link that a click without any key opens in the live preview. Where the caret is in a link
    /// already, a click moves it, and a picture shows its source.
    fn plain_link(&self, x: i32, y: i32) -> Option<InlineAction> {
        if !self.can_edit() || self.mode.get() != Mode::Live {
            return None;
        }
        if let Some(way) = self.block_link(x, y, false) {
            return Some(InlineAction::Cell(way));
        }
        if self.block_at(x, y).is_some() {
            return None;
        }
        let at = self.offset_at(self.edit.upcast_ref(), x, y)?;
        let (start, _) = self.target_at(at)?;
        let picture = self.web_at(at).is_none() && self.link_at(at).is_some_and(|l| l.image);
        let caret = self.pressed.borrow().as_ref().map(|press| press.place.0);
        let caret = caret.unwrap_or_else(|| self.text().cursor_position());
        let held = self.link_around(caret);
        let held = held.is_some_and(|(start, end)| start <= at && at < end);
        (!picture && !held).then_some(InlineAction::Link(start))
    }

    /// The button went up after a press on a link. The caret goes back to where it was when the
    /// link opens. Until then a second click has to find it where the first one put it.
    fn release_link(&self, x: i32, y: i32, opening: &Opening) {
        let here = self.offset_at(self.edit.upcast_ref(), x, y);
        let here = here.and_then(|at| self.target_at(at)).map(|(link, _)| link);
        let opens = self.pressed.borrow().as_ref().is_some_and(|press| {
            press.click && press.version == self.generation.get() && here == Some(press.link)
        });
        if !opens || self.text().has_selection() {
            return self.forget_press();
        }
        self.open_soon(opening, |ui| {
            let (text, press) = (
                ui.text(),
                ui.pressed.borrow().as_ref().map(|p| (p.link, p.place)),
            );
            if let Some((link, (caret, bound))) = press {
                text.select_range(&text.iter_at_offset(caret), &text.iter_at_offset(bound));
                ui.pressed.take();
                ui.follow_at(link);
            }
        });
    }

    /// Opens a link unless another click follows, as two of them select a word.
    fn open_soon(&self, opening: &Opening, open: impl FnOnce(&Ui) + 'static) {
        let usual = self.edit.settings().gtk_double_click_time().max(0) as u64;
        let wait = Duration::from_millis(usual.min(SECOND_CLICK));
        let (ui, done, version) = (self.clone(), opening.clone(), self.generation.get());
        opening.replace(Some(glib::timeout_add_local_once(wait, move || {
            done.take();
            if version == ui.generation.get() && ui.can_edit() {
                open(&ui);
            } else {
                ui.forget_press();
            }
        })));
    }

    /// The press was no click on a link, so the caret is where it put it.
    fn forget_press(&self) {
        if self.pressed.take().is_some() {
            self.reveal_selection();
        }
    }

    pub(crate) fn card_ink(&self) -> embed::Ink {
        let palette = self.palette.get();
        embed::Ink {
            link: palette.jade,
            muted: palette.muted,
            dark: palette.dark(),
        }
    }

    fn go_along(&self, way: Way) {
        match way {
            Way::Note(target) => self.spawn(|ui| async move { ui.follow(target).await }),
            Way::Web(address) => self.open_web(&address),
        }
    }

    // Only parser-confirmed task spans count, never a marker-like substring
    // in a code block. Task spans arrive in document order.
    fn marker_between(&self, from: i32, to: i32) -> Option<i32> {
        let layout = self.display.borrow();
        if layout.generation != self.generation.get() {
            return None;
        }
        let index = layout.tasks.partition_point(|&(_, end)| end <= from);
        let &(marker, _) = layout.tasks.get(index)?;
        (marker < to).then_some(marker)
    }

    /// Whether the caret is in a table.
    pub fn in_table(&self) -> bool {
        let at = self.text().cursor_position();
        let layout = self.display.borrow();
        let fresh = layout.generation == self.generation.get();
        fresh && layout.tables.iter().any(|t| t.0 <= at && at <= t.1)
    }

    /// Whether what is right before the caret is code, where brackets begin no link.
    pub fn in_code(&self) -> bool {
        let at = self.text().cursor_position();
        let layout = self.display.borrow();
        let fresh = layout.generation == self.generation.get();
        let inside = |s: &Style| s.start < at && at <= s.end;
        fresh
            && (layout
                .frames
                .iter()
                .any(|s| s.tag == "listing" && inside(s))
                || (layout.styles.iter()).any(|s| s.tag == "code" && s.start < at && at < s.end))
    }

    /// Whether what is written at the caret or over the selection stays as it is: in code, in the
    /// properties at the top and in a table.
    pub fn in_literal(&self) -> bool {
        let (from, to) = self.chosen();
        let layout = self.display.borrow();
        layout.literal(from) || layout.literal(to)
    }

    pub fn activate_line(&self, prefer_links: bool) {
        if !self.can_edit() || self.text().has_selection() {
            return;
        }
        let version = self.generation.get();
        let caret = self.text().cursor_position();
        if self.display.borrow().generation == version {
            self.use_current_line(caret, prefer_links);
            return;
        }
        // A shortcut can precede the normal 320ms parse after typing. Never
        // apply the previous parse, or a delayed command after moving away.
        self.spawn(move |ui| async move {
            ui.render().await?;
            if ui.can_edit()
                && ui.generation.get() == version
                && !ui.text().has_selection()
                && ui.text().cursor_position() == caret
                && ui.edit.has_focus()
            {
                ui.use_current_line(caret, prefer_links);
            }
            Ok(())
        });
    }

    fn use_current_line(&self, caret: i32, prefer_links: bool) {
        if prefer_links && self.follow_at(caret) {
            return;
        }
        let (start, end) = self.selected_lines();
        if let Some(marker) = self.marker_between(start.offset(), end.offset()) {
            self.toggle_marker(marker);
        }
    }

    fn toggle_marker(&self, marker: i32) {
        let it = |delta| self.text().iter_at_offset(marker + delta);
        let replacement = match self.text().text(&it(0), &it(3), true).as_str() {
            "[ ]" => "x",
            "[x]" | "[X]" => " ",
            _ => return,
        };
        let mut middle = it(1);
        self.text().begin_user_action();
        self.text().delete(&mut middle, &mut it(2));
        self.text().insert(&mut middle, replacement);
        self.text().end_user_action();
        self.focus_document();
    }

    fn web_at(&self, offset: i32) -> Option<String> {
        let layout = self.display.borrow();
        if layout.generation != self.generation.get() {
            return None;
        }
        let found = layout.web.iter().find(|w| w.0 <= offset && offset < w.1);
        found.map(|web| web.2.clone())
    }
    // The core lets only addresses of the web and of mail through.
    pub fn open_web(&self, address: &str) {
        if gio::AppInfo::launch_default_for_uri(address, gio::AppLaunchContext::NONE).is_err() {
            self.report(&tr!("No app can open {0}", address));
        }
    }

    fn link_at(&self, offset: i32) -> Option<Link> {
        let layout = self.display.borrow();
        if layout.generation != self.generation.get() {
            return None;
        }
        layout
            .links
            .iter()
            .find(|link| link.start <= offset && offset < link.end)
            .cloned()
    }
    pub fn follow_at(&self, offset: i32) -> bool {
        if let Some(address) = self.web_at(offset) {
            self.open_web(&address);
            return true;
        }
        if let Some(link) = self.link_at(offset) {
            let target = link.target;
            if link.image
                && !apps::is_source(&target)
                && !matches!(kind_of(&target).as_str(), "" | "md")
            {
                self.spawn(|ui| async move { ui.open_attachment(target).await });
            } else {
                self.spawn(|ui| async move { ui.follow(target).await });
            }
            return true;
        }
        false
    }
    // The core checks that the target is an attachment inside this Vault before
    // the OS opens it. Markdown never becomes a path or a URI on this side.
    pub async fn open_attachment(&self, target: String) -> Result<()> {
        let found = self.call("attachmentFile", json!({"path":target})).await?;
        let file = gio::File::for_path(found["file"].as_str().context(t("Attachment not found."))?);
        gio::AppInfo::launch_default_for_uri(&file.uri(), gio::AppLaunchContext::NONE)
            .context(t("No app can open this attachment."))?;
        Ok(())
    }
    // GTK tells the input method that a text view has the keyboard when the focus enters
    // an editable view, and when a view with the focus of an active window turns editable.
    // A view that took the focus while it was read-only, in a window that was not active
    // yet, gets neither, and the window turning active later is no new entry of the focus.
    // The window takes the focus away and gives it back, which is one.
    pub fn set_editable(&self, on: bool) {
        let was = self.edit.is_editable();
        self.edit.set_editable(on);
        if on && !was {
            // A view that is read-only does not take note of the steps of another buffer.
            self.text().notify("can-undo");
            self.text().notify("can-redo");
        }
        if on && !was && self.edit.is_focus() && !self.edit.has_focus() {
            gtk::prelude::GtkWindowExt::set_focus(&self.win, gtk::Widget::NONE);
            self.edit.grab_focus();
        }
    }
    pub fn focus_document(&self) {
        if self.mode.get() == Mode::Read {
            self.reader.grab_focus();
        } else {
            self.edit.grab_focus();
        }
    }
    /// The buttons that write Markdown stay away while there is nothing to write in.
    pub fn show_tools(&self) {
        let wanted = self.preferences.borrow().show_tools;
        self.tools
            .set_visible(wanted && self.mode.get() != Mode::Read);
    }
    pub fn set_mode(&self, mode: Mode) {
        if self.composing.get() {
            return;
        }
        let place = self.resting_place();
        if mode != self.mode.get() {
            self.keep_page(mode);
        }
        let previous = self.mode.replace(mode);
        if mode != previous {
            self.hide_find();
        }
        if mode != Mode::Read {
            self.edit_mode.set(mode);
        }
        self.show_mode();
        if let Some(view) = self.win.lookup_action("view") {
            view.change_state(&mode.action().to_variant());
        }
        self.set_editable(!self.busy.get() && mode != Mode::Read);
        self.show_tools();
        self.source_pane.set_visible(mode != Mode::Read);
        self.read_pane.set_visible(mode.shows_reader());
        self.update_margins();
        if previous.shows_reader() != mode.shows_reader() || previous == Mode::Live {
            self.clear_live();
            self.display.borrow_mut().visible = None;
            self.preview_ticket.set(self.preview_ticket.get() + 1);
            if mode.shows_reader() {
                self.render_reader(self.snapshot().as_str());
            } else if previous.shows_reader() {
                self.reader.buffer().set_text("");
                self.forget_known();
            }
        }
        if mode == Mode::Read {
            self.hide_suggestions();
        } else {
            self.show_folds(false);
        }
        if let Some(place) = place.filter(|_| mode != previous) {
            self.release_all();
            self.show_spot(place.line(), place.aim());
        }
        self.schedule_styles();
        self.spell_soon();
    }
    pub fn reset_display(&self) {
        self.preview_ticket.set(self.preview_ticket.get() + 1);
        self.clear_live();
        clear(&self.outline);
        clear(&self.links);
        clear(&self.back_refs);
        self.clear_mentions();
        self.hide_suggestions();
        self.display.replace(Presentation::default());
        self.reader.buffer().set_text("");
        self.forget_known();
    }
    /// Shows which links lead nowhere yet. A click on one still offers to make the note.
    pub async fn check_links(&self) -> Result<()> {
        let (generation, targets) = {
            let view = self.display.borrow();
            let targets: std::collections::BTreeSet<_> =
                view.links.iter().map(|link| link.target.clone()).collect();
            (view.generation, targets)
        };
        let found = if targets.is_empty() {
            Default::default()
        } else {
            let answer = self
                .call("missingLinks", json!({"targets":targets}))
                .await?;
            serde_json::from_value(answer)?
        };
        if self.display.borrow().generation == generation && *self.missing.borrow() != found {
            self.missing.replace(found);
            let mut view = self.display.borrow_mut();
            view.mark_missing(&self.missing.borrow());
            view.visible = None;
            drop(view);
            self.schedule_styles();
        }
        Ok(())
    }
    pub fn present_source(&self, mut view: Presentation) {
        // In the live preview the new look takes the place of the old one between two frames.
        let live = self.mode.get() == Mode::Live;
        if !live {
            self.clear_live();
        }
        view.mark_missing(&self.missing.borrow());
        view.name_embeds(&self.lost.borrow());
        let old = self.display.replace(view);
        {
            let current = self.display.borrow();
            let (now, before) = (current.targets(), old.targets());
            if now != before {
                clear(&self.links);
                for target in now {
                    let name = &link_name(target);
                    let target = target.to_owned();
                    self.section(&self.links, name, move |ui| {
                        let target = target.clone();
                        ui.close_over();
                        ui.spawn(|ui| async move { ui.follow(target).await });
                    });
                }
            }
        }
        if self.links.first_child().is_none() {
            Self::hint(
                &self.links,
                t("The links of this note appear here. Type [[ to make one."),
            );
        }
        self.show_outline();
        if self.mode.get() != Mode::Read {
            self.show_folds(false);
        }
        if self.mode.get().shows_reader() {
            self.render_reader(self.snapshot().as_str());
        }
        if live {
            self.decorate_visible();
        }
        self.schedule_styles();
    }

    /// Notes which pictures and notes came and which did not, and why.
    pub(crate) fn found_embeds(&self, found: Vec<(String, Option<String>)>) {
        let mut changed = false;
        let mut lost = self.lost.borrow_mut();
        for (target, why) in found {
            changed |= match why {
                Some(why) => lost.insert(target, why.clone()) != Some(why),
                None => lost.remove(&target).is_some(),
            };
        }
        if changed {
            let mut view = self.display.borrow_mut();
            view.name_embeds(&lost);
            view.visible = None;
            drop(view);
            self.schedule_styles();
        }
    }

    fn clear_styles(buffer: &gtk::TextBuffer, start: i32, end: i32) {
        for (from, to) in short_lines(buffer, start, end) {
            for name in TAGS {
                buffer.remove_tag_by_name(name, &from, &to);
            }
        }
    }
    fn clear_frames(buffer: &gtk::TextBuffer, start: i32, end: i32) {
        for (from, to) in short_lines(buffer, start, end) {
            Self::clear_frames_of(buffer, &from, &to);
        }
    }
    fn clear_frames_of(buffer: &gtk::TextBuffer, from: &gtk::TextIter, to: &gtk::TextIter) {
        for name in FRAMES.iter().chain(&HANGS).chain(&DEPTHS).chain(&INSETS) {
            buffer.remove_tag_by_name(name, from, to);
        }
    }

    // Gravity-aware marks keep the old decorated window aligned after an
    // insertion or deletion. No need to scan every line when a parse finishes.
    fn clear_live(&self) {
        if let Some((from, to)) = self.live_marks.take() {
            let text = self.text();
            let buffer = text.upcast_ref();
            let (start, end) = (
                self.text().iter_at_mark(&from).offset(),
                self.text().iter_at_mark(&to).offset(),
            );
            Self::clear_styles(buffer, start, end);
            Self::clear_frames(buffer, start, end);
            self.clear_blocks(&buffer.iter_at_offset(start), &buffer.iter_at_offset(end));
            self.text().delete_mark(&from);
            self.text().delete_mark(&to);
        }
    }

    fn selected_lines(&self) -> (gtk::TextIter, gtk::TextIter) {
        let (mut start, mut end) = self.text().selection_bounds().unwrap_or_else(|| {
            let cursor = self.text().iter_at_mark(&self.text().get_insert());
            (cursor, cursor)
        });
        start.set_line_offset(0);
        end.forward_line();
        (start, end)
    }
    pub(crate) fn chosen(&self) -> (i32, i32) {
        let caret = self.text().cursor_position();
        let bounds = self.text().selection_bounds();
        bounds.map_or((caret, caret), |(a, b)| (a.offset(), b.offset()))
    }
    pub fn forget_visible(&self) {
        self.display.borrow_mut().visible = None;
    }
    pub fn reveal_selection(&self) {
        if self.pressed.borrow().is_some() {
            return;
        }
        let marks = self.live_marks.borrow();
        let Some((from, to)) = marks.as_ref() else {
            return;
        };
        let (a, b) = self.selected_lines();
        let caret = self.text().cursor_position();
        let (low, high) = self.chosen();
        let mut view = self.display.borrow_mut();
        let touched = view.touched(low, high);
        let active = Some((a.line(), b.line(), view.marker_at(caret), touched));
        if view.active == active {
            return;
        }
        view.active = active;
        view.visible = None;
        drop(view);
        self.show_folds(false);
        // The line must not move under the pointer while its marks appear.
        if !self.text().has_selection()
            && let Some(place) = self.spot(false).filter(|p| p.line() == caret)
            && !self.follows_caret()
        {
            self.go_to_spot(false, place);
        }
        // Only the marks change. The rest of the line keeps its look, so that it does not flicker.
        let buffer = self.text();
        let start = buffer.iter_at_offset(a.offset().max(buffer.iter_at_mark(from).offset()));
        let end = buffer.iter_at_offset(b.offset().min(buffer.iter_at_mark(to).offset()));
        for (start, end) in short_lines(buffer.upcast_ref(), start.offset(), end.offset()) {
            for name in ["syntax", "around", "line", "footnote", "fence", "titlecase"] {
                buffer.remove_tag_by_name(name, &start, &end);
            }
        }
        self.schedule_styles();
    }
    pub fn schedule_styles(&self) {
        if self.mode.get() == Mode::Source || self.redraw_scheduled.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(24), move || {
            ui.redraw_scheduled.set(false);
            ui.decorate_visible();
        });
    }

    fn decorate_visible(&self) {
        if self.pressed.borrow().is_some() {
            return self.schedule_styles();
        }
        if self.composing.get()
            || self.injecting.get()
            || self.mode.get() == Mode::Source
            || self.display.borrow().generation != self.generation.get()
        {
            return;
        }
        let live = self.mode.get() == Mode::Live;
        let widget: &gtk::TextView = if live {
            self.edit.upcast_ref()
        } else {
            &self.reader
        };
        let buffer = widget.buffer();
        let area = widget.visible_rect();
        if area.height() <= 0 {
            return;
        }
        let margin = (area.height() / 3).max(100);
        // Keep both edges on logical lines. Wrapped display indices can change
        // as Markdown delimiters become invisible, even without a text edit.
        let (lo, _) = widget.line_at_y((area.y() - margin).max(0));
        let (mut lo, mut hi) = (lo, widget.line_at_y(area.y() + area.height() + margin).0);
        hi.forward_line();
        let mut view = self.display.borrow_mut();
        if live {
            // A table that can be seen in part has its room on its first line.
            for (start, end, _) in &view.tables {
                if *start < lo.offset() && *end > lo.offset() {
                    lo = buffer.iter_at_offset(*start);
                    lo.set_line_offset(0);
                }
                if *start < hi.offset() && *end > hi.offset() {
                    hi = buffer.iter_at_offset(*end);
                    hi.forward_line();
                }
            }
        }
        self.dressed.set(true);
        let (start, end) = (lo.offset(), hi.offset());
        let old = view.visible.replace((start, end));
        if old == Some((start, end)) {
            return;
        }
        let mut touched = -1;
        let active = if live {
            self.clear_live();
            let (a, b) = self.selected_lines();
            let marker = view.marker_at(self.text().cursor_position());
            let (from, to) = self.chosen();
            let source = view.touched(from, to);
            view.active = Some((a.line(), b.line(), marker, source));
            touched = marker;
            self.live_marks.replace(Some((
                self.text().create_mark(None, &lo, false),
                self.text().create_mark(None, &hi, true),
            )));
            (a.offset(), b.offset())
        } else {
            if let Some((first, last)) = old {
                Self::clear_styles(&buffer, first, last);
                Self::clear_frames(&buffer, first, last);
            }
            (0, 0)
        };
        // The source of these is out of sight, and so nothing else is shown of it.
        let folded = if live {
            self.fold_blocks(&view, (start, end), active)
        } else {
            vec![]
        };
        let long = long_lines(&buffer, start, end);
        let covered = |s: &Style| {
            if long.iter().any(|(from, to)| s.start < *to && s.end > *from) {
                return true;
            }
            let after = folded.partition_point(|range| range.0 <= s.start);
            after > 0 && folded[after - 1].1 >= s.end
        };
        let first = view
            .styles
            .partition_point(|s| s.start < start)
            .saturating_sub(12);
        for span in view.styles[first..]
            .iter()
            .take_while(|s| s.start < end)
            .take(800)
        {
            // The marks on the line of the caret show, and the marker of an item where it touches it.
            let mark = match span.tag {
                "syntax" | "around" | "line" => span.start < active.1 && span.end > active.0,
                "dot" | "box" => span.start == touched,
                "lead" => span.end == touched,
                _ => false,
            };
            if span.end <= start || mark || covered(span) {
                continue;
            }
            buffer.apply_tag_by_name(
                span.tag,
                &buffer.iter_at_offset(span.start.max(start)),
                &buffer.iter_at_offset(span.end.min(end)),
            );
        }
        // A quote, a list or a code block can begin far above the visible lines.
        let more = if live { &view.marks } else { &view.reading };
        let hidden = |s: &&Style| {
            s.start < active.1 && s.end > active.0
                || s.tag == "fences"
                    && view.frames.iter().any(|block| {
                        block.tag == "block"
                            && (block.start..=block.end).contains(&s.start)
                            && block.start < active.1
                            && block.end >= active.0
                    })
        };
        let lists: &[Style] = if live { &view.lists } else { &[] };
        let tints: &[Style] = if live { &view.tints } else { &[] };
        for span in view
            .frames
            .iter()
            .take_while(|s| s.start < end)
            .chain(lists.iter().take_while(|s| s.start < end))
            .chain(tints.iter().take_while(|s| s.start < end))
            .chain(
                more.iter()
                    .take_while(|s| s.start < end)
                    .filter(|s| !hidden(s)),
            )
            .filter(|s| s.end > start && !covered(s))
            .take(2000)
        {
            buffer.apply_tag_by_name(
                span.tag,
                &buffer.iter_at_offset(span.start.max(start)),
                &buffer.iter_at_offset(span.end.min(end)),
            );
        }
    }

    /// Puts pictures, tables, formulas and notes in the place of their source, but where the caret
    /// is. Returns what they cover.
    fn fold_blocks(
        &self,
        view: &Presentation,
        (start, end): (i32, i32),
        active: (i32, i32),
    ) -> Vec<(i32, i32)> {
        let buffer = self.text();
        let (from, to) = self.chosen();
        let gone = self.closed(&view.folds, false);
        let shut = |at: i32| gone.iter().any(|(a, b)| *a <= at && at < *b);
        let seen = |a: i32, b: i32| a < end && b > start && !shut(a);
        let open = |a: i32, b: i32| a < active.1 && b > active.0;
        let touched = |a: i32, b: i32| a <= to && b >= from;
        let mut wanted = live::Wanted::default();
        let look = self.formula_look();
        let mut folded = vec![];
        let mut cells = 0;
        for ((a, b, table), (source, offsets)) in view.tables.iter().zip(&view.grids) {
            if !seen(*a, *b) || open(*a, *b) {
                continue;
            }
            cells += table.rows.len() * table.align.len();
            if cells > 3000 {
                break;
            }
            let place = live::Place {
                start: *a,
                end: *b,
                block: true,
                beneath: false,
                cells: offsets.clone(),
            };
            let art = self.table_art(table, source, &mut wanted);
            self.place_block(place, art);
            folded.push((*a, *b));
        }
        // Whether nothing but spaces and marks stands beside it on its lines.
        let alone = |a: i32, b: i32| {
            let (first, last) = (buffer.iter_at_offset(a), buffer.iter_at_offset(b));
            let (mut left, mut right) = (first, last);
            left.set_line_offset(0);
            if !right.ends_line() {
                right.forward_to_line_end();
            }
            let blank = |text: glib::GString| text.trim_matches([' ', '\t', '>']).is_empty();
            blank(buffer.text(&left, &first, true)) && blank(buffer.text(&last, &right, true))
        };
        let in_table = |a: i32| view.tables.iter().any(|t| t.0 <= a && a < t.1);
        let first = view.math.partition_point(|math| math.1 <= start);
        for (a, b, math) in view.math[first..].iter().take_while(|math| math.0 < end) {
            let source = if math.alone {
                open(*a, *b)
            } else {
                touched(*a, *b)
            };
            if source || shut(*a) || in_table(*a) || b - a < 3 {
                continue;
            }
            if let Some(art) = self.formula_art(math, &look, &mut wanted) {
                let place = live::Place {
                    start: *a,
                    end: *b,
                    block: math.alone,
                    beneath: false,
                    cells: vec![],
                };
                self.place_block(place, art);
                folded.push((*a, *b));
            }
        }
        let first = view.signs.partition_point(|sign| sign.1 <= start);
        for &(a, b, letter) in view.signs[first..].iter().take_while(|sign| sign.0 < end) {
            if touched(a, b) || shut(a) || in_table(a) {
                continue;
            }
            let first = view.styles.partition_point(|style| style.start <= a);
            let around = view.styles[..first].iter().rev().take(40);
            let looks = around.filter(|style| style.end >= b).map(|style| style.tag);
            let art = self.letter_art(letter, looks);
            let place = live::Place {
                start: a,
                end: b,
                block: false,
                beneath: false,
                cells: vec![],
            };
            self.place_block(place, art);
            folded.push((a, b));
        }
        let first = view.links.partition_point(|link| link.end <= start);
        for link in view.links[first..]
            .iter()
            .take_while(|link| link.start < end)
        {
            let (a, b) = (link.start, link.end);
            let long = buffer.iter_at_offset(a).chars_in_line() > LONG;
            if !live::drawable(link) || shut(a) || in_table(a) || b - a < 3 || long {
                continue;
            }
            let alone = alone(a, b);
            let source = if alone { open(a, b) } else { touched(a, b) };
            // A picture stays in sight below its source while the caret is there. A note between
            // other words stays a link, as there is no room for it.
            let beneath = source && alone && !link.note_embed;
            if link.note_embed && !alone || source && !beneath {
                continue;
            }
            let art = if link.note_embed {
                self.note_art(&link.target, &mut wanted)
            } else {
                self.picture_art(&link.target, link.width, &mut wanted)
            };
            if let Some(art) = art {
                let place = live::Place {
                    start: a,
                    end: b,
                    block: link.note_embed,
                    beneath,
                    cells: vec![],
                };
                self.place_block(place, art);
                if !beneath {
                    folded.push((a, b));
                }
            }
        }
        self.load_live(wanted, look);
        folded.sort_unstable();
        folded
    }

    /// The characters that a shape stands for get the colour of the selection, which would show
    /// them. So the ground goes over them, and the shape over that.
    pub fn paint_chosen(&self, view: &gtk::TextView, snapshot: &gtk::Snapshot) {
        let live = view == self.edit.upcast_ref::<gtk::TextView>();
        if live && self.mode.get() != Mode::Live {
            return;
        }
        let buffer = view.buffer();
        let Some((from, to)) = buffer.selection_bounds() else {
            return;
        };
        let area = view.visible_rect();
        let top = view.line_at_y(area.y()).0.max(from);
        let mut bottom = view.line_at_y(area.y() + area.height()).0;
        bottom.forward_to_line_end();
        let bottom = bottom.min(to);
        let palette = self.palette.get();
        let brush = canvas::Brush {
            view,
            snapshot,
            palette,
            size: self.preferences.borrow().shown_size() as f32,
        };
        let callouts: Vec<_> = tints_of(&buffer, palette.dark());
        for name in ["box", "dot", "line"] {
            let Some(tag) = buffer.tag_table().lookup(name) else {
                continue;
            };
            let mut at = top;
            while at < bottom {
                if !at.starts_tag(Some(&tag)) && !at.forward_to_tag_toggle(Some(&tag)) {
                    break;
                }
                if at >= bottom || !at.starts_tag(Some(&tag)) {
                    continue;
                }
                let mut end = at;
                end.forward_to_tag_toggle(Some(&tag));
                let shape = match name {
                    "box" => {
                        let mut mark = at;
                        mark.forward_char();
                        canvas::Shape::Task(mark.char() != ' ')
                    }
                    "dot" => canvas::Shape::Bullet,
                    _ => canvas::Shape::Rule,
                };
                let tints: Vec<_> = callouts
                    .iter()
                    .filter(|(tag, _)| at.has_tag(tag))
                    .map(|(_, color)| *color)
                    .collect();
                brush.cover(&at, &end, &tints);
                brush.draw(shape, &at, &end);
                at = end;
            }
        }
    }

    /// The shapes below the visible text of a view. The tags say where they are, since those
    /// move with the text while someone types.
    pub fn paint(&self, view: &gtk::TextView, snapshot: &gtk::Snapshot) {
        let buffer = view.buffer();
        let area = view.visible_rect();
        let (top, _) = view.line_at_y(area.y());
        let (mut bottom, _) = view.line_at_y(area.y() + area.height());
        bottom.forward_to_line_end();
        // GTK 4.14 sometimes draws a line of code in the plain font after its tags are set. It does
        // not where each line that can be seen is laid out here first, one at a time.
        let mut line = top;
        while line < bottom {
            view.iter_location(&line);
            if !line.forward_line() {
                break;
            }
        }
        let brush = canvas::Brush {
            view,
            snapshot,
            palette: self.palette.get(),
            size: self.preferences.borrow().shown_size() as f32,
        };
        let live = self.mode.get() == Mode::Live && view == self.edit.upcast_ref::<gtk::TextView>();
        if live {
            let mut areas = self.display.borrow().callouts.clone();
            for area in &mut areas {
                area.1 = self.moved(area.1);
                area.0 = self.moved(area.0);
            }
            crate::reader::draw(view, snapshot, &areas, self.palette.get().dark());
            self.paint_blocks(snapshot);
        }
        let mark = buffer.tag_table().lookup("syntax");
        let tail = buffer.tag_table().lookup("preview-tail");
        let gone = buffer.tag_table().lookup("gone");
        self.paint_folds(view, snapshot);
        self.paint_lost(view, snapshot, live);
        for &name in FRAMES.iter().chain(&["code", "mark", "box", "dot", "line"]) {
            let Some(tag) = buffer.tag_table().lookup(name) else {
                continue;
            };
            let mut at = top;
            if at.has_tag(&tag) && !at.starts_tag(Some(&tag)) {
                at.backward_to_tag_toggle(Some(&tag));
            } else if !at.starts_tag(Some(&tag)) {
                at.forward_to_tag_toggle(Some(&tag));
            }
            while at < bottom && at.starts_tag(Some(&tag)) {
                let mut end = at;
                end.forward_to_tag_toggle(Some(&tag));
                // A callout has a bar of its own. It begins at the last mark in front of its text.
                let mut callout = false;
                if name.starts_with("quote") {
                    let mut mark = at;
                    while !callout && mark < end && matches!(mark.char(), ' ' | '\t' | '>') {
                        callout = mark.toggled_tags(true).iter().any(|tag| {
                            tag.name().is_some_and(|name| {
                                name.starts_with("callout-") || INNER.contains(&name.as_str())
                            })
                        });
                        mark.forward_char();
                    }
                }
                let shape = match name {
                    _ if callout => {
                        at = end;
                        if !at.starts_tag(Some(&tag)) && !at.forward_to_tag_toggle(Some(&tag)) {
                            break;
                        }
                        continue;
                    }
                    "quote1" => canvas::Shape::Quote(edge_of(view, &at, 0)),
                    "quote2" => canvas::Shape::Quote(edge_of(view, &at, 1)),
                    "quote3" => canvas::Shape::Quote(edge_of(view, &at, 2)),
                    "block" => {
                        // The line of the fence can be a part of an item, so the next one counts.
                        let mut line = at;
                        if !line.forward_line() || line >= end {
                            line = at;
                        }
                        let depth = depth_of(&line);
                        canvas::Shape::Block(edge_of(view, &line, depth))
                    }
                    "box" => {
                        let mut mark = at;
                        mark.forward_char();
                        canvas::Shape::Task(mark.char() != ' ')
                    }
                    "code" => canvas::Shape::Code,
                    "mark" => canvas::Shape::Mark,
                    "properties" => canvas::Shape::Edge,
                    "dot" => canvas::Shape::Bullet,
                    "line" => canvas::Shape::Rule,
                    _ => break,
                };
                let (mut from, mut to) = (at, end);
                if matches!(name, "code" | "mark")
                    && let Some(mark) = &mark
                {
                    // The ground is as high as the text, not as a hidden mark beside it.
                    while from < end && from.has_tag(mark) {
                        from.forward_char();
                    }
                    while to > from && to.ends_tag(Some(mark)) {
                        to.backward_to_tag_toggle(Some(mark));
                    }
                }
                // A table stands where its source was, with the ground of its own.
                let out = [&tail, &gone].into_iter().flatten();
                if !out.into_iter().any(|tag| from.has_tag(tag)) {
                    brush.draw(shape, &from, &to);
                }
                at = end;
                if !at.starts_tag(Some(&tag)) && !at.forward_to_tag_toggle(Some(&tag)) {
                    break;
                }
            }
        }
    }

    /// Why a picture is not there, beside its name.
    fn paint_lost(&self, view: &gtk::TextView, snapshot: &gtk::Snapshot, live: bool) {
        let shown = self.display.borrow();
        if shown.generation != self.generation.get() || !live && view != &self.reader {
            return;
        }
        let buffer = view.buffer();
        let (from, to) = shown.visible.unwrap_or_default();
        let around = buffer.tag_table().lookup("around");
        for (start, name_end, why) in &shown.lost {
            if *name_end < from || *start > to {
                continue;
            }
            let (mut end, first) = (
                buffer.iter_at_offset(*name_end),
                buffer.iter_at_offset(*start),
            );
            // Where the source shows, or where other words follow, there is no room for it.
            if around.as_ref().is_none_or(|tag| !first.has_tag(tag)) {
                continue;
            }
            let mut rest = end;
            if !rest.ends_line() {
                rest.forward_to_line_end();
            }
            if around.as_ref().is_some_and(|tag| end.has_tag(tag)) {
                end.forward_to_tag_toggle(None::<&gtk::TextTag>);
            }
            if !buffer.text(&end, &rest, true).trim().is_empty() {
                continue;
            }
            let words = view.create_pango_layout(Some(why));
            let at = view.iter_location(&end);
            snapshot.save();
            let name = view.iter_location(&buffer.iter_at_offset(*name_end - 1));
            let y = name.y() + (name.height() - words.pixel_size().1) / 2;
            snapshot.translate(&gtk::graphene::Point::new(at.x() as f32 + 14., y as f32));
            snapshot.append_layout(&words, &look::color(self.palette.get().muted));
            snapshot.restore();
        }
    }

    // Widgets take the place of tables. Each covers exactly its source, so links, the outline and
    // the selection keep their positions.
    fn show_blocks(&self, view: &Presentation) {
        let buffer = self.reader.buffer();
        for &(at, _, letter) in &view.signs {
            let mut start = buffer.iter_at_offset(at);
            buffer.delete(&mut start, &mut buffer.iter_at_offset(at + 1));
            buffer.insert(&mut start, letter.encode_utf8(&mut [0; 4]));
        }
        let mut cells = 0;
        let (mut frames, mut words) = (vec![], vec![]);
        let tables = view.tables.iter().zip(&view.grids).enumerate();
        for (index, ((start, end, table), (source, _))) in tables {
            cells += table.rows.len() * table.align.len();
            if cells > 3000 {
                // The rest of a very large note keeps its source.
                break;
            }
            let ui = self.clone();
            let dark = self.palette.get().dark();
            let mut own = vec![];
            let block = grid(table, source, &mut frames, &mut own, dark, move |way| {
                ui.go_along(way)
            });
            words.extend(own.into_iter().map(|(cell, y, x)| (cell, index, y, x)));
            cover(&buffer, *start, *end, |at| {
                let anchor = buffer.create_child_anchor(at);
                self.reader.add_child_at_anchor(&block, &anchor);
            });
        }
        self.frames.replace(frames);
        self.words.replace(words);
        self.fill_words(view);
        self.size_note_previews();
    }

    /// Shows the cells with formulas, and returns the formulas that are not drawn yet.
    fn fill_words(&self, view: &Presentation) -> Vec<(Value, String)> {
        let (look, mut wanted) = (self.formula_look(), vec![]);
        let dark = self.palette.get().dark();
        for (words, table, y, x) in self.words.borrow().iter() {
            let table = view.tables.get(*table).map(|(_, _, table)| table);
            let Some(cell) = table.and_then(|table| table.rows.get(*y)?.get(*x)) else {
                continue;
            };
            let (markup, signs) = cell_words(cell, None, dark, &mut |tex| {
                let (item, key) = formula_key(&cell_formula(tex), &look);
                let known = known_formula(&key);
                if known.is_none() {
                    wanted.push((item, key));
                }
                known.flatten()
            });
            if !signs.is_empty() {
                // The columns were measured with the TeX in them.
                let mut next = words.parent().and_then(|grid| grid.first_child());
                while let Some(cell) = next {
                    cell.set_size_request(-1, -1);
                    next = cell.next_sibling();
                }
            }
            words.show(&markup, signs);
        }
        wanted
    }

    /// Puts a picture in the cells of tables that wait for it.
    fn fill_frames(&self, target: &str, texture: &gdk::Texture, size: (i32, i32)) {
        for frame in self.frames.borrow().iter().filter(|f| f.target == target) {
            let Some(grid) = frame.label.parent().and_downcast::<gtk::Grid>() else {
                continue;
            };
            let (x, y, ..) = grid.query_child(&frame.label);
            let (width, height) = cell_size(size, frame.asked);
            let shown = canvas::Picture::new(texture.clone(), (width, height));
            let picture = named(gtk::Picture::for_paintable(&shown), &link_name(target));
            picture.set_halign(match frame.label.xalign() {
                0. => gtk::Align::Start,
                1. => gtk::Align::End,
                _ => gtk::Align::Center,
            });
            // Its smallest size would be nothing, and a table gives its rows no more.
            picture.set_size_request(width, height);
            let holder = gtk::Box::new(Vertical, 0);
            for class in ["table-head", "table-cell"] {
                if frame.label.has_css_class(class) {
                    holder.add_css_class(class);
                }
            }
            holder.append(&picture);
            holder.set_cursor_from_name(Some("pointer"));
            let click = gtk::GestureClick::new();
            let (ui, way) = (self.clone(), Way::Note(target.to_owned()));
            click.connect_released(move |_, _, _, _| ui.go_along(way.clone()));
            holder.add_controller(click);
            grid.remove(&frame.label);
            grid.attach(&holder, x, y, 1, 1);
        }
    }

    pub fn show_read_selection(&self) {
        if self.mode.get() == Mode::Read
            && let Some((a, b)) = self.text().selection_bounds()
            && self.display.borrow().generation == self.generation.get()
        {
            let buffer = self.reader.buffer();
            let start = buffer.iter_at_offset(a.offset());
            let end = buffer.iter_at_offset(b.offset());
            buffer.select_range(&end, &start);
            if a.offset() < b.offset() {
                self.unfold(a.offset());
            }
            self.hold(true, a.offset(), Aim::Show(0.25));
        }
    }

    /// Draws the formulas again in the size and the colour of new settings.
    pub fn refresh_formulas(&self) {
        let view = self.display.borrow();
        if self.mode.get().shows_reader()
            && view.generation == self.generation.get()
            && !(view.math.is_empty()
                && self.words.borrow().is_empty()
                && self.widest_formula.get() == 0)
        {
            self.render_reader(self.snapshot().as_str());
            drop(view);
            self.display.borrow_mut().visible = None;
            self.schedule_styles();
        }
    }

    pub fn refresh_embeds(&self) {
        let view = self.display.borrow();
        if self.mode.get().shows_reader()
            && view.generation == self.generation.get()
            && view.links.iter().any(|link| link.image)
        {
            for photo in self.known_photos.borrow_mut().values_mut() {
                photo.fresh = false;
            }
            for (_, fresh) in self.known_notes.borrow_mut().values_mut() {
                *fresh = false;
            }
            drop(view);
            self.render_again();
        }
    }

    pub fn size_note_previews(&self) {
        let ui = self.clone();
        glib::idle_add_local_once(move || ui.size_photos());
        let widest = self.widest_formula.get();
        if let Some(room) = self.formula_room()
            && widest.min(room) != widest.min(self.shown_room.get())
        {
            self.shown_room.set(room);
            let ui = self.clone();
            glib::timeout_add_local_once(Duration::from_millis(60), move || {
                if ui.shown_room.get() == room {
                    ui.refresh_formulas();
                }
            });
        }
        let width = self.read_pane.hadjustment().page_size() as i32
            - self.reader.left_margin()
            - self.reader.right_margin()
            - 44;
        let mut child = self.reader.first_child();
        while let Some(block) = child {
            child = block.next_sibling();
            if let Some(area) = block.downcast_ref::<gtk::ScrolledWindow>() {
                fit(area, (width + 40).max(120));
            }
            if block.has_css_class("note-embed")
                && let Some(body) = block.last_child().and_downcast::<canvas::Words>()
                && let Some(body) = body.label()
            {
                let metrics = body.pango_context().metrics(None, None);
                let chars = width * gtk::pango::SCALE / metrics.approximate_char_width().max(1);
                body.set_max_width_chars(chars.clamp(10, 90));
                // A text view gives a card its smallest size, which is one letter wide.
                if block.width_request() != (width + 40).max(120) {
                    block.set_size_request((width + 40).max(120), -1);
                }
            }
        }
    }

    /// Pictures are as wide as the page lets them.
    fn size_photos(&self) {
        let Some(room) = self.formula_room() else {
            return;
        };
        let buffer = self.reader.buffer();
        for (photo, whole, mark) in self.photos.borrow().iter() {
            if photo.resize(shrunk(*whole, room)) && !mark.is_deleted() {
                // The line is measured again when it gets a tag or loses it.
                let at = buffer.iter_at_mark(mark);
                let mut next = at;
                next.forward_char();
                buffer.remove_tag_by_name("covered", &at, &next);
                buffer.apply_tag_by_name("covered", &at, &next);
            }
        }
    }

    pub(crate) fn formula_look(&self) -> Look {
        let color = self.reader.style_context().color();
        let byte = |value: f32| (value * 255.).round() as u8;
        let color = format!(
            "#{:02x}{:02x}{:02x}",
            byte(color.red()),
            byte(color.green()),
            byte(color.blue())
        );
        (
            self.preferences.borrow().formula_size(),
            color,
            self.reader.scale_factor().max(1),
        )
    }

    // The width between the margins. None before the reader has its first size.
    fn formula_room(&self) -> Option<i32> {
        let width = self.read_pane.hadjustment().page_size() as i32;
        let margins = self.reader.left_margin() + self.reader.right_margin();
        (width > 1).then(|| (width - margins - 4).max(120))
    }
    // What the text of a card has in the reading view: the page, but no more than 90 letters.
    fn card_room(&self) -> i32 {
        let metrics = self.reader.pango_context().metrics(None, None);
        let most = 88 * metrics.approximate_char_width() / gtk::pango::SCALE;
        // The page has the place of the editor, which has its size before the first time.
        let width = self.formula_room().unwrap_or_else(|| {
            let editor = self.source_pane.hadjustment().page_size() as i32;
            (editor - self.reader.left_margin() - self.reader.right_margin()).max(120)
        });
        (width - 44).min(most)
    }
    /// Lets the core draw formulas and keeps their pictures.
    pub(crate) async fn fetch_formulas(
        &self,
        formulas: Vec<(&Value, &str)>,
        look: &Look,
        room: i32,
    ) -> Result<Vec<Option<Drawing>>> {
        let items: Vec<_> = formulas.iter().map(|(item, _)| item).collect();
        let (size, color, zoom) = look;
        let request = json!({
            "items": items, "size": size * zoom, "color": color, "width": room * zoom,
        });
        let pictures = self.call("math", request).await?;
        let keep = |(index, (_, key)): (usize, &(&Value, &str))| {
            keep_formula(key, &pictures[index], *zoom, room)
        };
        Ok(formulas.iter().enumerate().map(keep).collect())
    }
    fn place_formula(&self, place: (i32, i32, bool), page: &Drawing, room: i32) {
        let widest = self.widest_formula.get().max(page.whole.ceil() as i32);
        self.widest_formula.set(widest);
        show_formula(&self.reader.buffer(), place, page, room);
    }

    // The read-only buffer shares tags with SourceView, not its undo stack.
    fn render_reader(&self, source: &str) {
        let buffer = self.reader.buffer();
        // A page that is on its way to a place goes on to it.
        let place = (!self.keeps_going(true))
            .then(|| self.place_of(true))
            .flatten();
        buffer.set_text(source);
        let generation = self.generation.get();
        let view = self.display.borrow();
        if view.generation != generation {
            return;
        }
        self.widest_formula.set(0);
        for (_, _, mark) in self.photos.take() {
            buffer.delete_mark(&mark);
        }
        crate::reader::Reader::show_callouts(&self.reader, view.callouts.clone());
        self.show_blocks(&view);
        self.show_folds(true);
        if let Some(place) = place {
            self.hold_along(true, place.line(), place.aim());
        }
        self.show_read_selection();
        let ticket = self.preview_ticket.get() + 1;
        self.preview_ticket.set(ticket);
        let embeds = view.links.iter().filter(|link| link.image);
        let notes: Vec<_> = embeds
            .clone()
            .filter(|l| l.note_embed)
            .take(60)
            .cloned()
            .collect();
        let images: Vec<_> = embeds
            .filter(|l| loader_for(&kind_of(&l.target)).is_some())
            .take(60)
            .cloned()
            .collect();
        // Pictures from an earlier rendering appear at once. The core draws only the others.
        let look = self.formula_look();
        let room = self.formula_room();
        self.shown_room.set(room.unwrap_or_default());
        let mut formulas = vec![];
        for (start, end, m) in view.math.iter().take(1000) {
            let (item, key) = formula_key(m, &look);
            match known_formula(&key) {
                Some(Some(page)) if room.is_some_and(|room| page.fits(room)) => {
                    self.place_formula((*start, *end, m.alone), &page, room.unwrap_or_default())
                }
                Some(None) => (),
                _ => formulas.push((Some((*start, *end, m.alone)), item, key)),
            }
        }
        let cells = self.fill_words(&view).into_iter().take(1000);
        formulas.extend(cells.map(|(item, key)| (None, item, key)));
        let keys: std::collections::HashSet<_> = images.iter().map(|i| self.photo_key(i)).collect();
        self.known_photos
            .borrow_mut()
            .retain(|key, _| keys.contains(key));
        self.known_notes
            .borrow_mut()
            .retain(|target, _| notes.iter().any(|link| link.target == *target));
        // What is on the page already, by the target of a note or the key of a picture.
        let mut shown = std::collections::HashSet::new();
        for link in &notes {
            let known = self.known_notes.borrow();
            let found = known.get(&link.target).map(|(note, _)| note.clone());
            drop(known);
            if let Some(note) = found {
                self.show_note(&note, link, &look);
                shown.insert(link.target.clone());
            }
        }
        if !shown.is_empty() {
            self.size_note_previews();
            self.show_folds(true);
        }
        for image in &images {
            let known = self.known_photos.borrow();
            let found = known.get(&self.photo_key(image));
            if let Some((texture, size)) = found.map(|photo| (photo.texture.clone(), photo.size)) {
                drop(known);
                self.place_photo(image, &texture, size);
                shown.insert(self.photo_key(image));
            }
        }
        if images.is_empty() && notes.is_empty() && formulas.is_empty() {
            return;
        }
        let path = self.page.borrow().path.clone();
        let root = self.root();
        self.spawn(move |ui| async move {
            let stale = || {
                ui.preview_ticket.get() != ticket
                    || generation != ui.generation.get()
                    || ui.root() != root
                    || ui.page.borrow().path != path
                    || !ui.mode.get().shows_reader()
                    || ui.close.get()
            };
            if stale() {
                return Ok(());
            }
            let mut wait = 0;
            while !formulas.is_empty() && ui.formula_room().is_none() && wait < 40 {
                wait += 1;
                glib::timeout_future(Duration::from_millis(16)).await;
                if stale() {
                    return Ok(());
                }
            }
            for part in formulas.chunks(40) {
                let items = part.iter().map(|(_, item, key)| (item, key.as_str()));
                let room = ui.formula_room().unwrap_or(400);
                let result = ui.fetch_formulas(items.collect(), &look, room).await;
                if stale() || ui.formula_look() != look {
                    return Ok(());
                }
                let Ok(pages) = result else { break };
                ui.shown_room.set(room);
                for ((place, ..), page) in part.iter().zip(pages) {
                    if let (Some(place), Some(page)) = (place, page) {
                        ui.place_formula(*place, &page, room);
                    }
                }
                if part.iter().any(|(place, ..)| place.is_none()) {
                    ui.fill_words(&ui.display.borrow());
                    ui.size_note_previews();
                }
            }
            let mut again = false;
            let fresh = |link: &Link| {
                let known = ui.known_notes.borrow();
                shown.contains(&link.target)
                    && known.get(&link.target).is_some_and(|(_, fresh)| *fresh)
            };
            let notes: Vec<_> = notes.into_iter().filter(|link| !fresh(link)).collect();
            // The core answers for eight at a time, so those at the top are there first.
            for (index, notes) in notes.chunks(8).enumerate() {
                if index > 0 {
                    // The page is painted before the ones further down are put into it.
                    glib::timeout_future(Duration::from_millis(20)).await;
                    if stale() {
                        return Ok(());
                    }
                }
                let targets = notes.iter().map(|n| &n.target).collect::<Vec<_>>();
                let result = ui
                    .call("noteEmbeds", json!({"path": path, "targets": targets}))
                    .await;
                if stale() {
                    return Ok(());
                }
                if let Ok(response) = result {
                    let resolved: Vec<EmbeddedNote> = serde_json::from_value(response)?;
                    let inside = resolved.iter();
                    let inside = inside.flat_map(|n| embed::formulas(&n.words(), &n.path));
                    let inside: Vec<_> = inside.take(1000).collect();
                    let room = ui.formula_room().unwrap_or(400);
                    let missing = inside.iter().map(|math| formula_key(math, &look));
                    let missing = missing.filter(|(_, key)| match known_formula(key) {
                        Some(page) => page.is_some_and(|page| !page.fits(room)),
                        None => true,
                    });
                    let missing: Vec<_> = missing.collect();
                    for part in missing.chunks(40) {
                        let items = part.iter().map(|(item, key)| (item, key.as_str()));
                        let result = ui.fetch_formulas(items.collect(), &look, room).await;
                        if stale() || ui.formula_look() != look {
                            return Ok(());
                        }
                        if result.is_err() {
                            break;
                        }
                    }
                    let drawn = |math: &markdown::Formula| {
                        known_formula(&formula_key(math, &look).1).flatten()
                    };
                    // A narrower page draws them again, in cards that are a little narrower.
                    for page in inside.iter().filter_map(drawn) {
                        let widest = page.whole.ceil() as i32 + 44;
                        ui.widest_formula.set(ui.widest_formula.get().max(widest));
                    }
                    for link in notes {
                        let note = resolved.iter().find(|n| n.target == link.target);
                        let why = note.is_none().then(String::new);
                        ui.found_embeds(vec![(link.target.clone(), why)]);
                        let mut known = ui.known_notes.borrow_mut();
                        let before = known.remove(&link.target).map(|(note, _)| note);
                        if let Some(note) = note {
                            known.insert(link.target.clone(), (note.clone(), true));
                        }
                        drop(known);
                        if shown.contains(&link.target) {
                            // The page is drawn once more without the old one.
                            again |= before.as_ref() != note;
                        } else if let Some(note) = note {
                            ui.show_note(note, link, &look);
                        }
                    }
                    ui.size_note_previews();
                    ui.show_folds(true);
                }
            }
            // The pane has no width before its first layout.
            for _ in 0..40 {
                if ui.reader.width() > 1 || stale() {
                    break;
                }
                glib::timeout_future(Duration::from_millis(16)).await;
            }
            for image in images {
                if stale() {
                    break;
                }
                let key = ui.photo_key(&image);
                let known = {
                    let known = ui.known_photos.borrow();
                    let found = known.get(&key);
                    found.map(|p| (p.fresh, p.stamp, p.texture.clone(), p.size))
                };
                if let Some((true, _, texture, size)) = &known {
                    // The same one stood further up.
                    if !shown.contains(&key) {
                        ui.place_photo(&image, texture, *size);
                    }
                    continue;
                }
                let file = ui
                    .call("attachmentFile", json!({"path":image.target}))
                    .await;
                let file = file
                    .ok()
                    .and_then(|f| Some(PathBuf::from(f["file"].as_str()?)));
                let stamp = gio::spawn_blocking(move || {
                    let data = std::fs::metadata(file?).ok()?;
                    Some((data.len(), data.modified().ok()?))
                })
                .await
                .unwrap_or_default();
                if stale() {
                    break;
                }
                if let Some((_, before, ..)) = known {
                    if stamp.is_some() && stamp == before {
                        if let Some(photo) = ui.known_photos.borrow_mut().get_mut(&key) {
                            photo.fresh = true;
                        }
                        continue;
                    }
                    again = true;
                }
                // No URI loader. Only validated Vault-relative paths reach the core.
                let data = ui.call("image", json!({"path":image.target})).await;
                if stale() {
                    break;
                }
                let data = match data {
                    Ok(data) => data,
                    Err(error) => {
                        ui.known_photos.borrow_mut().remove(&key);
                        ui.found_embeds(vec![(image.target, Some(no_picture(&error)))]);
                        continue;
                    }
                };
                // The core matched the leading bytes with this type.
                let Some(kind) = data["type"].as_str().and_then(loader_for) else {
                    continue;
                };
                // The window can get wider while the picture is shown.
                let room = WIDEST;
                let wanted = image.width.map(|width| width.min(room));
                let scale = ui.reader.scale_factor();
                let Ok(Some((texture, size))) =
                    gio::spawn_blocking(move || thumbnail(data, kind, room, wanted, scale)).await
                else {
                    // Without the gdk-pixbuf loader for this format its name stands here, and a
                    // click on it opens the file in the OS viewer.
                    ui.known_photos.borrow_mut().remove(&key);
                    ui.found_embeds(vec![(image.target, Some(String::new()))]);
                    continue;
                };
                if stale() {
                    break;
                }
                ui.found_embeds(vec![(image.target.clone(), None)]);
                if known.is_none() {
                    ui.place_photo(&image, &texture, size);
                }
                let photo = Photo {
                    texture,
                    size,
                    stamp,
                    fresh: true,
                };
                ui.known_photos.borrow_mut().insert(key, photo);
            }
            if !stale() && again {
                ui.render_again();
            } else if !stale() {
                // What is written beside it can have moved out of sight.
                ui.scroll_along_writing();
            }
            Ok(())
        });
    }

    fn forget_known(&self) {
        self.known_photos.take();
        self.known_notes.take();
    }
    fn render_again(&self) {
        self.render_reader(self.snapshot().as_str());
        self.display.borrow_mut().visible = None;
        self.schedule_styles();
    }
    fn show_note(&self, note: &EmbeddedNote, link: &Link, look: &Look) {
        let owner = self.clone();
        let drawn = |math: &markdown::Formula| known_formula(&formula_key(math, look).1).flatten();
        let follow = move |way| owner.go_along(way);
        note.show(
            &self.reader,
            link,
            self.card_ink(),
            self.card_room(),
            drawn,
            follow,
        );
    }
    fn photo_key(&self, image: &Link) -> String {
        let scale = self.reader.scale_factor();
        format!("{}\n{scale} {:?}", image.target, image.width)
    }
    fn place_photo(&self, image: &Link, texture: &gdk::Texture, size: (i32, i32)) {
        if image.framed {
            self.fill_frames(&image.target, texture, size);
            self.size_note_previews();
            return;
        }
        let buffer = self.reader.buffer();
        let now = self.formula_room().unwrap_or(WIDEST);
        let picture = canvas::Picture::new(texture.clone(), shrunk(size, now));
        image.preview(&buffer, |at| buffer.insert_paintable(at, &picture));
        let mark = buffer.create_mark(None, &buffer.iter_at_offset(image.start), true);
        self.photos.borrow_mut().push((picture, size, mark));
    }
}

/// Size, colour, and pixels for one unit of the page.
pub(crate) type Look = (i32, String, i32);
#[derive(Clone)]
pub(crate) struct Drawing {
    pub texture: gdk::Texture,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    /// Its width on one line, and the room that it was drawn for.
    whole: f64,
    room: i32,
}
impl Drawing {
    #[cfg(test)]
    pub fn of(texture: gdk::Texture, width: f64) -> Self {
        Self {
            texture,
            width,
            height: 1.,
            depth: 0.,
            whole: width,
            room: 100,
        }
    }
    // Where a formula breaks depends on the room, unless it needs only one line.
    pub fn fits(&self, room: i32) -> bool {
        self.room == room || self.whole <= f64::from(room.min(self.room))
    }
    /// The same in another size, and no wider than this.
    pub fn within(mut self, size: f64, room: Option<f64>) -> Self {
        let most = room.map_or(size, |room| (room / self.width).min(size));
        self.width *= most;
        self.height *= most;
        self.depth *= most;
        self
    }
}
thread_local! {
    static FORMULAS: RefCell<std::collections::HashMap<String, Option<Drawing>>> = RefCell::default();
}

/// What the core needs to draw a formula, and the name that its picture is kept under.
pub(crate) fn formula_key(math: &markdown::Formula, look: &Look) -> (Value, String) {
    let scale = match math.heading {
        1 => 1.5,
        2 => 1.24,
        _ => 1.,
    };
    let item = json!({"tex": math.tex, "display": math.display, "scale": scale});
    let key = format!("{look:?}{item}");
    (item, key)
}
/// None is not known yet, and an inner None is a formula that cannot be drawn.
pub(crate) fn known_formula(key: &str) -> Option<Option<Drawing>> {
    FORMULAS.with_borrow(|known| known.get(key).cloned())
}
pub(crate) fn keep_formula(key: &str, picture: &Value, zoom: i32, room: i32) -> Option<Drawing> {
    let made = formula(picture, zoom, room);
    FORMULAS.with_borrow_mut(|known| {
        if known.len() >= 1000 {
            known.clear();
        }
        known.insert(key.to_owned(), made.clone());
    });
    made
}

/// A picture of a formula in the size of the page, and how far it reaches below the line.
fn formula(picture: &Value, zoom: i32, room: i32) -> Option<Drawing> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(picture["png"].as_str()?)
        .ok()?;
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()?;
    let zoom = f64::from(zoom);
    Some(Drawing {
        width: f64::from(texture.width()) / zoom,
        height: f64::from(texture.height()) / zoom,
        depth: picture["depth"].as_f64()? / zoom,
        whole: picture["whole"].as_f64()? / zoom,
        room,
        texture,
    })
}
/// The width of a picture that fills its page.
const WIDEST: i32 = 720;
/// The size of a picture on a page with this much room.
fn shrunk((width, height): (i32, i32), room: i32) -> (i32, i32) {
    let shown = width.min(room.clamp(180, WIDEST)).max(1);
    let height = f64::from(height) * f64::from(shown) / f64::from(width.max(1));
    (shown, (height.round() as i32).max(1))
}

fn show_formula(
    buffer: &gtk::TextBuffer,
    (start, end, alone): (i32, i32, bool),
    page: &Drawing,
    room: i32,
) {
    // A formula that is wider than the page becomes smaller as a whole.
    let scale = (f64::from(room) / page.width).min(1.);
    let depth = page.depth * scale;
    let (width, height) = ((page.width * scale) as f32, (page.height * scale) as f32);
    let drawing = gtk::Snapshot::new();
    drawing.append_texture(
        &page.texture,
        &gtk::graphene::Rect::new(0., 0., width, height),
    );
    let size = gtk::graphene::Size::new(width, height);
    let Some(drawing) = drawing.to_paintable(Some(&size)) else {
        return;
    };
    cover(buffer, start, end, |at| {
        buffer.insert_paintable(at, &drawing)
    });
    let (from, to) = (
        buffer.iter_at_offset(start),
        buffer.iter_at_offset(start + 1),
    );
    // One tag for each depth, however often the page is drawn.
    let depth = depth.round() as i32;
    let name = format!("below-{depth}");
    if buffer.tag_table().lookup(&name).is_none() {
        buffer.create_tag(Some(&name), &[("rise", &(-depth * gtk::pango::SCALE))]);
    }
    buffer.apply_tag_by_name(&name, &from, &to);
    if alone {
        buffer.apply_tag_by_name("formula", &from, &buffer.iter_at_offset(end));
    }
}

/// The width at the end of `![[picture.png|200]]` or `![name|200x100](picture.png)`. The height
/// follows from the picture.
fn picture_width(raw: &str) -> Option<i32> {
    let name = raw.strip_prefix('!')?;
    let words = match name.strip_prefix("[[") {
        Some(wiki) => wiki.strip_suffix("]]")?,
        None => name.strip_prefix('[')?.split_once("](")?.0,
    };
    let size = words.rsplit_once('|')?.1.trim();
    let width = size.split_once('x').map_or(size, |(width, _)| width);
    width
        .parse()
        .ok()
        .filter(|width| (1..=4000).contains(width))
}

/// How many characters the properties at the top of a note have, with their fences.
pub(crate) fn body(text: &str) -> i32 {
    let Some(rest) = text.strip_prefix("---\n") else {
        return 0;
    };
    let mut place = 4;
    for line in rest.split_inclusive('\n') {
        place += line.chars().count() as i32;
        if matches!(line, "---\n" | "...\n") {
            return place;
        }
    }
    0
}

/// A target as a person would say it. The core writes "./" before a path that a link gives.
fn link_name(target: &str) -> String {
    let name = target.strip_prefix("./").unwrap_or(target);
    let (path, heading) = name.split_at(name.find('#').unwrap_or(name.len()));
    format!("{}{heading}", path.strip_suffix(".md").unwrap_or(path))
}

/// What to say beside the name of a picture that did not come.
pub(crate) fn no_picture(error: &anyhow::Error) -> String {
    let words = error.to_string();
    if words == t("Attachment not found.") {
        t("Image not found.").to_owned()
    } else {
        words
    }
}

const FILES: [&str; 10] = [
    "pdf", "mp3", "wav", "ogg", "m4a", "flac", "webm", "mp4", "mov", "mkv",
];
/// Whether a target is a file that is neither a note nor a picture, such as a sound.
pub(crate) fn is_file(target: &str) -> bool {
    FILES.contains(&&*kind_of(target))
}

/// How many quotes a line stands in.
/// A line with more characters than this stays without looks. The view lays a line out as a whole
/// whenever something of it changes, which takes it too long then.
const LONG: i32 = 20_000;

/// Such a line wraps between any two characters. The search for the ends of its words takes many
/// seconds where it has none.
pub(crate) fn mark_long(buffer: &impl IsA<gtk::TextBuffer>) {
    buffer.upcast_ref::<gtk::TextBuffer>().connect_closure(
        "insert-text",
        true,
        glib::closure_local!(move |buffer: gtk::TextBuffer,
                                   end: gtk::TextIter,
                                   text: &str,
                                   _: i32| {
            let mut start = end;
            start.backward_chars(text.chars().count() as i32);
            for (from, to) in long_lines(&buffer, start.offset(), end.offset().max(1)) {
                let (from, to) = (buffer.iter_at_offset(from), buffer.iter_at_offset(to));
                buffer.apply_tag_by_name("long", &from, &to);
            }
        }),
    );
}

/// The lines of a range that stay without looks.
fn long_lines(buffer: &gtk::TextBuffer, start: i32, end: i32) -> Vec<(i32, i32)> {
    let mut found = vec![];
    let mut line = buffer.iter_at_offset(start);
    line.set_line_offset(0);
    while line.offset() < end {
        let length = line.chars_in_line();
        if length > LONG {
            found.push((line.offset(), line.offset() + length));
        }
        if !line.forward_line() {
            break;
        }
    }
    found
}

/// The rest of it.
pub(crate) fn short_lines(
    buffer: &gtk::TextBuffer,
    start: i32,
    end: i32,
) -> Vec<(gtk::TextIter, gtk::TextIter)> {
    let mut found = vec![];
    let mut at = start;
    for (from, to) in long_lines(buffer, start, end)
        .into_iter()
        .chain([(end, end)])
    {
        if at < from {
            found.push((buffer.iter_at_offset(at), buffer.iter_at_offset(from)));
        }
        at = to;
    }
    found
}

/// The grounds of callouts, by the tag that their text has.
fn tints_of(buffer: &gtk::TextBuffer, dark: bool) -> Vec<(gtk::TextTag, gdk::RGBA)> {
    let table = buffer.tag_table();
    let of = |(name, light, dim): &(&str, &str, &str)| {
        let color = look::color(if dark { dim } else { light });
        Some((table.lookup(name)?, color.with_alpha(0.1)))
    };
    CALLOUTS.iter().filter_map(of).collect()
}

/// Where a quote inside of this many others begins on a line, or code inside of them.
fn edge_of(view: &gtk::TextView, at: &gtk::TextIter, depth: i32) -> f32 {
    let mut line = *at;
    line.set_line_offset(0);
    let block = line.buffer().tag_table().lookup("block");
    let block = block.is_some_and(|tag| line.has_tag(&tag));
    let inner = 18 * (depth_of(&line) - depth) + if block { 12 } else { 0 };
    (view.iter_location(&line).x() - inner) as f32
}

fn depth_of(at: &gtk::TextIter) -> i32 {
    let table = at.buffer().tag_table();
    let inside = |name: &&&str| table.lookup(name).is_some_and(|tag| at.has_tag(&tag));
    QUOTES.iter().filter(inside).count() as i32
}

// Lowercase extension of a link target, without a "#fragment" or "|size" suffix.
pub(crate) fn kind_of(target: &str) -> String {
    let name = target.split(['#', '|']).next().unwrap_or_default();
    let name = name.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

// gdk-pixbuf loader name for an image type. WebP, SVG, HEIC and AVIF need the
// matching loader package; PixbufLoader::with_type fails without it.
pub(crate) fn loader_for(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "bmp" => "bmp",
        "webp" => "webp",
        "svg" => "svg",
        "heic" => "heif",
        "avif" => "avif",
        _ => return None,
    })
}

/// A picture as PNG, large enough for a page.
pub(crate) fn png(data: Value) -> Option<Vec<u8>> {
    let kind = data["type"].as_str().and_then(loader_for)?;
    let (texture, _) = decoded(data, kind, 2000, 2800, 1)?;
    Some(texture.save_to_png_bytes().to_vec())
}
/// The picture, small enough for a pane of this width. On a screen that draws several dots for
/// one it has as many more, so that it stays sharp.
pub(crate) fn thumbnail(
    data: Value,
    kind: &str,
    room: i32,
    wanted: Option<i32>,
    dots: i32,
) -> Option<(gdk::Texture, (i32, i32))> {
    let Some(width) = wanted else {
        return decoded(data, kind, room, 480, dots);
    };
    let (texture, (w, h)) = decoded(data, kind, width, 4000, dots)?;
    let height = (f64::from(width) * f64::from(h) / f64::from(w)).round() as i32;
    Some((texture, (width, height.max(1))))
}
fn decoded(
    data: Value,
    kind: &str,
    width: i32,
    height: i32,
    dots: i32,
) -> Option<(gdk::Texture, (i32, i32))> {
    // The photo of a phone has up to 200 million dots. The JPEG loader reads a small version of
    // it. The others hold all of them at once.
    let most = if kind == "jpeg" {
        200_000_000
    } else {
        50_000_000
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data["base64"].as_str()?)
        .ok()?;
    let loader = PixbufLoader::with_type(kind).ok()?;
    let shown = Rc::new(Cell::new(None));
    let size = shown.clone();
    loader.connect_size_prepared(move |loader, w, h| {
        if w < 1 || h < 1 || i64::from(w) * i64::from(h) > most {
            loader.set_size(1, 1);
            return;
        }
        let fit = (width as f64 / w as f64)
            .min(height as f64 / h as f64)
            .min(1.0);
        let at = |scale: f64| {
            (
                ((w as f64 * scale) as i32).max(1),
                ((h as f64 * scale) as i32).max(1),
            )
        };
        let (w, h) = at((fit * dots as f64).min(1.0));
        loader.set_size(w, h);
        size.set(Some(at(fit)));
    });
    let decoded = loader.write(&bytes);
    loader.close().ok()?;
    decoded.ok()?;
    let (w, h) = shown.get()?;
    let picture = loader.pixbuf()?;
    // A phone notes how it was held, and leaves the turning to who shows the photo.
    let upright = picture
        .apply_embedded_orientation()
        .unwrap_or(picture.clone());
    let size = if upright.width() == picture.width() {
        (w, h)
    } else {
        let fit = (height as f64 / w as f64).min(1.0);
        ((h as f64 * fit) as i32, (w as f64 * fit) as i32)
    };
    Some((gdk::Texture::for_pixbuf(&upright), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_says_how_wide_it_wants_to_be() {
        for (raw, width) in [
            ("![[a.png|300]]", Some(300)),
            ("![[a.png|x|40x20]]", Some(40)),
            ("![名|200](b.png)", Some(200)),
            ("![[a.png]]", None),
            ("![[a.png|題]]", None),
            ("![[a.png|0]]", None),
            ("[[a.png|300]]", None),
        ] {
            assert_eq!(picture_width(raw), width, "{raw}");
        }
    }

    #[test]
    fn callouts_fold_and_comments_stay_out_of_what_is_read() {
        let source = "%%一人の\nメモ%%\n海%%x%%\n\n> [!tip]-\n> 靴\n\n> [!tip]-\n> 傘";
        let view = Presentation::parse(source, "日記.md", 1);
        assert_eq!(view.empty, [(0, 11)]);
        let folds: Vec<_> = view
            .folds
            .iter()
            .map(|f| (f.title, f.start, f.end, f.last, f.closed, f.key.1))
            .collect();
        assert_eq!(
            folds,
            [(19, 29, 33, 32, true, 1), (34, 44, 47, 47, true, 2)]
        );
        assert!(!view.folds[0].touches(18, 18) && view.folds[0].touches(19, 19));
        assert!(view.folds[1].touches(47, 47) && !view.folds[0].touches(33, 33));
        assert!(view.tints.iter().any(|s| s.tag == "comment"));
    }

    #[test]
    fn the_live_preview_knows_callouts_and_footnotes() {
        let source = "> [!warning] 満潮\n> 岩場[^1]\n\n[^1]: 注\n\n文 $x$ と ![[a.png|40]]\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let text = |s: &Style| -> String {
            let length = (s.end - s.start) as usize;
            source.chars().skip(s.start as usize).take(length).collect()
        };
        let marks: Vec<_> = view.marks.iter().map(|s| (s.tag, text(s))).collect();
        for mark in [
            ("syntax", "> "),
            ("syntax", "[!warning] "),
            ("footnote", "[^1]"),
        ] {
            assert!(
                marks.iter().any(|m| (m.0, &*m.1) == mark),
                "{mark:?} in {marks:?}"
            );
        }
        let tints: Vec<_> = view.tints.iter().map(|s| (s.tag, text(s))).collect();
        assert!(
            tints.contains(&("title-orange", "満潮".to_owned())),
            "{tints:?}"
        );
        let at = |words: &str| source[..source.find(words).unwrap()].chars().count() as i32;
        let none = view.touched(0, 0);
        assert_eq!(view.touched(at("文 $"), at("文 $")), none);
        assert_ne!(view.touched(at("$x$"), at("$x$")), none);
        assert_ne!(
            view.touched(at("$x$"), at("$x$")),
            view.touched(at("![["), at("![["))
        );
    }

    #[test]
    fn a_link_is_named_without_the_signs_of_its_path() {
        for (target, name) in [
            ("./日誌/海.md", "日誌/海"),
            ("./海.md#朝.md", "海#朝.md"),
            ("海#朝", "海#朝"),
            ("./添付/海.png", "添付/海.png"),
            ("#朝", "#朝"),
        ] {
            assert_eq!(link_name(target), name);
        }
    }

    #[test]
    fn the_text_begins_below_the_properties() {
        assert_eq!(body("---\n題: 海\n---\n# 海"), 13);
        assert_eq!(body("---\n海\n"), 0);
        assert_eq!(body("# 海\n---\n"), 0);
    }

    #[test]
    fn every_way_to_indent_a_list_is_as_wide() {
        let of = |source: &str| {
            let view = Presentation::parse(source, "日記.md", 1);
            view.lists.iter().map(|s| s.tag).collect::<Vec<_>>()
        };
        assert_eq!(
            of("- a\n  - b\n    - c")[2..],
            ["depth2", "hang4", "depth2", "hang7"]
        );
        assert_eq!(
            of("- a\n    - b\n        - c")[2..],
            ["depth4", "hang4", "depth4", "hang7"]
        );
        assert_eq!(of("1. a\n   - b")[2..], ["depth3", "hang4"]);
    }

    #[test]
    fn signs_tags_and_what_cannot_be_shown_leave_only_words() {
        let source = "\\*海\\* <u>空</u> **<b>山</b>** ![[会議.pdf]] ![絵](a.png)\n![[a.png]]\n";
        let mut view = Presentation::parse(source, "日記.md", 1);
        let read = |view: &Presentation| {
            let out = |at: i32| {
                let mut parts = view.styles.iter();
                parts.any(|s| matches!(s.tag, "syntax" | "around") && s.start <= at && at < s.end)
            };
            let letters = source.chars().enumerate();
            let seen = letters.filter(|(at, _)| !out(*at as i32));
            seen.map(|(_, c)| c).collect::<String>()
        };
        assert_eq!(
            read(&view),
            "*海* 空 山 会議.pdf ![絵](a.png)\n![[a.png]]\n"
        );
        assert!(view.styles.iter().any(|s| s.tag == "underline"));
        let lost = [("./a.png", "ない"), ("a.png", "")];
        view.name_embeds(&lost.map(|(a, b)| (a.into(), b.into())).into());
        assert_eq!(read(&view), "*海* 空 山 会議.pdf 絵\na.png\n");
        assert_eq!(view.lost.len(), 1);
        view.name_embeds(&Default::default());
        assert_eq!(
            read(&view),
            "*海* 空 山 会議.pdf ![絵](a.png)\n![[a.png]]\n"
        );
    }

    #[test]
    fn a_code_block_that_is_written_holds_its_empty_lines() {
        let of = |source: &str| {
            let view = Presentation::parse(source, "日記.md", 1);
            let block = view.frames.iter().find(|s| s.tag == "block").unwrap();
            (block.start, block.end)
        };
        assert_eq!(of("海\n```js\na\n\n"), (2, 11));
        assert_eq!(of("```js\na\n```\n\n"), (0, 11));
        assert_eq!(of("```js\n"), (0, 6));
        // A callout after code keeps its look, also where only the callout is seen.
        let view = Presentation::parse("> [!tip] a\n\n```js\n1\n```\n", "日記.md", 1);
        assert!(view.tints.is_sorted_by_key(|s| s.start));
    }

    #[test]
    fn code_properties_and_tables_keep_what_is_pasted_plain() {
        let source = "---\ntitle: x\n---\n文 `code` と\n\n```\nlet\n```\n後\n\n| a | b |\n| - | - |\n| c | d |\n\n末";
        let view = Presentation::parse(source, "a.md", 1);
        let at = |word: &str| source[..source.find(word).unwrap()].chars().count() as i32;
        for word in ["title", "ode", "let", "c | d", "b |"] {
            assert!(view.literal(at(word)), "{word}");
        }
        for word in ["文", "`code", " と", "後", "末"] {
            assert!(!view.literal(at(word)), "{word}");
        }
        // A block that nobody has closed yet goes on to the end.
        let open = Presentation::parse("a\n```\n", "a.md", 1);
        assert!(!open.literal(1) && open.literal(6));
    }

    #[test]
    fn files_have_the_endings_that_the_core_knows() {
        let kinds = sanukite::execute(&json!({"op": "attachmentTypes"})).unwrap();
        for kind in kinds.as_array().unwrap() {
            let name = format!("a.{}", kind.as_str().unwrap());
            let picture = loader_for(&kind_of(&name)).is_some();
            assert!(picture != is_file(&name), "{name}");
        }
    }

    #[test]
    fn wiki_note_embeds_exclude_images_and_plain_links() {
        let source = "日記\n![[予定]]\n![[資料#今週]]\n[[参照]]\n![[photo.png]]\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let targets: Vec<_> = view
            .links
            .iter()
            .filter(|l| l.note_embed)
            .map(|l| l.target.as_str())
            .collect();
        assert_eq!(targets, ["予定", "資料#今週"]);
    }

    #[test]
    fn the_reader_gets_tables_lists_and_rules() {
        let source = "📓\n- **一**\n  - 二\n- [ ] 作業\n\n| 名 | 数 |\n|--|--:|\n| **a** | [[次]] |\n\n---\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let text = |start: i32, end: i32| -> String {
            source
                .chars()
                .skip(start as usize)
                .take((end - start) as usize)
                .collect()
        };
        let drawn = |tag: &str| -> Vec<String> {
            let spans = view.styles.iter().filter(|s| s.tag == tag);
            spans.map(|s| text(s.start, s.end)).collect()
        };
        assert_eq!(drawn("dot"), ["-", "-"]);
        assert_eq!(drawn("box"), ["[ ]"]);
        assert_eq!(drawn("line"), ["---"]);
        let lists: Vec<_> = view
            .lists
            .iter()
            .map(|s| (s.tag, s.end - s.start))
            .collect();
        assert_eq!(
            lists,
            [
                ("depth4", 0),
                ("hang1", 7),
                ("depth2", 2),
                ("hang4", 5),
                ("depth4", 0),
                ("hang3", 8)
            ]
        );
        assert_eq!(view.tasks.len(), 1);
        let (start, end, table) = &view.tables[0];
        assert!(text(*start, *end).starts_with("| 名") && text(*start, *end).ends_with("[[次]] |"));
        assert_eq!(table.rows[1][1].target.as_deref(), Some("次"));
        // A mark inside the table would hide the widget that takes its place.
        let within = |s: &&Style| s.tag == "syntax" && s.start >= *start && s.start < *end;
        assert!(!view.reading.iter().any(|s| within(&s)));
        let nested = view.reading.iter().find(|s| s.tag == "item2").unwrap();
        assert_eq!(text(nested.start, nested.end), "  - 二");
    }

    #[test]
    fn the_editor_hides_the_marks_of_quotes_and_code_blocks() {
        let source = "📓\n> 一\n> > 二\n続き\n\n```rust\nlet a = 1;\n```\n`短い`\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let text = |span: &Style| -> String {
            let length = (span.end - span.start) as usize;
            source
                .chars()
                .skip(span.start as usize)
                .take(length)
                .collect()
        };
        let marks: Vec<_> = view.marks.iter().map(text).collect();
        for mark in ["> ", "> > ", "```rust", "```"] {
            assert!(marks.iter().any(|m| m == mark), "{mark} in {marks:?}");
        }
        assert_eq!(marks.len(), 4);
        let frames: Vec<_> = view.frames.iter().map(|s| (s.tag, text(s))).collect();
        assert_eq!(frames[0], ("quote1", "> 一\n> > 二\n続き".to_owned()));
        assert_eq!(frames[1], ("quote2", "> > 二\n続き".to_owned()));
        let block = "```rust\nlet a = 1;\n```".to_owned();
        assert!(frames.contains(&("block", block.clone())));
        assert!(
            frames
                .iter()
                .any(|f| f.0 == "listing" && f.1.trim_end() == block)
        );
        let code: Vec<_> = view.styles.iter().filter(|s| s.tag == "code").collect();
        assert_eq!(code.len(), 1);
        assert_eq!(text(code[0]), "`短い`");
    }

    #[test]
    fn blocks_below_an_item_take_its_margin() {
        let source = "1. a\n\n   ```sh\n   b\n   ```\n\n- c\n  - d\n\n    > e\n\n```\nf\n```\n- ```\n  g\n  ```\n";
        let found = insets(source, &markdown::layout_at(source, None).spans);
        let found: Vec<_> = (found.iter())
            .map(|inset| (&source[inset.start..inset.end], inset.depth))
            .collect();
        assert_eq!(
            found,
            [
                ("   ```sh\n   b\n   ```", 1),
                ("    > e\n", 2),
                ("  g\n  ```", 1)
            ]
        );
        let view = Presentation::parse("&amp; `&amp;`\n", "日記.md", 1);
        assert_eq!(view.signs, [(0, 5, '&')]);
        assert_ne!(view.touched(2, 2), view.touched(8, 8));
    }

    #[test]
    fn a_cell_with_a_picture_and_nothing_else_shows_it() {
        let source = "| a | b |\n|--|--|\n| ![[海.png\\|80]] | c ![[海.png]] |\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let (_, _, table) = &view.tables[0];
        let of = |column: usize| {
            let cell = &table.rows[1][column];
            cell_picture(cell, &source[cell.start..cell.end])
        };
        assert_eq!(of(0), Some(("海.png".to_owned(), Some(80))));
        assert_eq!(of(1), None);
        assert_eq!(cell_size((400, 300), None), (240, 180));
        assert_eq!(cell_size((100, 50), None), (100, 50));
    }

    #[test]
    fn a_picture_follows_the_width_of_the_page() {
        assert_eq!(shrunk((720, 480), 900), (720, 480));
        assert_eq!(shrunk((720, 480), 360), (360, 240));
        assert_eq!(shrunk((200, 100), 360), (200, 100));
        assert_eq!(shrunk((720, 480), 20), (180, 120));
    }

    #[test]
    fn a_formula_in_a_cell_is_code_until_it_is_drawn() {
        let source = "| a |\n|--|\n| 式 **$x$** と $\\pi$ |\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let cell = &view.tables[0].2.rows[1][0];
        assert_eq!(
            cell_markup(cell, None, false),
            "式 <tt><b>x</b></tt> と <tt>\\pi</tt>"
        );
        let mut asked = vec![];
        let (_, signs) = cell_words(cell, None, false, &mut |tex| {
            asked.push(tex.to_owned());
            None
        });
        assert!(signs.is_empty());
        assert_eq!(asked, ["x", "\\pi"]);
    }

    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn a_table_covers_its_source_and_fits_the_pane() {
        let source =
            "| 名前 | 備考 |\n|--|--|\n| りんご | とても長い説明の文がここに続く |\n\n[[次]]\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let reader = gtk::TextView::builder().editable(false).build();
        let window = gtk::Window::builder().child(&reader).build();
        let buffer = reader.buffer();
        buffer.create_tag(Some("preview-tail"), &[("invisible", &true)]);
        buffer.create_tag(Some("covered"), &[]);
        buffer.set_text(source);
        let (start, end, table) = &view.tables[0];
        let block = grid(table, source, &mut vec![], &mut vec![], false, |_| {});
        cover(&buffer, *start, *end, |at| {
            let anchor = buffer.create_child_anchor(at);
            reader.add_child_at_anchor(&block, &anchor);
        });
        assert_eq!(buffer.char_count(), source.chars().count() as i32);
        let area = block.downcast_ref::<gtk::ScrolledWindow>().unwrap();
        fit(area, 220);
        assert!(area.width_request() <= 220);
        fit(area, 2000);
        assert!((221..2000).contains(&area.width_request()));
        window.destroy();
    }

    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn embedded_text_does_not_shift_other_links_or_expand_nested_embeds() {
        let source = "📓\n![[資料#今週]]\n[[次]]\n";
        let view = Presentation::parse(source, "日記.md", 1);
        let reader = gtk::TextView::builder().editable(false).build();
        let buffer = reader.buffer();
        buffer.create_tag(Some("preview-tail"), &[("invisible", &true)]);
        buffer.create_tag(Some("covered"), &[]);
        buffer.set_text(source);
        let note = EmbeddedNote {
            target: "資料#今週".into(),
            path: "資料.md".into(),
            text: "本文 <b>文字</b> <x>\n![[予定]]".into(),
            truncated: true,
        };
        let ink = embed::Ink {
            link: "#057253",
            muted: "#665E5C",
            dark: false,
        };
        note.show(&reader, &view.links[0], ink, 400, |_| None, |_| {});
        assert_eq!(buffer.char_count(), source.chars().count() as i32);
        let anchor = buffer
            .iter_at_offset(view.links[0].start)
            .child_anchor()
            .unwrap();
        let block = anchor.widgets();
        let text = block[0].last_child().and_downcast::<canvas::Words>();
        let text = text.unwrap().label().unwrap();
        assert_eq!(text.text(), "本文 文字 <x>\n予定…");
        let next = &view.links[1];
        assert_eq!(
            buffer.text(
                &buffer.iter_at_offset(next.start),
                &buffer.iter_at_offset(next.end),
                false
            ),
            "[[次]]"
        );
        buffer.set_text("別のノート");
        assert!(anchor.is_deleted());
    }
}
