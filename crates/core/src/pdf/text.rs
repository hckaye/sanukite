//! Turns words into lines: finds a font for every character, shapes it and breaks the lines.
use crate::{fonts, math};
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use rustybuzz::{Direction, UnicodeBuffer, ttf_parser};
use std::{collections::HashMap, ops::Range, path::PathBuf, rc::Rc, sync::Arc};

/// Above and below the baseline, in em. Every font gets the same, so that lines are even.
const ASCENT: f32 = 0.88;
const DESCENT: f32 = 0.12;
pub const LEADING: f32 = 1.65;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(String),
    /// The title of a heading of the same note.
    Heading(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub size: f32,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub strike: bool,
    pub underline: bool,
    /// A tint behind the text.
    pub shade: Option<(u32, f32)>,
    /// How far above the baseline.
    pub rise: f32,
    pub link: Option<Rc<Target>>,
}
#[derive(Clone)]
pub enum Object {
    Formula(Rc<math::Formula>, f32),
    Box(bool),
    Picture(Rc<Picture>),
}
pub enum Image {
    Pixels(krilla::image::Image),
    Drawing(Box<usvg::Tree>),
}
pub struct Picture {
    pub image: Image,
    /// The size on the page, as it is seen.
    pub width: f32,
    pub height: f32,
    /// The orientation from the camera, 1 to 8.
    pub turn: u8,
}
#[derive(Clone)]
pub enum Piece {
    Text(String, Style),
    Object(Object, Style),
}

pub struct Face {
    pub font: Font,
    /// The font has no bold face, so its outline becomes thicker.
    pub thicken: bool,
    data: Arc<Vec<u8>>,
    index: u32,
    weight: Option<f32>,
    unit: f32,
}
type Role = (bool, bool);
#[derive(Default)]
pub struct Book {
    pub faces: Vec<Face>,
    families: [Vec<String>; 2],
    order: HashMap<Role, Vec<fonts::Found>>,
    opened: HashMap<(fontdb::ID, bool), Option<usize>>,
    files: HashMap<PathBuf, Arc<Vec<u8>>>,
    known: HashMap<(char, Role), Option<usize>>,
    own: Option<usize>,
}

impl Book {
    /// The fonts that the person chose for the text and for code come first.
    pub fn new(text: Option<&str>, code: Option<&str>) -> Self {
        let list = |first: Option<&str>, rest: &[&str]| {
            first
                .into_iter()
                .chain(rest.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut mono = list(code, fonts::CODE);
        mono.extend(list(text, fonts::TEXT));
        Self {
            families: [list(text, fonts::TEXT), mono],
            ..Self::default()
        }
    }

    fn open(&mut self, found: &fonts::Found, bold: bool) -> Option<usize> {
        if let Some(face) = self.opened.get(&(found.id, bold)) {
            return *face;
        }
        let read = || fonts::with_data(found.id, |data, _| Arc::new(data.to_vec()));
        let data = match &found.file {
            Some(path) => match self.files.get(path) {
                Some(data) => Some(data.clone()),
                None => read().inspect(|data| {
                    self.files.insert(path.clone(), data.clone());
                }),
            },
            None => read(),
        };
        let face = data.and_then(|data| {
            let face = ttf_parser::Face::parse(&data, found.index).ok()?;
            // The maker of this font does not let a document carry it.
            if face.permissions() == Some(ttf_parser::Permissions::Restricted) {
                return None;
            }
            let axis = ttf_parser::Tag::from_bytes(b"wght");
            let weight = face
                .variation_axes()
                .into_iter()
                .find(|a| a.tag == axis)
                .map(|a| (if bold { 700_f32 } else { 400. }).clamp(a.min_value, a.max_value));
            let unit = f32::from(face.units_per_em());
            let font = match weight {
                Some(weight) => Font::new_variable(
                    data.clone().into(),
                    found.index,
                    &[(Tag::new(b"wght"), weight)],
                ),
                None => Font::new(data.clone().into(), found.index),
            }?;
            Some(Face {
                font,
                thicken: bold && weight.is_none() && found.weight < 600,
                data,
                index: found.index,
                weight,
                unit,
            })
        });
        let place = face.map(|face| {
            self.faces.push(face);
            self.faces.len() - 1
        });
        self.opened.insert((found.id, bold), place);
        place
    }

    fn face(&mut self, c: char, role: Role) -> Option<usize> {
        if let Some(face) = self.known.get(&(c, role)) {
            return *face;
        }
        let (mono, bold) = role;
        let families: Vec<String> = self.families[usize::from(mono)].clone();
        let order = self.order.remove(&role).unwrap_or_else(|| {
            let families: Vec<_> = families.iter().map(String::as_str).collect();
            fonts::faces(&families, if bold { 700 } else { 400 })
        });
        let has = |found: &fonts::Found, drawn: bool| {
            fonts::with_data(found.id, |data, index| {
                let face = ttf_parser::Face::parse(data, index).ok()?;
                let id = face.glyph_index(c)?;
                (!drawn || c.is_whitespace() || face.glyph_bounding_box(id).is_some()).then_some(())
            })
            .flatten()
            .is_some()
        };
        // Faces of signs in colour have no outlines. They are for emoji.
        let emoji = matches!(c as u32, 0x1F000..=0x1FAFF);
        let mut face = None;
        for drawn in if emoji { [false, true] } else { [true, false] } {
            let candidates = order.iter().filter(|found| {
                !emoji
                    || drawn
                    || fonts::family(found.id).is_some_and(|name| name.contains("Emoji"))
            });
            for found in candidates {
                if has(found, drawn) {
                    face = self.open(found, bold);
                    if face.is_some() {
                        break;
                    }
                }
            }
            if face.is_some() {
                break;
            }
        }
        self.order.insert(role, order);
        if face.is_none() && math::has(c) {
            face = self.own();
        }
        self.known.insert((c, role), face);
        face
    }

    /// The font of the formulas has the letters of Latin and Greek, so a device without any
    /// readable font still gets those.
    fn own(&mut self) -> Option<usize> {
        if self.own.is_none() {
            let data = math::FONT;
            let unit = ttf_parser::Face::parse(data, 0).ok()?.units_per_em();
            self.faces.push(Face {
                font: Font::new(data.into(), 0)?,
                thicken: false,
                data: Arc::new(data.to_vec()),
                index: 0,
                weight: None,
                unit: f32::from(unit),
            });
            self.own = Some(self.faces.len() - 1);
        }
        self.own
    }

    /// The characters that no font of this device has.
    pub fn unknown(&self) -> String {
        let mut unknown: Vec<_> = self
            .known
            .iter()
            .filter(|((c, _), face)| face.is_none() && !c.is_control())
            .map(|((c, _), _)| *c)
            .collect();
        unknown.sort();
        unknown.dedup();
        unknown.into_iter().take(2000).collect()
    }

    /// Something to draw for a character that no font has.
    fn any(&mut self, role: Role) -> Option<usize> {
        self.face('?', role)
    }

    /// Glyphs of a piece of text in one font, one entry for each cluster in reading order.
    fn shape(
        &self,
        face: usize,
        text: &str,
        from: usize,
        size: f32,
        rtl: bool,
        out: &mut Vec<Cluster>,
    ) {
        let face_at = face;
        let face = &self.faces[face];
        let Some(mut shaper) = rustybuzz::Face::from_slice(&face.data, face.index) else {
            return;
        };
        if let Some(weight) = face.weight {
            shaper.set_variation(ttf_parser::Tag::from_bytes(b"wght"), weight);
        }
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        let shaped = rustybuzz::shape(&shaper, &[], buffer);
        let first = out.len();
        for (info, place) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let start = from + info.cluster as usize;
            let em = |v: i32| v as f32 / face.unit;
            let glyph = KrillaGlyph::new(
                GlyphId::new(info.glyph_id),
                em(place.x_advance),
                em(place.x_offset),
                em(place.y_offset),
                em(place.y_advance),
                start..start,
                None,
            );
            match out[first..].iter_mut().find(|c| c.range.start == start) {
                Some(cluster) => {
                    cluster.width += glyph.x_advance * size;
                    cluster.glyphs.push(glyph);
                }
                None => out.push(Cluster {
                    width: glyph.x_advance * size,
                    glyphs: vec![glyph],
                    range: start..start,
                    face: Some(face_at),
                    piece: 0,
                    level: 0,
                }),
            }
        }
        out[first..].sort_by_key(|c| c.range.start);
        let mut end = from + text.len();
        for cluster in out[first..].iter_mut().rev() {
            cluster.range.end = end;
            end = cluster.range.start;
            for glyph in &mut cluster.glyphs {
                glyph.text_range = cluster.range.clone();
            }
        }
    }
}

struct Cluster {
    glyphs: Vec<KrillaGlyph>,
    range: Range<usize>,
    width: f32,
    /// None for an object.
    face: Option<usize>,
    piece: usize,
    level: u8,
}
/// A part of a line in one style, from its left edge.
pub struct Run {
    pub x: f32,
    pub width: f32,
    pub style: Style,
    pub ink: Ink,
}
pub enum Ink {
    Glyphs(usize, Vec<KrillaGlyph>),
    Object(Object),
}
pub struct Line {
    pub text: Rc<str>,
    pub runs: Vec<Run>,
    pub width: f32,
    pub height: f32,
    /// From the top of the line.
    pub baseline: f32,
}

/// How far an object reaches above and below the baseline, and its width.
fn extent(object: &Object, size: f32) -> (f32, f32, f32) {
    match object {
        Object::Formula(f, size) => (f.height * size, f.depth * size, f.width * size),
        Object::Box(_) => (size * 0.8, 0.05 * size, size * 1.0),
        Object::Picture(p) => (p.height, 0., p.width),
    }
}

/// Characters that belong to the one before them.
fn joins(c: char) -> bool {
    matches!(c as u32, 0x200C..=0x200D | 0xFE00..=0xFE0F | 0x20D0..=0x20FF | 0x1F3FB..=0x1F3FF
        | 0x300..=0x36F | 0x3099..=0x309A | 0xE0100..=0xE01EF)
}
fn reads_leftwards(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Sets the pieces of one line of the source. The first line has `first` as its room, the
/// others `rest`.
pub fn lines(book: &mut Book, pieces: &[Piece], first: f32, rest: f32) -> Vec<Line> {
    let mut parts = vec![vec![]];
    for piece in pieces {
        match piece {
            Piece::Text(value, style) if value.contains('\n') => {
                for (n, part) in value.split('\n').enumerate() {
                    if n > 0 {
                        parts.push(vec![]);
                    }
                    if let Some(last) = parts.last_mut() {
                        last.push(Piece::Text(part.to_owned(), style.clone()));
                    }
                }
            }
            piece => {
                if let Some(last) = parts.last_mut() {
                    last.push(piece.clone());
                }
            }
        }
    }
    let mut found = vec![];
    for (n, part) in parts.iter().enumerate() {
        found.extend(paragraph(
            book,
            part,
            if n == 0 { first } else { rest },
            rest,
        ));
    }
    found
}
fn paragraph(book: &mut Book, pieces: &[Piece], first: f32, rest: f32) -> Vec<Line> {
    let mut text = String::new();
    let mut parts = vec![];
    for piece in pieces {
        let from = text.len();
        match piece {
            Piece::Text(value, _) => text.push_str(value),
            Piece::Object(..) => text.push('\u{FFFC}'),
        }
        parts.push(from..text.len());
    }
    let style = |piece: usize| match &pieces[piece] {
        Piece::Text(_, style) | Piece::Object(_, style) => style,
    };
    let bidi = text
        .contains(reads_leftwards)
        .then(|| unicode_bidi::BidiInfo::new(&text, None));
    let level = |at: usize| bidi.as_ref().map_or(0, |b| b.levels[at].number());

    let mut clusters: Vec<Cluster> = vec![];
    for (n, part) in parts.iter().enumerate() {
        let style = style(n);
        let role = (style.mono, style.bold);
        if let Piece::Object(object, _) = &pieces[n] {
            clusters.push(Cluster {
                glyphs: vec![],
                range: part.clone(),
                width: extent(object, style.size).2,
                face: None,
                piece: n,
                level: level(part.start),
            });
            continue;
        }
        // Neighbours in the same font are shaped together.
        let mut run: Option<(usize, u8, usize)> = None;
        let mut close = |book: &Book, run: (usize, u8, usize), end: usize| {
            let (face, level, start) = run;
            let from = clusters.len();
            let rtl = level % 2 == 1;
            book.shape(
                face,
                &text[start..end],
                start,
                style.size,
                rtl,
                &mut clusters,
            );
            for cluster in &mut clusters[from..] {
                (cluster.piece, cluster.level) = (n, level);
            }
        };
        for (offset, c) in text[part.clone()].char_indices() {
            let at = part.start + offset;
            let level = level(at);
            if let Some((_, before, _)) = run
                && before == level
                && joins(c)
            {
                continue;
            }
            let Some(face) = book.face(c, role).or_else(|| book.any(role)) else {
                continue;
            };
            match run {
                Some((same, before, _)) if same == face && before == level => (),
                _ => {
                    if let Some(run) = run {
                        close(book, run, at);
                    }
                    run = Some((face, level, at));
                }
            }
        }
        if let Some(run) = run {
            close(book, run, part.end);
        }
    }

    let mut breaks = vec![false; text.len() + 1];
    for (at, _) in unicode_linebreak::linebreaks(&text) {
        breaks[at] = true;
    }
    let blank = |c: &Cluster| c.face.is_some() && text[c.range.clone()].trim().is_empty();
    let text: Rc<str> = text.as_str().into();
    let mut done = vec![];
    let mut start = 0;
    while start < clusters.len() || done.is_empty() {
        let room = if done.is_empty() { first } else { rest };
        let (mut width, mut end, mut best) = (0., start, None);
        while end < clusters.len() {
            let cluster = &clusters[end];
            if end > start && breaks[cluster.range.start] {
                best = Some(end);
            }
            // A space at the end of a line may stand outside.
            if width + cluster.width > room + 0.01 && !blank(cluster) && end > start {
                end = best.unwrap_or(end);
                break;
            }
            width += cluster.width;
            end += 1;
        }
        done.push(line(&text, &clusters[start..end], pieces, &blank));
        if end == start {
            break;
        }
        start = end;
    }
    done
}

fn line(
    text: &Rc<str>,
    clusters: &[Cluster],
    pieces: &[Piece],
    blank: &dyn Fn(&Cluster) -> bool,
) -> Line {
    let mut above = 0_f32;
    let mut below = 0_f32;
    let mut order: Vec<&Cluster> = clusters.iter().collect();
    // The parts that are read leftwards are turned around, the innermost first.
    let highest = clusters.iter().map(|c| c.level).max().unwrap_or(0);
    for level in (1..=highest).rev() {
        let mut at = 0;
        while at < order.len() {
            let from = at;
            while at < order.len() && order[at].level >= level {
                at += 1;
            }
            order[from..at].reverse();
            at += 1;
        }
    }
    let mut runs: Vec<Run> = vec![];
    let mut x = 0.;
    for cluster in order {
        let (Piece::Text(_, style) | Piece::Object(_, style)) = &pieces[cluster.piece];
        let extra = style.size * (LEADING - 1.) / 2.;
        match (&pieces[cluster.piece], cluster.face) {
            (Piece::Object(object, _), _) => {
                let (up, down, _) = extent(object, style.size);
                above = above.max(up + style.size * 0.2);
                below = below.max(down + style.size * 0.2);
                runs.push(Run {
                    x,
                    width: cluster.width,
                    style: style.clone(),
                    ink: Ink::Object(object.clone()),
                });
            }
            (_, Some(face)) => {
                above = above.max(style.size * ASCENT + extra + style.rise);
                below = below.max(style.size * DESCENT + extra - style.rise);
                match runs.last_mut() {
                    Some(Run {
                        ink: Ink::Glyphs(same, glyphs),
                        style: before,
                        width,
                        ..
                    }) if *same == face && before == style => {
                        *width += cluster.width;
                        glyphs.extend(cluster.glyphs.iter().cloned());
                    }
                    _ => runs.push(Run {
                        x,
                        width: cluster.width,
                        style: style.clone(),
                        ink: Ink::Glyphs(face, cluster.glyphs.clone()),
                    }),
                }
            }
            _ => (),
        }
        x += cluster.width;
    }
    let outside: f32 = clusters
        .iter()
        .rev()
        .take_while(|c| blank(c))
        .map(|c| c.width)
        .sum();
    if above == 0. {
        let (Piece::Text(_, style) | Piece::Object(_, style)) = match pieces.first() {
            Some(piece) => piece,
            None => {
                return Line {
                    text: text.clone(),
                    runs,
                    width: 0.,
                    height: 0.,
                    baseline: 0.,
                };
            }
        };
        (above, below) = (style.size * LEADING * 0.7, style.size * LEADING * 0.3);
    }
    Line {
        text: text.clone(),
        runs,
        width: (x - outside).max(0.),
        height: above + below,
        baseline: above,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, room: f32) -> Vec<String> {
        let style = Style {
            size: 10.,
            color: 0,
            bold: false,
            italic: false,
            mono: false,
            strike: false,
            underline: false,
            shade: None,
            rise: 0.,
            link: None,
        };
        let mut book = Book::new(None, None);
        let done = lines(
            &mut book,
            &[Piece::Text(text.to_owned(), style)],
            room,
            room,
        );
        assert!(done.iter().all(|line| line.width <= room + 0.02));
        done.iter()
            .map(|line| {
                let glyphs = line.runs.iter().filter_map(|run| match &run.ink {
                    Ink::Glyphs(_, glyphs) => Some(glyphs),
                    Ink::Object(_) => None,
                });
                let ranges: Vec<_> = glyphs.flatten().map(|g| g.text_range.clone()).collect();
                let start = ranges.iter().map(|r| r.start).min().unwrap_or(0);
                let end = ranges.iter().map(|r| r.end).max().unwrap_or(0);
                text[start..end].trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn words_stay_whole_and_no_line_starts_with_a_full_stop() {
        let text = "one two three four five six seven eight nine ten";
        let done = set(text, 60.);
        assert!(done.len() > 2);
        assert_eq!(done.join(" "), text);
        let done = set("extraordinarily", 20.);
        assert!(done.len() > 2);
        assert_eq!(done.concat(), "extraordinarily");
        // Many widths, so that each sign is once at the edge. The longest part without a break
        // has three signs.
        for room in (31..90).step_by(3) {
            for line in set("「一二三」、四五。六七（八九）十。", room as f32) {
                assert!(!line.starts_with(['、', '。', '」', '）']), "{room} {line}");
                assert!(
                    line.chars().count() == 1 || !line.ends_with(['「', '（']),
                    "{room} {line}"
                );
            }
        }
    }
    #[test]
    fn nothing_and_unknown_characters_are_harmless() {
        assert_eq!(set("", 50.).len(), 1);
        assert_eq!(set("a\u{10FFFF}b", 500.).len(), 1);
    }
}
