//! Pictures, tables, formulas and embedded notes in the live preview. The text of the note stays
//! as it is. A tag makes the characters of such a block tiny, another one leaves the room, and the
//! block is drawn there with every frame, so that it moves with the text while someone types.
use super::*;
use crate::look::color;
use crate::presentation::{
    Drawing, Link, Look, SIGN, Signs, cell_formula, cell_picture, cell_size, cell_words,
    draw_signs, is_file, kind_of, loader_for, no_picture, short_lines, thumbnail,
};
use gtk::{graphene::Rect, pango};
use sanukite::markdown::{Formula, Table};
use std::collections::HashMap;

const PAD: (f32, f32) = (11., 6.);
const NARROWEST: f32 = 64.;

/// What stands in the place of a part of the source.
pub(crate) enum Art {
    Picture(gdk::Texture, (i32, i32)),
    Formula(Drawing, f64),
    Table(Rc<Grid>),
    Note(Rc<Card>),
    /// What the name of a character, as `&copy;`, stands for.
    Letter(pango::Layout),
}

struct Item {
    mark: gtk::TextMark,
    end: gtk::TextMark,
    art: Art,
    /// Takes the whole width, below the first line of its source.
    block: bool,
    /// The source stays in sight above it.
    beneath: bool,
    /// The byte offsets of the cells of a table begin here.
    cells: Vec<Vec<i32>>,
}

#[derive(Default)]
pub(crate) struct Live {
    items: RefCell<Vec<Item>>,
    tags: RefCell<Vec<gtk::TextTag>>,
    /// By target, width and scale. None is a picture that cannot be shown.
    pictures: RefCell<HashMap<String, Known<(gdk::Texture, (i32, i32))>>>,
    /// By note and target.
    notes: RefCell<HashMap<String, Known<Quoted>>>,
    tables: RefCell<HashMap<String, Rc<Grid>>>,
    cards: RefCell<HashMap<String, Rc<Card>>>,
    loading: Cell<bool>,
}
/// The words of the link, and the path and the text of the note.
struct Quoted {
    target: String,
    path: String,
    text: String,
    formulas: Vec<Formula>,
}
struct Known<T> {
    found: Option<T>,
    fresh: bool,
}

/// What a pass over the visible lines found but does not have yet.
#[derive(Default)]
pub(crate) struct Wanted {
    pictures: Vec<(String, String)>,
    notes: Vec<(String, String)>,
    formulas: Vec<(Value, String)>,
}
impl Wanted {
    fn is_empty(&self) -> bool {
        self.pictures.is_empty() && self.notes.is_empty() && self.formulas.is_empty()
    }
}

/// A block of the source and what is known about it.
pub(crate) struct Place {
    pub start: i32,
    pub end: i32,
    pub block: bool,
    pub beneath: bool,
    pub cells: Vec<Vec<i32>>,
}

/// Row, column, the picture and its size.
type Framed = Vec<(usize, usize, gdk::Texture, (i32, i32))>;

/// The bytes of the text of a cell that lead somewhere.
type Ways = Vec<(std::ops::Range<i32>, Way)>;

/// A table with the place of every cell.
pub(crate) struct Grid {
    columns: Vec<f32>,
    rows: Vec<f32>,
    cells: Vec<Vec<(pango::Layout, f32, Ways)>>,
    /// The formulas in the text of cells: row and column.
    signs: HashMap<(usize, usize), Signs>,
    /// Pictures that stand in the place of the text of their cells: row, column, size.
    pictures: Vec<(usize, usize, gdk::Texture, (f32, f32))>,
    /// Less than 1 where even the narrowest columns are too many for the page.
    zoom: f32,
}

/// The widths of the columns: what they ask for, and where that is too much, the widest ones wrap.
/// None gets narrower than a formula in it.
fn share(wanted: &[f32], least: &[f32], room: f32) -> Vec<f32> {
    let total = |limit: f32| wanted.iter().map(|w| w.min(limit)).sum::<f32>();
    let mut limit = wanted.iter().copied().fold(0., f32::max);
    while limit > NARROWEST && total(limit) > room {
        limit -= 4.;
    }
    let least = least.iter().copied().chain(std::iter::repeat(0.));
    let widths = wanted.iter().zip(least);
    widths.map(|(w, least)| w.min(limit).max(least)).collect()
}

impl Grid {
    fn new(
        view: &gtk::TextView,
        table: &Table,
        room: f32,
        link: &str,
        dark: bool,
        framed: Framed,
        mut formula: impl FnMut(&str) -> Option<Drawing>,
    ) -> Self {
        let count = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut wanted = vec![0f32; count];
        let mut least = vec![0f32; count];
        let mut signs = HashMap::new();
        let mut cells = vec![];
        for (y, row) in table.rows.iter().enumerate() {
            let mut line = vec![];
            for (x, cell) in row.iter().enumerate() {
                let layout = view.create_pango_layout(None);
                let (mut text, own) = cell_words(cell, Some(link), dark, &mut formula);
                if y == 0 {
                    text = format!("<b>{text}</b>");
                }
                embed::show(&layout, &text, &own);
                let mut ways = vec![];
                let mut at = 0;
                for piece in &cell.pieces {
                    let drawn = own.iter().any(|(byte, _)| *byte as i32 == at);
                    let long = if drawn { SIGN.len() } else { piece.text.len() };
                    let end = at + long as i32;
                    ways.extend(Way::of(piece).map(|way| (at..end, way)));
                    at = end;
                }
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_alignment(match table.align.get(x) {
                    Some(&"center") => pango::Alignment::Center,
                    Some(&"right") => pango::Alignment::Right,
                    _ => pango::Alignment::Left,
                });
                let width = layout.pixel_size().0 as f32 + 2. * PAD.0 + 2.;
                wanted[x] = wanted[x].max(width);
                for (_, page) in &own {
                    least[x] = least[x].max(page.width as f32 + 2. * PAD.0 + 4.);
                }
                if !own.is_empty() {
                    signs.insert((y, x), own);
                }
                line.push((layout, ways));
            }
            cells.push(line);
        }
        for (_, x, _, (width, _)) in &framed {
            wanted[*x] = wanted[*x].max(*width as f32 + 2. * PAD.0 + 2.);
        }
        let widths = share(&wanted, &least, room - 1.);
        let mut columns = vec![0.];
        for width in &widths {
            columns.push(columns.last().unwrap_or(&0.) + width.round());
        }
        let mut rows = vec![0.];
        let pictures: Vec<_> = framed
            .into_iter()
            .map(|(y, x, texture, (width, height))| {
                let room = columns[x + 1] - columns[x] - 2. * PAD.0 - 1.;
                let scale = (room / width as f32).min(1.);
                let size = (width as f32 * scale, height as f32 * scale);
                (y, x, texture, size)
            })
            .collect();
        let cells = cells
            .into_iter()
            .enumerate()
            .map(|(y, line)| {
                let own = pictures.iter().filter(|picture| picture.0 == y);
                let mut height = own.map(|picture| picture.3.1).fold(0f32, f32::max);
                let line: Vec<_> = line
                    .into_iter()
                    .enumerate()
                    .map(|(x, (layout, ways))| {
                        let width = columns[x + 1] - columns[x] - 2. * PAD.0 - 1.;
                        layout.set_width((width.max(8.) as i32) * pango::SCALE);
                        height = height.max(layout.pixel_size().1 as f32);
                        (layout, columns[x] + PAD.0 + 1., ways)
                    })
                    .collect();
                rows.push(rows.last().unwrap_or(&0.) + height + 2. * PAD.1 + 1.);
                line
            })
            .collect();
        let whole = columns.last().unwrap_or(&0.) + 1.;
        Self {
            columns,
            rows,
            cells,
            signs,
            pictures,
            zoom: (room / whole).clamp(0.6, 1.),
        }
    }
    fn width(&self) -> f32 {
        (self.columns.last().copied().unwrap_or(0.) + 1.) * self.zoom
    }
    fn height(&self) -> f32 {
        (self.rows.last().copied().unwrap_or(0.) + 1.) * self.zoom
    }
    /// The cell at a place, or the nearest one.
    fn cell_at(&self, x: f32, y: f32) -> (usize, usize) {
        let find = |edges: &[f32], at: f32| {
            let after = edges.partition_point(|edge| *edge <= at);
            after.saturating_sub(1).min(edges.len().saturating_sub(2))
        };
        (
            find(&self.rows, y / self.zoom),
            find(&self.columns, x / self.zoom),
        )
    }
    /// Where a text stands in its row: in the middle.
    fn inside(&self, row: usize, layout: &pango::Layout) -> f32 {
        let room = self.rows[row + 1] - self.rows[row] - 1.;
        self.rows[row] + 1. + ((room - layout.pixel_size().1 as f32) / 2.).floor()
    }
    /// The link at a place, or that of a picture where those are wanted.
    fn way_at(&self, x: f32, y: f32, pictures: bool) -> Option<Way> {
        let (row, column) = self.cell_at(x, y);
        let (layout, left, ways) = self.cells.get(row)?.get(column)?;
        if self.framed(row, column) {
            let way = ways.first().filter(|_| pictures);
            return way.map(|(_, way)| way.clone());
        }
        let units = |at: f32| (at * pango::SCALE as f32) as i32;
        let (inside, byte, _) = layout.xy_to_index(
            units(x / self.zoom - left),
            units(y / self.zoom - self.inside(row, layout)),
        );
        let way = ways.iter().find(|(place, _)| place.contains(&byte));
        way.filter(|_| inside).map(|(_, way)| way.clone())
    }
    fn framed(&self, row: usize, column: usize) -> bool {
        self.pictures.iter().any(|p| (p.0, p.1) == (row, column))
    }
    fn draw(&self, to: &gtk::Snapshot, left: f32, top: f32, room: f32, look: &look::Palette) {
        let (width, height) = (self.width() / self.zoom, self.height() / self.zoom);
        let (ink, rule) = (color(look.ink), color(look.rule));
        to.save();
        to.translate(&gtk::graphene::Point::new(left, top));
        to.scale(self.zoom, self.zoom);
        let (left, top) = (0., 0.);
        to.push_clip(&Rect::new(0., 0., width.min(room / self.zoom), height));
        let head = self.rows.get(1).copied().unwrap_or(0.);
        to.append_color(&color(look.panel), &Rect::new(left, top, width, head));
        for x in &self.columns {
            to.append_color(&rule, &Rect::new(left + x, top, 1., height));
        }
        for y in &self.rows {
            to.append_color(&rule, &Rect::new(left, top + y, width, 1.));
        }
        for (y, line) in self.cells.iter().enumerate() {
            for (column, (layout, x, _)) in line.iter().enumerate() {
                if self.framed(y, column) {
                    continue;
                }
                to.save();
                to.translate(&gtk::graphene::Point::new(
                    left + x,
                    top + self.inside(y, layout),
                ));
                to.append_layout(layout, &ink);
                if let Some(signs) = self.signs.get(&(y, column)) {
                    draw_signs(to, layout, signs);
                }
                to.restore();
            }
        }
        for (y, x, texture, (width, height)) in &self.pictures {
            let room = self.rows[y + 1] - self.rows[*y] - 1.;
            let spare = self.columns[x + 1] - self.columns[*x] - 2. * PAD.0 - 1. - width;
            let part = match self.cells[*y][*x].0.alignment() {
                pango::Alignment::Center => 0.5,
                pango::Alignment::Right => 1.,
                _ => 0.,
            };
            let place = Rect::new(
                (self.columns[*x] + PAD.0 + 1. + spare * part).round(),
                (self.rows[*y] + 1. + (room - height) / 2.).round(),
                *width,
                *height,
            );
            to.append_texture(texture, &place);
        }
        to.pop();
        to.restore();
    }
}

/// The text of another note, with its name above it.
pub(crate) struct Card {
    title: pango::Layout,
    text: pango::Layout,
    /// The formulas in the text.
    signs: Signs,
    height: f32,
}
impl Card {
    fn new(
        view: &gtk::TextView,
        note: &Quoted,
        ink: embed::Ink,
        room: f32,
        drawn: impl Fn(&Formula) -> Option<Drawing>,
    ) -> Self {
        let width = ((room - 30.).max(60.) as i32) * pango::SCALE;
        let title = view.create_pango_layout(Some(&note.target));
        let styles = pango::AttrList::new();
        styles.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
        title.set_attributes(Some(&styles));
        title.set_width(width);
        title.set_ellipsize(pango::EllipsizeMode::Middle);
        let text = view.create_pango_layout(None);
        let space = embed::Room {
            view,
            width: width / pango::SCALE,
        };
        let (words, _, pages) =
            embed::markup(&note.text, &note.path, ink, false, Some(space), &drawn);
        text.set_markup(&words);
        let signs = embed::places(&text.text(), pages);
        embed::show(&text, &words, &signs);
        text.set_width(width);
        text.set_wrap(pango::WrapMode::WordChar);
        let height = (title.pixel_size().1 + text.pixel_size().1) as f32 + 22.;
        Self {
            title,
            text,
            signs,
            height,
        }
    }
    fn draw(&self, to: &gtk::Snapshot, left: f32, top: f32, room: f32, look: &look::Palette) {
        to.append_color(&color(look.panel), &Rect::new(left, top, room, self.height));
        let bar = color(look.jade).with_alpha(0.45);
        to.append_color(&bar, &Rect::new(left, top, 3., self.height));
        let mut y = top + 8.;
        let none = vec![];
        for (layout, ink, signs) in [
            (&self.title, look.jade, &none),
            (&self.text, look.ink, &self.signs),
        ] {
            to.save();
            to.translate(&gtk::graphene::Point::new(left + 15., y));
            to.append_layout(layout, &color(ink));
            draw_signs(to, layout, signs);
            to.restore();
            y += layout.pixel_size().1 as f32 + 5.;
        }
    }
}

/// The character of a source that is as wide as what is drawn in its place. It is neither raised
/// nor lowered.
fn wide_one(start: &gtk::TextIter) -> gtk::TextIter {
    let mut at = *start;
    at.forward_chars(if start.char() == '!' { 2 } else { 1 });
    at
}

/// Raised characters make a line higher above. Pango 1.52 makes it higher below instead, so this
/// asks once: 1, or -1 where it is the other way round.
fn upwards(view: &gtk::TextView) -> f64 {
    thread_local! {
        static SIGN: Cell<f64> = const { Cell::new(0.) };
    }
    if SIGN.get() == 0. {
        let layout = view.create_pango_layout(Some("aa"));
        let plain = layout.baseline();
        let mut raised = pango::AttrInt::new_rise(100 * pango::SCALE);
        raised.set_end_index(1);
        let styles = pango::AttrList::new();
        styles.insert(raised);
        layout.set_attributes(Some(&styles));
        SIGN.set(if layout.baseline() > plain { 1. } else { -1. });
    }
    SIGN.get()
}

impl Art {
    /// The width, and how far it reaches above and below the line of the text.
    fn size(&self) -> (f64, f64, f64) {
        match self {
            Self::Picture(_, (width, height)) => (f64::from(*width), f64::from(*height), 0.),
            Self::Formula(page, scale) => (
                page.width * scale,
                (page.height - page.depth) * scale,
                page.depth * scale,
            ),
            Self::Table(grid) => (f64::from(grid.width()), f64::from(grid.height()), 0.),
            Self::Note(card) => (0., f64::from(card.height), 0.),
            Self::Letter(word) => {
                let (width, height) = word.pixel_size();
                let above = word.baseline() / pango::SCALE;
                (width.into(), above.into(), (height - above).into())
            }
        }
    }
}

impl Ui {
    fn live_room(&self) -> f32 {
        let width = self.source_pane.hadjustment().page_size() as i32;
        let margins = self.edit.left_margin() + self.edit.right_margin();
        (width - margins).max(120) as f32
    }

    /// Whether the size of the page is another one than the blocks were made for.
    pub fn redraw_live(&self) {
        if self.mode.get() == Mode::Live {
            self.forget_visible();
            self.schedule_styles();
        }
    }

    /// Files may have changed. What is shown stays until the new one is there.
    pub fn renew_live(&self) {
        for known in self.live.pictures.borrow_mut().values_mut() {
            known.fresh = false;
        }
        for known in self.live.notes.borrow_mut().values_mut() {
            known.fresh = false;
        }
        self.redraw_live();
    }

    pub fn clear_blocks(&self, start: &gtk::TextIter, end: &gtk::TextIter) {
        let buffer = self.text();
        let tags = self.live.tags.take();
        if !tags.is_empty() {
            let lines = short_lines(buffer.upcast_ref(), start.offset(), end.offset());
            for (from, to) in lines {
                for tag in &tags {
                    buffer.remove_tag(tag, &from, &to);
                }
            }
        }
        for item in self.live.items.take() {
            buffer.delete_mark(&item.mark);
            buffer.delete_mark(&item.end);
        }
    }

    fn live_tag(&self, name: String, properties: &[(&str, &dyn ToValue)]) -> gtk::TextTag {
        let table = self.text().tag_table();
        let tag = table.lookup(&name).unwrap_or_else(|| {
            let tag = gtk::TextTag::new(Some(&name));
            for (name, value) in properties {
                tag.set_property_from_value(name, &value.to_value());
            }
            table.add(&tag);
            tag
        });
        let mut used = self.live.tags.borrow_mut();
        if !used.contains(&tag) {
            used.push(tag.clone());
        }
        tag
    }

    /// Takes the source of a block out of sight and leaves the room for what is drawn there.
    pub fn place_block(&self, place: Place, art: Art) {
        let buffer = self.text();
        let (width, above, below) = art.size();
        let (from, to) = (
            buffer.iter_at_offset(place.start),
            buffer.iter_at_offset(place.end),
        );
        let fold = self.live_tag(
            "fold".into(),
            &[
                ("scale", &0.001f64),
                ("foreground", &"rgba(0,0,0,0)"),
                ("underline", &pango::Underline::None),
                ("pixels-above-lines", &0i32),
                ("pixels-inside-wrap", &0i32),
            ],
        );
        // The room above and below a paragraph is that of its first character.
        let mut line = from;
        line.set_line_offset(0);
        if !place.beneath {
            buffer.apply_tag(&fold, if place.block { &line } else { &from }, &to);
        }
        if place.beneath {
            let height = (above + below).ceil() as i32 + 8;
            let room = self.live_tag(format!("room-{height}"), &[("pixels-below-lines", &height)]);
            let mut end = line;
            end.forward_char();
            buffer.apply_tag(&room, &line, &end);
        } else if place.block {
            let flat = self.live_tag("flat".into(), &[("pixels-below-lines", &0i32)]);
            buffer.apply_tag(&flat, &line, &to);
            let height = (above + below).ceil() as i32 + 8;
            let room = self.live_tag(format!("room-{height}"), &[("pixels-below-lines", &height)]);
            // The newest tag of a table decides, whichever was made first.
            buffer.remove_tag(&flat, &line, &{
                let mut end = line;
                end.forward_char();
                end
            });
            let mut end = line;
            end.forward_char();
            buffer.apply_tag(&room, &line, &end);
        } else {
            let unit = f64::from(pango::SCALE);
            let wide = (width * unit) as i32;
            let raise = unit * upwards(self.edit.upcast_ref());
            let rise = (above * raise) as i32;
            let sink = -(below * raise) as i32;
            // The line does not break inside of the source, so the room stays in one piece. Pango
            // leaves out half of the spacing at the edge of a line, and the character with it is
            // never there.
            let whole = self.live_tag("whole".into(), &[("allow-breaks", &false)]);
            buffer.apply_tag(&whole, &from, &to);
            let mut at = wide_one(&from);
            if from.char() == '!' {
                // A line may end behind an exclamation mark and never begins with one, so the
                // bracket belongs to it, and the start of a word lets a line begin there.
                let (mut first, mut last) = (from, at);
                let joined = at.char().is_alphanumeric();
                if joined {
                    // The word would end between the bracket and the letter as well.
                    first.backward_char();
                    last = from;
                }
                if !from.starts_line() && (!joined || !first.char().is_ascii_alphanumeric()) {
                    let word = self.live_tag("word".into(), &[("word", &true)]);
                    buffer.apply_tag(&word, &first, &last);
                }
            }
            let tags = [
                self.live_tag(format!("rise-{rise}"), &[("rise", &rise)]),
                self.live_tag(format!("wide-{wide}"), &[("letter-spacing", &wide)]),
                self.live_tag(format!("rise-{sink}"), &[("rise", &sink)]),
            ];
            buffer.apply_tag(&tags[0], &from, &at);
            for tag in &tags[1..] {
                let mut next = at;
                next.forward_char();
                buffer.apply_tag(tag, &at, &next);
                at = next;
            }
        }
        self.live.items.borrow_mut().push(Item {
            mark: buffer.create_mark(None, &from, false),
            end: buffer.create_mark(None, &to, true),
            art,
            block: place.block,
            beneath: place.beneath,
            cells: place.cells,
        });
    }

    pub fn table_art(&self, table: &Table, source: &str, wanted: &mut Wanted) -> Art {
        let view: &gtk::TextView = self.edit.upcast_ref();
        let room = self.live_room();
        let font = view.pango_context().font_description();
        let font = font.map(|font| font.to_string()).unwrap_or_default();
        let link = self.palette.get().jade;
        let dark = self.palette.get().dark();
        let mut framed = vec![];
        if source.contains('!') {
            for (y, row) in table.rows.iter().enumerate() {
                for (x, cell) in row.iter().enumerate() {
                    let raw = source.get(cell.start - table.start..cell.end - table.start);
                    let picture = raw.and_then(|raw| cell_picture(cell, raw));
                    if let Some((target, asked)) = picture
                        && let Some(Art::Picture(texture, size)) =
                            self.picture_art(&target, asked, wanted)
                    {
                        framed.push((y, x, texture, cell_size(size, asked)));
                    }
                }
            }
        }
        // A picture that is read again is another object.
        let came: Vec<_> = framed.iter().map(|f| (f.0, f.1, f.2.as_ptr())).collect();
        let look = self.formula_look();
        let formulas = table.rows.iter().flatten().flat_map(|cell| &cell.pieces);
        let formulas = formulas.filter(|piece| piece.look.contains(&"math"));
        let mut drawn = HashMap::new();
        for piece in formulas {
            let math = cell_formula(&piece.text);
            if let Some(Art::Formula(page, _)) = self.formula_art(&math, &look, wanted) {
                drawn.insert(piece.text.clone(), page);
            }
        }
        let signs = drawn.len();
        let key = format!("{room} {font} {link} {look:?} {signs} {came:?} {source}");
        let mut known = self.live.tables.borrow_mut();
        if known.len() > 80 && !known.contains_key(&key) {
            known.clear();
        }
        let grid = known.entry(key).or_insert_with(|| {
            let formula = |tex: &str| drawn.get(tex).cloned();
            Rc::new(Grid::new(view, table, room, link, dark, framed, formula))
        });
        Art::Table(grid.clone())
    }

    /// A letter that looks as the words around it, which have these tags.
    pub fn letter_art<'a>(&self, letter: char, looks: impl Iterator<Item = &'a str>) -> Art {
        let word = self.edit.create_pango_layout(Some(&letter.to_string()));
        let mut font = self
            .edit
            .pango_context()
            .font_description()
            .unwrap_or_default();
        let table = self.text().tag_table();
        for tag in looks.filter_map(|name| table.lookup(name)) {
            if tag.is_weight_set() {
                font.set_weight(pango::Weight::__Unknown(tag.weight()));
            }
            if tag.is_style_set() {
                font.set_style(tag.style());
            }
            if tag.is_scale_set() && tag.scale() > 0.5 {
                let size = (f64::from(font.size()) * tag.scale()) as i32;
                if font.is_size_absolute() {
                    font.set_absolute_size(size.into());
                } else {
                    font.set_size(size);
                }
            }
        }
        word.set_font_description(Some(&font));
        Art::Letter(word)
    }

    pub fn picture_art(
        &self,
        target: &str,
        asked: Option<i32>,
        wanted: &mut Wanted,
    ) -> Option<Art> {
        let room = (self.live_room() as i32).clamp(120, 720);
        let asked = asked.map_or(0, |width| width.min(room));
        let key = format!("{room} {asked} {} {target}", self.edit.scale_factor());
        let known = self.live.pictures.borrow();
        let entry = known.get(&key);
        if entry.is_none_or(|known| !known.fresh) {
            wanted.pictures.push((target.to_owned(), key));
        }
        let (texture, size) = entry?.found.clone()?;
        Some(Art::Picture(texture, size))
    }

    pub fn note_art(&self, target: &str, wanted: &mut Wanted) -> Option<Art> {
        let key = format!("{}\n{target}", self.page.borrow().path);
        let known = self.live.notes.borrow();
        let entry = known.get(&key);
        if entry.is_none_or(|known| !known.fresh) {
            wanted.notes.push((target.to_owned(), key));
        }
        let note = entry?.found.as_ref()?;
        let ink = self.card_ink();
        let view: &gtk::TextView = self.edit.upcast_ref();
        let room = self.live_room();
        let font = view.pango_context().font_description();
        let font = font.map(|font| font.to_string()).unwrap_or_default();
        let look = self.formula_look();
        let mut signs = 0;
        for math in &note.formulas {
            signs += usize::from(self.formula_art(math, &look, wanted).is_some());
        }
        let key = format!(
            "{room} {font} {} {look:?} {signs} {} {}\n{}",
            ink.link, note.path, note.target, note.text
        );
        let mut cards = self.live.cards.borrow_mut();
        if cards.len() > 40 && !cards.contains_key(&key) {
            cards.clear();
        }
        let card = cards.entry(key).or_insert_with(|| {
            let drawn = |math: &Formula| {
                let (_, key) = crate::presentation::formula_key(math, &look);
                crate::presentation::known_formula(&key).flatten()
            };
            Rc::new(Card::new(view, note, ink, room, drawn))
        });
        Some(Art::Note(card.clone()))
    }

    pub fn formula_art(&self, math: &Formula, look: &Look, wanted: &mut Wanted) -> Option<Art> {
        let room = self.live_room();
        let (item, key) = crate::presentation::formula_key(math, look);
        match crate::presentation::known_formula(&key) {
            Some(Some(page)) if page.fits(room as i32) => {
                let scale = (f64::from(room) / page.width).min(1.);
                Some(Art::Formula(page, scale))
            }
            Some(None) => None,
            _ => {
                wanted.formulas.push((item, key));
                None
            }
        }
    }

    /// Gets what a pass did not have, and lets the visible lines be shown again.
    pub fn load_live(&self, wanted: Wanted, look: Look) {
        if wanted.is_empty() || self.live.loading.replace(true) {
            return;
        }
        let root = self.root();
        self.spawn(move |ui| async move {
            let result = ui.fetch_live(wanted, look).await;
            ui.live.loading.set(false);
            let (result, found) = match result {
                Ok(found) => (Ok(()), found),
                Err(error) => (Err(error), vec![]),
            };
            if ui.root() == root && !ui.close.get() {
                // The caret, or else the top line, stays where it is while the others move.
                if !ui.keeps_going(false)
                    && let Some(place) = ui.spot(false)
                {
                    ui.go_to_spot(false, place);
                }
                ui.found_embeds(found);
                ui.redraw_live();
            }
            result
        });
    }

    /// Returns which pictures and notes came, and why the others did not.
    async fn fetch_live(
        &self,
        wanted: Wanted,
        look: Look,
    ) -> Result<Vec<(String, Option<String>)>> {
        let mut came = vec![];
        let room = self.live_room() as i32;
        for part in wanted.formulas.chunks(40) {
            let items = part.iter().map(|(item, key)| (item, key.as_str()));
            let result = self.fetch_formulas(items.collect(), &look, room).await;
            if result.is_err() {
                // They stay as their source, and nobody asks for them again and again.
                for (_, key) in part {
                    crate::presentation::keep_formula(key, &Value::Null, 1, room);
                }
            }
        }
        // The core answers for eight at a time.
        for part in wanted.notes.chunks(8) {
            let path = self.page.borrow().path.clone();
            let targets: Vec<_> = part.iter().map(|(target, _)| target).collect();
            let request = json!({"path": path, "targets": targets});
            let answer = self.call("noteEmbeds", request).await.unwrap_or_default();
            let mut notes = self.live.notes.borrow_mut();
            if notes.len() > 200 {
                notes.clear();
            }
            for (target, key) in part {
                let found = answer.as_array().into_iter().flatten();
                let found = found.into_iter().find(|n| n["target"] == **target);
                let found = found.map(|note| {
                    let text = note["text"].as_str().unwrap_or_default().trim_end();
                    let more = if note["truncated"] == true { "…" } else { "" };
                    let text = format!("{text}{more}");
                    let path = note["path"].as_str().unwrap_or_default().to_owned();
                    let mut formulas = embed::formulas(&text, &path);
                    formulas.truncate(1000);
                    Quoted {
                        target: target.clone(),
                        path,
                        text,
                        formulas,
                    }
                });
                came.push((target.clone(), found.is_none().then(String::new)));
                notes.insert(key.clone(), Known { found, fresh: true });
            }
        }
        for (target, key) in &wanted.pictures {
            let mut words = key.split(' ').filter_map(|word| word.parse().ok());
            let mut next = || words.next().unwrap_or_default();
            let (room, asked, scale): (i32, i32, i32) = (next(), next(), next());
            let asked = Some(asked).filter(|width| *width > 0);
            // No URI loader. Only validated Vault-relative paths reach the core.
            let data = self.call("image", json!({"path": target})).await;
            let why = data.as_ref().err().map(no_picture);
            let found = match data {
                Ok(data) => match data["type"].as_str().and_then(loader_for) {
                    Some(kind) => {
                        gio::spawn_blocking(move || thumbnail(data, kind, room, asked, scale))
                            .await
                            .ok()
                            .flatten()
                    }
                    None => None,
                },
                Err(_) => None,
            };
            let why = found.is_none().then(|| why.unwrap_or_default());
            came.push((target.clone(), why));
            let mut pictures = self.live.pictures.borrow_mut();
            // A page of photos needs a lot of memory.
            if pictures.len() > 60 {
                pictures.clear();
            }
            pictures.insert(key.clone(), Known { found, fresh: true });
        }
        Ok(came)
    }

    // The place of each item on the page: left edge, top edge, and the room beside it.
    fn live_places(&self) -> Vec<(usize, Rect)> {
        let view: &gtk::TextView = self.edit.upcast_ref();
        let buffer = view.buffer();
        let items = self.live.items.borrow();
        let seen = view.visible_rect();
        let mut places: Vec<(usize, gdk::Rectangle)> = vec![];
        for (index, item) in items.iter().enumerate() {
            let at = view.iter_location(&buffer.iter_at_mark(&item.mark));
            let height = item.art.size().1 as i32 + 60;
            if at.y() + at.height() + height < seen.y() || at.y() > seen.y() + seen.height() {
                continue;
            }
            places.push((index, at));
        }
        let left = view.left_margin() as f32;
        let room = self.live_room();
        let mut found = vec![];
        for (index, at) in &places {
            let item = &items[*index];
            let (width, above, below) = item.art.size();
            let height = (above + below) as f32;
            if item.beneath {
                let (y, whole) = view.line_yrange(&buffer.iter_at_mark(&item.mark));
                let top = (y + whole) as f32 - height - 4.;
                found.push((*index, Rect::new(at.x() as f32, top, width as f32, height)));
                continue;
            }
            if item.block {
                // Inside a quote or a callout it begins where the text does.
                let edge = (at.x() as f32).clamp(left, left + room / 2.);
                let room = room - (edge - left);
                let x = match item.art {
                    Art::Formula(..) => edge + ((room - width as f32) / 2.).max(0.),
                    _ => edge,
                };
                let width = if width == 0. { room } else { width as f32 };
                let top = (at.y() + at.height()) as f32 + 3.;
                found.push((*index, Rect::new(x.round(), top, width.min(room), height)));
                continue;
            }
            let level = wide_one(&buffer.iter_at_mark(&item.mark));
            let line = view.iter_location(&level);
            let base = f64::from(line.y()) + f64::from(line.height()) / 2.;
            let top = (base - above).round() as f32;
            found.push((*index, Rect::new(at.x() as f32, top, width as f32, height)));
        }
        found
    }

    pub fn paint_blocks(&self, to: &gtk::Snapshot) {
        let palette = self.palette.get();
        let places = self.live_places();
        let items = self.live.items.borrow();
        for (index, area) in places {
            match &items[index].art {
                Art::Picture(texture, _) => to.append_texture(texture, &area),
                Art::Formula(page, _) => to.append_texture(&page.texture, &area),
                Art::Table(grid) => {
                    grid.draw(to, area.x(), area.y(), area.width(), &palette);
                }
                Art::Note(card) => card.draw(to, area.x(), area.y(), area.width(), &palette),
                Art::Letter(word) => {
                    to.save();
                    to.translate(&gtk::graphene::Point::new(area.x(), area.y()));
                    to.append_layout(word, &color(palette.ink));
                    to.restore();
                }
            }
        }
    }

    /// Where a link in a drawn table at this place leads, or a picture in its place.
    pub fn block_link(&self, x: i32, y: i32, pictures: bool) -> Option<Way> {
        if self.mode.get() != Mode::Live {
            return None;
        }
        let (x, y) = (self.edit).window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let (x, y) = (x as f32, y as f32);
        let places = self.live_places();
        let items = self.live.items.borrow();
        places
            .into_iter()
            .find_map(|(index, area)| match &items[index].art {
                Art::Table(grid)
                    if (area.x()..area.x() + grid.width()).contains(&x)
                        && (area.y()..area.y() + area.height()).contains(&y) =>
                {
                    grid.way_at(x - area.x(), y - area.y(), pictures)
                }
                _ => None,
            })
    }

    /// Where the caret goes with a click on a drawn block: into the cell of a table, and else to
    /// the end of the source.
    pub fn block_at(&self, x: i32, y: i32) -> Option<i32> {
        if self.mode.get() != Mode::Live {
            return None;
        }
        let (x, y) = (self.edit).window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let (x, y) = (x as f32, y as f32);
        let places = self.live_places();
        let items = self.live.items.borrow();
        let (index, area) = places.into_iter().find(|(_, area)| {
            x >= area.x()
                && x <= area.x() + area.width()
                && y >= area.y()
                && y <= area.y() + area.height()
        })?;
        let item = &items[index];
        let buffer = self.text();
        let start = buffer.iter_at_mark(&item.mark).offset();
        if let Art::Table(grid) = &item.art {
            let (row, column) = grid.cell_at(x - area.x(), y - area.y());
            let line = item.cells.get(row)?;
            return line.get(column).or(line.last()).map(|at| start + at);
        }
        Some(buffer.iter_at_mark(&item.end).offset())
    }
}

/// The links whose picture or text can stand in the place of the source.
pub(crate) fn drawable(link: &Link) -> bool {
    // No note has the ending of a sound or a page.
    link.image
        && !is_file(&link.target)
        && (link.note_embed || loader_for(&kind_of(&link.target)).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_widest_columns_of_a_table_wrap_first() {
        assert_eq!(share(&[80., 120.], &[], 300.), [80., 120.]);
        assert_eq!(share(&[80., 400.], &[0., 250.], 200.)[1], 250.);
        let widths = share(&[80., 500., 300.], &[], 400.);
        assert_eq!(widths[0], 80.);
        assert!(widths[1] == widths[2] && widths.iter().sum::<f32>() <= 400.);
        // More columns than fit keep a width that can be read.
        assert_eq!(share(&[200.; 10], &[], 300.), [NARROWEST; 10]);
    }

    #[test]
    fn a_place_in_a_table_belongs_to_the_nearest_cell() {
        let grid = Grid {
            columns: vec![0., 50., 100.],
            rows: vec![0., 20., 40.],
            cells: vec![],
            signs: HashMap::new(),
            pictures: vec![],
            zoom: 1.,
        };
        assert_eq!(grid.cell_at(10., 5.), (0, 0));
        assert_eq!(grid.cell_at(60., 25.), (1, 1));
        assert_eq!(grid.cell_at(500., 500.), (1, 1));
        assert_eq!(grid.cell_at(-5., -5.), (0, 0));
    }
}
