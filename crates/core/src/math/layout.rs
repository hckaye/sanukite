//! Places the parts of a formula by the rules of TeX, with the measures of the MATH table of an
//! OpenType font. One em is 1, and y points up from the baseline.
use super::parse::{Align, Cover, Node, Spread, Style};
use super::symbols::{Class, Letters, letter};
use crate::fonts::{Fonts, Glyph};
use anyhow::{Context as _, Result, ensure};
use std::sync::LazyLock;
use ttf_parser::{Face, GlyphId, math, math::Constants};
use unicode_normalization::UnicodeNormalization;

pub static FONT: &[u8] = include_bytes!("../../fonts/STIXTwoMath-subset.ttf");
pub static FACE: LazyLock<Face<'static>> =
    LazyLock::new(|| Face::parse(FONT, 0).expect("the font of the formulas"));
const MOST_INK: usize = 20_000;

#[derive(Clone, Debug)]
pub enum Shape {
    Glyph {
        id: u16,
        size: f32,
    },
    /// A character that the font of the formulas lacks, from a font of the system.
    Text {
        glyph: Glyph,
        size: f32,
    },
    /// A box from its lower left corner.
    Rule {
        width: f32,
        height: f32,
    },
    Line {
        x: f32,
        y: f32,
        width: f32,
    },
}
#[derive(Clone, Debug)]
pub struct Ink {
    pub x: f32,
    pub y: f32,
    pub shape: Shape,
    pub colour: Option<u32>,
}
#[derive(Clone, Debug, Default)]
pub struct Formula {
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub ink: Vec<Ink>,
    /// How far the top of a slanted glyph leans over its width.
    italic: f32,
    /// Where an accent belongs, for a single glyph.
    attach: Option<f32>,
    single: bool,
    /// The parts of the outermost row, for a page that is too narrow.
    pieces: Vec<Piece>,
}
#[derive(Clone, Debug)]
struct Piece {
    x: f32,
    ink: usize,
    height: f32,
    depth: f32,
    /// A line may start here: at a relation or an operator, outside brackets if possible.
    fold: bool,
    open: usize,
}
impl Formula {
    /// The formula on several lines when it is wider than `room` and has places to break.
    pub fn folded(mut self, room: f32) -> Self {
        const INDENT: f32 = 1.5;
        if self.width <= room || !self.pieces.iter().any(|p| p.fold) {
            return self;
        }
        let pieces = std::mem::take(&mut self.pieces);
        let ends = |at: usize| pieces.get(at).map_or(self.width, |p: &Piece| p.x);
        let mut lines = vec![];
        let mut first = 0;
        while first < pieces.len() {
            let indent = if first == 0 { 0. } else { INDENT };
            let fits = |at: usize| ends(at) - pieces[first].x + indent <= room;
            let mut places = (first + 1..pieces.len()).filter(|at| pieces[*at].fold);
            let end = if fits(pieces.len()) {
                pieces.len()
            } else {
                let within = places.clone().take_while(|at| fits(*at));
                let best = within.clone().map(|at| pieces[at].open).min();
                within
                    .filter(|at| Some(pieces[*at].open) == best)
                    .last()
                    .or_else(|| places.next())
                    .unwrap_or(pieces.len())
            };
            lines.push((first, end, indent));
            first = end;
        }
        let mut done = Formula::default();
        let mut y = 0.;
        let mut inks = self.ink.into_iter();
        for (n, &(from, to, indent)) in lines.iter().enumerate() {
            let line = &pieces[from..to];
            let height = line.iter().map(|p| p.height).fold(0.8, f32::max);
            let depth = line.iter().map(|p| p.depth).fold(0.2, f32::max);
            if n == 0 {
                done.height = height;
            } else {
                y -= done.depth + y + height + 0.35;
            }
            done.depth = depth - y;
            let count = pieces.get(to).map_or(usize::MAX, |p| p.ink) - pieces[from].ink;
            let shift = indent - pieces[from].x;
            done.width = done.width.max(ends(to) + shift);
            done.ink.extend(inks.by_ref().take(count).map(|mut ink| {
                ink.x += shift;
                ink.y += y;
                ink
            }));
        }
        done
    }
    fn moved(mut self, x: f32, y: f32) -> Self {
        for ink in &mut self.ink {
            ink.x += x;
            ink.y += y;
        }
        self.height += y;
        self.depth -= y;
        self
    }
    fn total(&self) -> f32 {
        self.height + self.depth
    }
    fn space(width: f32) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }
    /// Takes in the ink of a part whose origin is already in place. Sizes stay as they are.
    fn take(&mut self, part: Formula) {
        self.ink.extend(part.ink);
    }
    fn hold(&mut self, part: Formula) {
        self.height = self.height.max(part.height);
        self.depth = self.depth.max(part.depth);
        self.ink.extend(part.ink);
    }
    fn rule(x: f32, y: f32, width: f32, height: f32) -> Ink {
        Ink {
            x,
            y,
            shape: Shape::Rule { width, height },
            colour: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Setting {
    style: Style,
    cramped: bool,
}
impl Setting {
    fn with(self, style: Style) -> Self {
        Self { style, ..self }
    }
    fn cramped(self) -> Self {
        Self {
            cramped: true,
            ..self
        }
    }
    fn script(self) -> Self {
        self.with(match self.style {
            Style::Display | Style::Text => Style::Script,
            Style::Script | Style::Small => Style::Small,
        })
    }
    fn part_of_fraction(self) -> Self {
        self.with(match self.style {
            Style::Display => Style::Text,
            Style::Text => Style::Script,
            Style::Script | Style::Small => Style::Small,
        })
    }
    fn display(self) -> bool {
        self.style == Style::Display
    }
}

pub struct Setter<'a> {
    table: math::Table<'static>,
    constants: Constants<'static>,
    unit: f32,
    fonts: &'a dyn Fonts,
    ink: usize,
}
enum Item {
    Atom(Class, Formula),
    Space(f32),
}

pub fn formula(nodes: &[Node], display: bool, fonts: &dyn Fonts) -> Result<Formula> {
    let table = FACE.tables().math.context("no table of mathematics")?;
    let mut setter = Setter {
        constants: table.constants.context("no constants")?,
        table,
        unit: f32::from(FACE.units_per_em()),
        fonts,
        ink: 0,
    };
    let style = if display { Style::Display } else { Style::Text };
    let mut done = setter.row(
        nodes,
        Setting {
            style,
            cramped: false,
        },
        None,
    )?;
    done.width += done.italic;
    // Ink may lean out of the box of its characters.
    for ink in &done.ink {
        if let Shape::Glyph { id, size } = ink.shape
            && let Some(area) = FACE.glyph_bounding_box(GlyphId(id))
        {
            let scale = size / setter.unit;
            done.height = done.height.max(ink.y + f32::from(area.y_max) * scale);
            done.depth = done.depth.max(-ink.y - f32::from(area.y_min) * scale);
            done.width = done.width.max(ink.x + f32::from(area.x_max) * scale);
        }
    }
    ensure!(
        done.width < 200. && done.total() < 200.,
        "formula too large"
    );
    Ok(done)
}

impl Setter<'_> {
    fn size(&self, s: Setting) -> f32 {
        match s.style {
            Style::Display | Style::Text => 1.,
            Style::Script => f32::from(self.constants.script_percent_scale_down()) / 100.,
            Style::Small => f32::from(self.constants.script_script_percent_scale_down()) / 100.,
        }
    }
    fn value(&self, value: math::MathValue<'_>, s: Setting) -> f32 {
        f32::from(value.value) / self.unit * self.size(s)
    }
    fn axis(&self, s: Setting) -> f32 {
        self.value(self.constants.axis_height(), s)
    }

    fn glyph(&mut self, id: GlyphId, size: f32) -> Result<Formula> {
        self.ink += 1;
        ensure!(self.ink <= MOST_INK, "formula too large");
        let scale = size / self.unit;
        let info = self.table.glyph_info;
        let area = FACE.glyph_bounding_box(id);
        let width = f32::from(FACE.glyph_hor_advance(id).unwrap_or(0)) * scale;
        Ok(Formula {
            width,
            height: area.map_or(0., |a| f32::from(a.y_max) * scale),
            depth: area.map_or(0., |a| -f32::from(a.y_min) * scale),
            italic: info
                .and_then(|info| info.italic_corrections?.get(id))
                .map_or(0., |v| f32::from(v.value) * scale),
            attach: info
                .and_then(|info| info.top_accent_attachments?.get(id))
                .map(|v| f32::from(v.value) * scale),
            single: true,
            pieces: vec![],
            ink: vec![Ink {
                x: 0.,
                y: 0.,
                shape: Shape::Glyph { id: id.0, size },
                colour: None,
            }],
        })
    }
    fn character(&mut self, c: char, size: f32) -> Result<Formula> {
        if let Some(id) = FACE.glyph_index(c) {
            return self.glyph(id, size);
        }
        self.ink += 1;
        ensure!(self.ink <= MOST_INK, "formula too large");
        let glyph = self
            .fonts
            .glyph(c)
            .with_context(|| format!("no font has {c}"))?;
        Ok(Formula {
            width: glyph.advance * size,
            height: 0.8 * size,
            depth: 0.12 * size,
            single: true,
            ink: vec![Ink {
                x: 0.,
                y: 0.,
                shape: Shape::Text { glyph, size },
                colour: None,
            }],
            ..Formula::default()
        })
    }
    fn words(&mut self, text: &str, style: Letters, size: f32) -> Result<Formula> {
        let mut done = Formula::default();
        for c in text.chars() {
            let part = if c.is_whitespace() {
                Formula::space(0.25 * size)
            } else {
                self.character(letter(c, style), size)?
            };
            let (at, wide) = (done.width, part.width);
            done.hold(part.moved(at, 0.));
            done.width += wide;
        }
        Ok(done)
    }

    /// The smallest form of a glyph that reaches the length, or the longest there is.
    fn grown(&mut self, c: char, length: f32, size: f32, upright: bool) -> Result<Formula> {
        let id = FACE
            .glyph_index(c)
            .with_context(|| format!("no glyph for {c}"))?;
        let scale = size / self.unit;
        let own = self.glyph(id, size)?;
        let reach = |f: &Formula| if upright { f.total() } else { f.width };
        if reach(&own) >= length {
            return Ok(own);
        }
        let Some(construction) = self.table.variants.and_then(|variants| {
            if upright {
                variants.vertical_constructions.get(id)
            } else {
                variants.horizontal_constructions.get(id)
            }
        }) else {
            return Ok(own);
        };
        let mut best = own;
        for variant in construction.variants {
            best = self.glyph(variant.variant_glyph, size)?;
            if f32::from(variant.advance_measurement) * scale >= length {
                return Ok(best);
            }
        }
        let Some(assembly) = construction.assembly else {
            return Ok(best);
        };
        let overlap = self
            .table
            .variants
            .map_or(0., |v| f32::from(v.min_connector_overlap) * scale);
        let parts: Vec<_> = assembly.parts.into_iter().collect();
        let grows = |part: &math::GlyphPart| part.part_flags.extender();
        // Repeat the parts that may repeat until the whole can be long enough.
        let mut repeat = 1usize;
        let sequence = loop {
            let sequence: Vec<_> = parts
                .iter()
                .flat_map(|part| std::iter::repeat_n(*part, if grows(part) { repeat } else { 1 }))
                .collect();
            let longest = sequence
                .iter()
                .map(|p| f32::from(p.full_advance) * scale)
                .sum::<f32>()
                - overlap * sequence.len().saturating_sub(1) as f32;
            if longest >= length || repeat > 400 || !parts.iter().any(grows) {
                break sequence;
            }
            repeat += (repeat / 4).max(1);
        };
        let joints = sequence.len().saturating_sub(1);
        let whole = sequence
            .iter()
            .map(|p| f32::from(p.full_advance) * scale)
            .sum::<f32>();
        // Share what is too long among the joints, as far as their connectors reach.
        let wanted = if joints > 0 {
            (whole - length) / joints as f32
        } else {
            0.
        };
        let mut done = Formula::default();
        let mut at = 0.;
        for (index, part) in sequence.iter().enumerate() {
            if index > 0 {
                let before = &sequence[index - 1];
                let most =
                    f32::from(before.end_connector_length.min(part.start_connector_length)) * scale;
                at -= wanted.max(overlap).min(most.max(overlap));
            }
            let glyph = self.glyph(part.glyph_id, size)?;
            let advance = f32::from(part.full_advance) * scale;
            if upright {
                let bottom = glyph.depth;
                done.width = done.width.max(glyph.width);
                done.take(glyph.moved(0., at + bottom));
            } else {
                let left = FACE
                    .glyph_bounding_box(part.glyph_id)
                    .map_or(0., |a| f32::from(a.x_min) * scale);
                done.height = done.height.max(glyph.height);
                done.depth = if index == 0 {
                    glyph.depth
                } else {
                    done.depth.max(glyph.depth)
                };
                done.take(glyph.moved(at - left, 0.));
            }
            at += advance;
        }
        if upright {
            done.height = at;
        } else {
            done.width = at;
        }
        done.italic = assembly.italics_correction.value.into();
        done.italic *= scale;
        Ok(done)
    }
    /// A fence around something, centred on the axis.
    fn fence(&mut self, c: char, length: f32, s: Setting) -> Result<Formula> {
        let done = self.grown(c, length, self.size(s), true)?;
        let shift = self.axis(s) - (done.height - done.depth) / 2.;
        Ok(done.moved(0., shift))
    }
    fn around(&self, inside: &Formula, s: Setting) -> f32 {
        let axis = self.axis(s);
        let half = (inside.height - axis).max(inside.depth + axis);
        (2. * half * 0.901).max(2. * half - 0.5 * self.size(s))
    }

    fn row(&mut self, nodes: &[Node], s: Setting, lead: Option<Class>) -> Result<Formula> {
        let mut items = vec![];
        self.items(nodes, s, None, &mut items)?;
        // A sign without something on both sides is no binary operator.
        let mut before = lead;
        let mut last: Option<usize> = None;
        for at in 0..items.len() {
            let Item::Atom(class, _) = &items[at] else {
                continue;
            };
            let class = *class;
            let alone = matches!(
                before,
                None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)
            );
            if class == Class::Bin && alone {
                if let Item::Atom(class, _) = &mut items[at] {
                    *class = Class::Ord;
                }
                before = Some(Class::Ord);
            } else {
                if matches!(class, Class::Rel | Class::Close | Class::Punct)
                    && let Some(last) = last
                    && let Item::Atom(class @ Class::Bin, _) = &mut items[last]
                {
                    *class = Class::Ord;
                }
                before = Some(class);
            }
            last = Some(at);
        }
        if let Some(last) = last
            && let Item::Atom(class @ Class::Bin, _) = &mut items[last]
        {
            *class = Class::Ord;
        }

        let size = self.size(s);
        let small = matches!(s.style, Style::Script | Style::Small);
        let mut done = Formula::default();
        let mut previous = lead;
        let alone = items.len() == 1;
        let mut waiting = 0.;
        let mut pieces: Vec<Piece> = vec![];
        let mut open = 0usize;
        for item in items {
            match item {
                Item::Space(width) => {
                    done.width += waiting + width * size;
                    waiting = 0.;
                }
                Item::Atom(class, mut part) => {
                    if let Some(previous) = previous {
                        done.width += gap(previous, class, small) * size;
                    }
                    // Slanted letters follow each other closely. Anything else needs the room.
                    if !(part.single && part.italic > 0. && class == Class::Ord) {
                        done.width += waiting;
                    }
                    waiting = part.italic;
                    if alone {
                        part.pieces.clear();
                        return Ok(part);
                    }
                    if class == Class::Close {
                        open = open.saturating_sub(1);
                    }
                    pieces.push(Piece {
                        x: done.width,
                        ink: done.ink.len(),
                        height: part.height,
                        depth: part.depth,
                        fold: matches!(class, Class::Rel | Class::Bin),
                        open,
                    });
                    if class == Class::Open {
                        open += 1;
                    }
                    let (at, wide) = (done.width, part.width);
                    done.hold(part.moved(at, 0.));
                    done.width += wide;
                    previous = Some(class);
                }
            }
        }
        done.italic = waiting;
        done.pieces = pieces;
        Ok(done)
    }
    fn items(
        &mut self,
        nodes: &[Node],
        s: Setting,
        colour: Option<u32>,
        items: &mut Vec<Item>,
    ) -> Result<()> {
        for node in nodes {
            match node {
                Node::Space(width) => items.push(Item::Space(*width)),
                Node::Styled(style, rest) => {
                    // The size of the letters changes, so its spaces are measured by it too.
                    if self.size(s.with(*style)) == self.size(s) {
                        self.items(rest, s.with(*style), colour, items)?;
                    } else {
                        let part = self.row(rest, s.with(*style), None)?;
                        items.push(Item::Atom(Class::Ord, painted(part, colour)));
                    }
                }
                Node::Coloured(own, rest) => self.items(rest, s, Some(*own), items)?,
                node => {
                    let (class, part) = self.atom(node, s)?;
                    items.push(Item::Atom(class, painted(part, colour)));
                }
            }
        }
        Ok(())
    }

    fn atom(&mut self, node: &Node, s: Setting) -> Result<(Class, Formula)> {
        let size = self.size(s);
        Ok(match node {
            // The prime of the font has its height for the line, not for a raised script.
            Node::Char { c: '′', .. } if s.style >= Style::Script => {
                let outer = if s.style == Style::Script {
                    1.
                } else {
                    self.size(s.with(Style::Script))
                };
                let up = f32::from(self.constants.superscript_shift_up().value) / self.unit;
                let part = self.character('′', outer)?;
                (Class::Ord, part.moved(0., -up * outer))
            }
            Node::Char { c, class } => {
                let mut part = self.character(*c, size)?;
                if *class == Class::Op {
                    if s.display() {
                        let tall =
                            f32::from(self.constants.display_operator_min_height()) / self.unit;
                        part = self.grown(*c, tall, size, true)?;
                    }
                    let shift = self.axis(s) - (part.height - part.depth) / 2.;
                    part = part.moved(0., shift);
                }
                (*class, part)
            }
            Node::Words {
                text, style, class, ..
            } => (*class, self.words(text, *style, size)?),
            Node::Group(body) => (Class::Ord, self.row(body, s, None)?),
            Node::Classed(class, body) => (*class, self.row(body, s, None)?),
            Node::Fraction {
                over,
                under,
                bar,
                fences,
                style,
            } => {
                let s = style.map_or(s, |style| s.with(style));
                let part = self.fraction(over, under, *bar, s)?;
                match fences {
                    None => (Class::Ord, part),
                    Some((open, close)) => {
                        let tall = self.around(&part, s);
                        let open = self.fence(*open, tall, s)?;
                        let close = self.fence(*close, tall, s)?;
                        (Class::Ord, join([open, part, close]))
                    }
                }
            }
            Node::Root { index, body } => (Class::Ord, self.root(index.as_deref(), body, s)?),
            Node::Scripts {
                base,
                sub,
                sup,
                limits,
            } => self.scripts(base, sub.as_deref(), sup.as_deref(), *limits, s)?,
            Node::Fenced {
                open,
                close,
                parts,
                middle,
            } => {
                let mut inside = vec![];
                for part in parts {
                    inside.push(self.row(part, s, Some(Class::Open))?);
                }
                let tall = inside
                    .iter()
                    .map(|part| self.around(part, s))
                    .fold(0., f32::max);
                let empty = 0.12 * size;
                let mut row = vec![match open {
                    Some(c) => self.fence(*c, tall, s)?,
                    None => Formula::space(empty),
                }];
                for (index, part) in inside.into_iter().enumerate() {
                    if index > 0 {
                        row.push(self.fence(middle[index - 1], tall, s)?);
                    }
                    let lean = part.italic;
                    row.push(part);
                    row.push(Formula::space(lean));
                }
                row.push(match close {
                    Some(c) => self.fence(*c, tall, s)?,
                    None => Formula::space(empty),
                });
                (Class::Inner, join(row))
            }
            Node::Large {
                c,
                size: step,
                class,
            } => {
                let tall = [1.2, 1.8, 2.4, 3.][usize::from(*step - 1).min(3)] * size;
                (*class, self.fence(*c, tall, s)?)
            }
            Node::Accent { mark, wide, body } => (Class::Ord, self.accent(*mark, *wide, body, s)?),
            Node::Cover { mark, above, body } => (Class::Ord, self.cover(*mark, *above, body, s)?),
            Node::Stack {
                base,
                above,
                below,
                class,
            } => {
                let base = self.row(base, s, None)?;
                let part = self.limits(base, below.as_deref(), above.as_deref(), s)?;
                (*class, part)
            }
            Node::Arrow { c, above, below } => {
                let script = s.script();
                let above = self.row(above, script, None)?;
                let below = match below {
                    Some(below) => Some(self.row(below, script.cramped(), None)?),
                    None => None,
                };
                let room = below
                    .iter()
                    .map(|part| part.width)
                    .fold(above.width, f32::max);
                let mut done = self.grown(*c, room + 0.9 * size, size, false)?;
                let gap = 0.12 * size;
                let (wide, top, bottom) = (done.width, done.height, done.depth);
                let x = (wide - above.width) / 2.;
                let y = top + gap + above.depth;
                done.hold(above.moved(x, y));
                if let Some(below) = below {
                    let x = (wide - below.width) / 2.;
                    let y = -bottom - gap - below.height;
                    done.hold(below.moved(x, y));
                }
                done.single = false;
                (Class::Rel, done)
            }
            Node::Table {
                rows,
                align,
                bars,
                rules,
                spread,
            } => (
                Class::Ord,
                self.table(rows, align, bars, rules, *spread, s)?,
            ),
            Node::Space(width) => (Class::Ord, Formula::space(*width * size)),
            Node::Styled(..) | Node::Coloured(..) => {
                (Class::Ord, self.row(std::slice::from_ref(node), s, None)?)
            }
            Node::Phantom {
                body,
                wide,
                tall,
                shown,
            } => {
                let mut part = self.row(body, s, None)?;
                if !shown {
                    part.ink.clear();
                }
                if !wide {
                    part.width = 0.;
                }
                if !tall {
                    (part.height, part.depth) = (0., 0.);
                }
                part.single = false;
                (Class::Ord, part)
            }
            Node::Boxed(body) => {
                let part = self.row(body, s, None)?;
                let (pad, line) = (0.3 * size, 0.045 * size);
                let (wide, high, low) = (
                    part.width + part.italic + 2. * pad,
                    part.height + pad,
                    part.depth + pad,
                );
                let mut done = part.moved(pad, 0.);
                (done.width, done.height, done.depth) = (wide, high, low);
                (done.italic, done.single) = (0., false);
                for (x, y, w, h) in [
                    (0., -low, wide, line),
                    (0., high - line, wide, line),
                    (0., -low, line, high + low),
                    (wide - line, -low, line, high + low),
                ] {
                    done.ink.push(Formula::rule(x, y, w, h));
                }
                (Class::Ord, done)
            }
            Node::Struck(body) => {
                let mut part = self.row(body, s, None)?;
                part.ink.push(Ink {
                    // Past the corners, or the stroke of an x would hide it.
                    x: -0.06 * size,
                    y: -part.depth - 0.1 * size,
                    shape: Shape::Line {
                        x: part.width + 0.12 * size,
                        y: part.total() + 0.2 * size,
                        width: 0.045 * size,
                    },
                    colour: None,
                });
                part.single = false;
                (Class::Ord, part)
            }
            Node::Not(next) => {
                if let Node::Char { c, class } = next.as_ref() {
                    let joined: Vec<char> = format!("{c}\u{338}").nfc().collect();
                    if let [c] = joined[..]
                        && FACE.glyph_index(c).is_some()
                    {
                        return Ok((*class, self.character(c, size)?));
                    }
                }
                let (class, mut part) = self.atom(next, s)?;
                let (middle, half) = ((part.height - part.depth) / 2., 0.38 * size);
                part.ink.push(Ink {
                    x: part.width / 2. - 0.17 * size,
                    y: middle - half,
                    shape: Shape::Line {
                        x: 0.34 * size,
                        y: 2. * half,
                        width: 0.05 * size,
                    },
                    colour: None,
                });
                (class, part)
            }
        })
    }

    fn fraction(
        &mut self,
        over: &[Node],
        under: &[Node],
        bar: bool,
        s: Setting,
    ) -> Result<Formula> {
        let c = self.constants;
        let inner = s.part_of_fraction();
        let top = self.row(over, inner, None)?;
        let bottom = self.row(under, inner.cramped(), None)?;
        let line = if bar {
            self.value(c.fraction_rule_thickness(), s)
        } else {
            0.
        };
        let axis = self.axis(s);
        let v = |value| self.value(value, s);
        let (mut up, mut down);
        if bar {
            let (gap_up, gap_down);
            if s.display() {
                up = v(c.fraction_numerator_display_style_shift_up());
                down = v(c.fraction_denominator_display_style_shift_down());
                gap_up = v(c.fraction_num_display_style_gap_min());
                gap_down = v(c.fraction_denom_display_style_gap_min());
            } else {
                up = v(c.fraction_numerator_shift_up());
                down = v(c.fraction_denominator_shift_down());
                gap_up = v(c.fraction_numerator_gap_min());
                gap_down = v(c.fraction_denominator_gap_min());
            }
            up = up.max(axis + line / 2. + gap_up + top.depth);
            down = down.max(bottom.height + gap_down + line / 2. - axis);
        } else {
            let gap;
            if s.display() {
                up = v(c.stack_top_display_style_shift_up());
                down = v(c.stack_bottom_display_style_shift_down());
                gap = v(c.stack_display_style_gap_min());
            } else {
                up = v(c.stack_top_shift_up());
                down = v(c.stack_bottom_shift_down());
                gap = v(c.stack_gap_min());
            }
            let missing = gap - ((up - top.depth) - (bottom.height - down));
            if missing > 0. {
                up += missing / 2.;
                down += missing / 2.;
            }
        }
        let side = 0.1 * self.size(s);
        let wide = (top.width + top.italic).max(bottom.width + bottom.italic);
        let mut done = Formula::space(wide + 2. * side);
        let x = side + (wide - top.width - top.italic) / 2.;
        done.hold(top.moved(x, up));
        let x = side + (wide - bottom.width - bottom.italic) / 2.;
        done.hold(bottom.moved(x, -down));
        if bar {
            done.ink
                .push(Formula::rule(side, axis - line / 2., wide, line));
        }
        Ok(done)
    }

    fn root(&mut self, index: Option<&[Node]>, body: &[Node], s: Setting) -> Result<Formula> {
        let c = self.constants;
        let body = self.row(body, s.cramped(), None)?;
        let gap = self.value(
            if s.display() {
                c.radical_display_style_vertical_gap()
            } else {
                c.radical_vertical_gap()
            },
            s,
        );
        let line = self.value(c.radical_rule_thickness(), s);
        let sign = self.grown('√', body.total() + gap + line, self.size(s), true)?;
        // What the sign has too much goes above and below the body.
        let spare = (sign.total() - body.total() - gap - line).max(0.) / 2.;
        let top = body.height + gap + spare + line;
        let shift = top - sign.height;
        let sign = sign.moved(0., shift);
        let mut done = Formula::default();
        let mut x = 0.;
        if let Some(index) = index {
            let index = self.row(index, s.with(Style::Small).cramped(), None)?;
            let raise = f32::from(c.radical_degree_bottom_raise_percent()) / 100. * sign.total()
                - sign.depth;
            let before = self.value(c.radical_kern_before_degree(), s);
            let after = self.value(c.radical_kern_after_degree(), s);
            x = (before + index.width + after).max(0.);
            let place = (x - after - index.width).max(0.);
            let up = raise + index.depth;
            done.hold(index.moved(place, up));
        }
        let wide = sign.width;
        done.hold(sign.moved(x, 0.));
        x += wide;
        let long = body.width + body.italic;
        done.ink
            .push(Formula::rule(x - 0.005, top - line, long + 0.005, line));
        done.height = done
            .height
            .max(top + self.value(c.radical_extra_ascender(), s));
        done.hold(body.moved(x, 0.));
        done.width = x + long;
        Ok(done)
    }

    fn scripts(
        &mut self,
        base: &Node,
        sub: Option<&[Node]>,
        sup: Option<&[Node]>,
        limits: Option<bool>,
        s: Setting,
    ) -> Result<(Class, Formula)> {
        let (class, part) = self.atom(base, s)?;
        let stands = match base {
            Node::Char {
                c,
                class: Class::Op,
            } => s.display() && !('∫'..='∳').contains(c),
            Node::Words { limits, .. } => *limits && s.display(),
            Node::Cover {
                mark: Cover::Brace | Cover::Bracket,
                ..
            } => true,
            Node::Classed(Class::Op, _) => s.display(),
            _ => false,
        };
        if limits.unwrap_or(stands) {
            return Ok((class, self.limits(part, sub, sup, s)?));
        }
        let c = self.constants;
        let script = s.script();
        // The scripts of a character start from fixed heights, others from the edges of the box.
        let simple = part.single && class != Class::Op;
        let sup = match sup {
            Some(sup) => Some(self.row(sup, script, None)?),
            None => None,
        };
        let sub = match sub {
            Some(sub) => Some(self.row(sub, script.cramped(), None)?),
            None => None,
        };
        let v = |value| self.value(value, s);
        let mut up = v(if s.cramped {
            c.superscript_shift_up_cramped()
        } else {
            c.superscript_shift_up()
        });
        let mut down = v(c.subscript_shift_down());
        if !simple {
            up = up.max(part.height - v(c.superscript_baseline_drop_max()));
            down = down.max(part.depth + v(c.subscript_baseline_drop_min()));
        }
        if let Some(sup) = &sup {
            up = up.max(sup.depth + v(c.superscript_bottom_min()));
        }
        if let Some(sub) = &sub {
            down = down.max(sub.height - v(c.subscript_top_max()));
        }
        if let (Some(sup), Some(sub)) = (&sup, &sub) {
            let gap = (up - sup.depth) - (sub.height - down);
            let least = v(c.sub_superscript_gap_min());
            if gap < least {
                down += least - gap;
                let low = v(c.superscript_bottom_max_with_subscript()) - (up - sup.depth);
                if low > 0. {
                    up += low;
                    down -= low;
                }
            }
        }
        let after = v(c.space_after_script());
        let (wide, lean) = (part.width, part.italic);
        let mut done = part;
        let mut end = wide;
        if let Some(sup) = sup {
            // The top of a large integral leans to the right, its foot to the left.
            let x = wide + if class == Class::Op { 0. } else { lean };
            end = end.max(x + sup.width + sup.italic);
            done.hold(sup.moved(x, up));
        }
        if let Some(sub) = sub {
            let x = wide - if class == Class::Op { lean } else { 0. };
            end = end.max(x + sub.width + sub.italic);
            done.hold(sub.moved(x, -down));
        }
        done.width = end + after;
        (done.italic, done.single, done.attach) = (0., false, None);
        Ok((class, done))
    }

    fn limits(
        &mut self,
        base: Formula,
        below: Option<&[Node]>,
        above: Option<&[Node]>,
        s: Setting,
    ) -> Result<Formula> {
        let c = self.constants;
        let script = s.script();
        let above = match above {
            Some(above) => Some(self.row(above, script, None)?),
            None => None,
        };
        let below = match below {
            Some(below) => Some(self.row(below, script.cramped(), None)?),
            None => None,
        };
        let v = |value| self.value(value, s);
        let wide = [Some(&base), above.as_ref(), below.as_ref()]
            .into_iter()
            .flatten()
            .map(|part| part.width)
            .fold(0., f32::max);
        let lean = base.italic / 2.;
        let (top, bottom) = (base.height, base.depth);
        let x = (wide - base.width) / 2.;
        let mut done = base.moved(x, 0.);
        done.width = wide;
        if let Some(above) = above {
            let up = top
                + (above.depth + v(c.upper_limit_gap_min()))
                    .max(v(c.upper_limit_baseline_rise_min()));
            let x = (wide - above.width) / 2. + lean;
            done.hold(above.moved(x, up));
        }
        if let Some(below) = below {
            let down = bottom
                + (below.height + v(c.lower_limit_gap_min()))
                    .max(v(c.lower_limit_baseline_drop_min()));
            let x = (wide - below.width) / 2. - lean;
            done.hold(below.moved(x, -down));
        }
        (done.italic, done.single, done.attach) = (0., false, None);
        Ok(done)
    }

    fn accent(&mut self, mark: char, wide: bool, body: &[Node], s: Setting) -> Result<Formula> {
        let size = self.size(s);
        let body = self.row(body, s.cramped(), None)?;
        let sign = if wide {
            // The widest form that does not reach over the body.
            let id = FACE.glyph_index(mark).context("no accent")?;
            let mut best = self.glyph(id, size)?;
            let forms = self
                .table
                .variants
                .and_then(|v| v.horizontal_constructions.get(id));
            let arrow = matches!(mark, '\u{20d7}' | '\u{20d6}' | '\u{20e1}');
            if arrow {
                best = self.grown(mark, body.width, size, false)?;
            } else {
                for form in forms.iter().flat_map(|forms| forms.variants) {
                    if f32::from(form.advance_measurement) / self.unit * size > body.width * 1.05 {
                        break;
                    }
                    best = self.glyph(form.variant_glyph, size)?;
                }
            }
            best
        } else {
            self.character(mark, size)?
        };
        // The marks combine with a character before them, so their ink may start left of zero.
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for ink in &sign.ink {
            if let Shape::Glyph { id, size } = ink.shape
                && let Some(area) = FACE.glyph_bounding_box(GlyphId(id))
            {
                left = left.min(ink.x + f32::from(area.x_min) / self.unit * size);
                right = right.max(ink.x + f32::from(area.x_max) / self.unit * size);
            }
        }
        let own = if wide {
            (left + right) / 2.
        } else {
            sign.attach.unwrap_or((left + right) / 2.)
        };
        let place = if wide {
            body.width / 2.
        } else {
            body.attach.unwrap_or((body.width + body.italic) / 2.)
        };
        let base = self.value(self.constants.accent_base_height(), s);
        let up = (body.height - base).max(0.);
        let (italic, wide) = (body.italic, body.width);
        let mut done = body;
        done.hold(sign.moved(place - own, up));
        (done.width, done.italic, done.single) = (wide, italic, false);
        Ok(done)
    }

    fn cover(&mut self, mark: Cover, above: bool, body: &[Node], s: Setting) -> Result<Formula> {
        let c = self.constants;
        let size = self.size(s);
        let mut done = self.row(body, if above { s.cramped() } else { s }, None)?;
        done.width += done.italic;
        (done.italic, done.single, done.attach) = (0., false, None);
        let wide = done.width;
        if mark == Cover::Line {
            let (gap, line, extra) = if above {
                (
                    self.value(c.overbar_vertical_gap(), s),
                    self.value(c.overbar_rule_thickness(), s),
                    self.value(c.overbar_extra_ascender(), s),
                )
            } else {
                (
                    self.value(c.underbar_vertical_gap(), s),
                    self.value(c.underbar_rule_thickness(), s),
                    self.value(c.underbar_extra_descender(), s),
                )
            };
            if above {
                let y = done.height + gap;
                done.ink.push(Formula::rule(0., y, wide, line));
                done.height = y + line + extra;
            } else {
                let y = done.depth + gap + line;
                done.ink.push(Formula::rule(0., -y, wide, line));
                done.depth = y + extra;
            }
            return Ok(done);
        }
        let c = match (mark, above) {
            (Cover::Brace, true) => '⏞',
            (Cover::Brace, false) => '⏟',
            (_, true) => '⎴',
            (_, false) => '⎵',
        };
        let sign = self.grown(c, wide, size, false)?;
        let x = (wide - sign.width) / 2.;
        let gap = 0.08 * size;
        let y = if above {
            done.height + gap + sign.depth
        } else {
            -done.depth - gap - sign.height
        };
        done.hold(sign.moved(x, y));
        Ok(done)
    }

    fn table(
        &mut self,
        rows: &[Vec<Vec<Node>>],
        align: &[Align],
        bars: &[bool],
        rules: &[bool],
        spread: Spread,
        s: Setting,
    ) -> Result<Formula> {
        let inner = match spread {
            Spread::Pairs => s.with(Style::Display),
            Spread::Small => s.script(),
            _ => s.with(s.style.max(Style::Text)),
        };
        let size = self.size(inner);
        let (between, high, low, extra) = match spread {
            Spread::Matrix => (1., 0.84, 0.36, 0.),
            Spread::Cases => (1., 0.95, 0.45, 0.),
            Spread::Pairs => (0., 0.84, 0.36, 0.3),
            Spread::Small => (0.4, 0.7, 0.2, 0.),
        };
        let mut widths = vec![0f32; align.len()];
        let mut cells = vec![];
        for row in rows {
            let mut line = vec![];
            for (column, cell) in row.iter().enumerate() {
                // A relation at the start of a second column keeps its distance.
                let lead = (spread == Spread::Pairs && column % 2 == 1).then_some(Class::Ord);
                let part = self.row(cell, inner, lead)?;
                widths[column] = widths[column].max(part.width + part.italic);
                line.push(part);
            }
            cells.push(line);
        }
        let mut lefts = vec![];
        let mut x = 0.;
        for (column, width) in widths.iter().enumerate() {
            if column > 0 {
                x += size
                    * if spread == Spread::Pairs && column % 2 == 0 {
                        2.
                    } else {
                        between
                    };
            }
            lefts.push(x);
            x += width;
        }
        let edge = if bars.iter().any(|bar| *bar) || rules.iter().any(|rule| *rule) {
            0.5 * size
        } else {
            0.
        };
        let whole = x + 2. * edge;
        let mut done = Formula::space(whole);
        let line = 0.045 * size;
        let mut y = 0.;
        let mut lines = vec![];
        for (index, row) in cells.into_iter().enumerate() {
            if rules.get(index) == Some(&true) {
                lines.push(y);
            }
            let up = row
                .iter()
                .map(|part| part.height + 0.08 * size)
                .fold(high * size, f32::max);
            let down = row
                .iter()
                .map(|part| part.depth + 0.08 * size)
                .fold(low * size, f32::max);
            y -= up + if index > 0 { extra * size } else { 0. };
            for (column, part) in row.into_iter().enumerate() {
                let free = widths[column] - part.width - part.italic;
                let x = edge
                    + lefts[column]
                    + match align[column] {
                        Align::Left => 0.,
                        Align::Center => free / 2.,
                        Align::Right => free,
                    };
                done.take(part.moved(x, y));
            }
            y -= down;
        }
        if rules.last() == Some(&true) && rules.len() > 1 {
            lines.push(y);
        }
        for at in lines {
            done.ink
                .push(Formula::rule(0., at - line / 2., whole, line));
        }
        for (column, _) in bars.iter().enumerate().filter(|(_, bar)| **bar) {
            let at = if column == 0 {
                line / 2.
            } else if column >= widths.len() {
                whole - line / 2.
            } else {
                edge + lefts[column] - between * size / 2.
            };
            done.ink.push(Formula::rule(at - line / 2., y, line, -y));
        }
        (done.height, done.depth) = (0., -y);
        let shift = self.axis(s) - y / 2.;
        Ok(done.moved(0., shift))
    }
}

fn painted(mut part: Formula, colour: Option<u32>) -> Formula {
    if let Some(colour) = colour {
        for ink in &mut part.ink {
            ink.colour.get_or_insert(colour);
        }
    }
    part
}
fn join(parts: impl IntoIterator<Item = Formula>) -> Formula {
    let mut done = Formula::default();
    for part in parts {
        let (at, wide) = (done.width, part.width);
        done.hold(part.moved(at, 0.));
        done.width += wide;
    }
    done
}

/// The space between two atoms in em. Small formulas keep only the space around operators.
fn gap(left: Class, right: Class, small: bool) -> f32 {
    use Class::*;
    const THIN: f32 = 1. / 6.;
    const MEDIUM: f32 = 2. / 9.;
    const THICK: f32 = 5. / 18.;
    let keep = |space: f32| if small { 0. } else { space };
    match (left, right) {
        (Op, Ord | Op) | (Ord | Close | Inner, Op) => THIN,
        (Op, Rel) | (Rel, Op) => keep(THICK),
        (Op, Inner) | (Punct, _) => keep(THIN),
        (Bin, Ord | Op | Open | Inner) | (Ord | Close | Inner, Bin) => keep(MEDIUM),
        (Rel, Ord | Open | Inner) | (Ord | Close | Inner, Rel) => keep(THICK),
        (Ord | Close, Inner) | (Inner, Ord | Open | Punct | Inner) => keep(THIN),
        _ => 0.,
    }
}
