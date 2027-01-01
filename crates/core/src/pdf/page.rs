//! Pages as lists of things to draw, and the file made of them.
use super::text::{Book, Image, Ink, Line, Object, Picture, Style, Target};
use crate::math;
use anyhow::{Context, Result};
use krilla::{
    Document, SerializeSettings,
    action::{Action, LinkAction},
    annotation::{Annotation, LinkAnnotation, Target as Goal},
    color::rgb,
    destination::{Destination, XyzDestination},
    geom::{Path, PathBuilder, Point, Rect, Size, Transform},
    metadata::Metadata,
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::{Fill, FillRule, Stroke},
    text::KrillaGlyph,
};
use krilla_svg::{SurfaceExt, SvgSettings};
use std::rc::Rc;
use tiny_skia::PathSegment;

pub const ACCENT: u32 = 0x057253;
pub const INK: u32 = 0x1c1f1e;
pub const MUTED: u32 = 0x5c6763;

enum Op {
    Area {
        area: [f32; 4],
        color: u32,
        alpha: f32,
        radius: f32,
    },
    Glyphs {
        face: usize,
        glyphs: Vec<KrillaGlyph>,
        text: Rc<str>,
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        italic: bool,
    },
    Shape {
        path: Path,
        color: u32,
        stroke: Option<f32>,
    },
    Picture {
        picture: Rc<Picture>,
        x: f32,
        y: f32,
    },
}
#[derive(Default)]
pub struct Page {
    /// Areas behind the text. A higher number lies on top.
    under: Vec<(u8, Op)>,
    ops: Vec<Op>,
    links: Vec<([f32; 4], Rc<Target>)>,
}
pub struct Mark {
    pub title: String,
    pub level: u8,
    pub page: usize,
    pub y: f32,
}

fn rgb(color: u32) -> rgb::Color {
    let [_, r, g, b] = color.to_be_bytes();
    rgb::Color::new(r, g, b)
}

impl Page {
    pub fn area(&mut self, layer: u8, area: [f32; 4], color: u32, alpha: f32, radius: f32) {
        if area[2] > 0. && area[3] > 0. {
            let op = Op::Area {
                area,
                color,
                alpha,
                radius,
            };
            self.under.push((layer, op));
        }
    }
    pub fn rule(&mut self, x: f32, y: f32, width: f32, height: f32, color: u32) {
        self.ops.push(Op::Area {
            area: [x, y, width, height],
            color,
            alpha: 1.,
            radius: 0.,
        });
    }
    pub fn line(&mut self, line: Line, x: f32, top: f32) {
        let y = top + line.baseline;
        for run in line.runs {
            let left = x + run.x;
            let Style {
                size, color, rise, ..
            } = run.style;
            let above = size * 0.88;
            if let Some((tint, alpha)) = run.style.shade {
                let area = [left - 2., y - above - 1., run.width + 4., size * 1.12 + 2.];
                self.area(u8::MAX, area, tint, alpha, 2.5);
            }
            if let Some(link) = &run.style.link {
                self.links
                    .push(([left, y - above, run.width, size * 1.12], link.clone()));
            }
            match run.ink {
                Ink::Glyphs(face, glyphs) => self.ops.push(Op::Glyphs {
                    face,
                    glyphs,
                    text: line.text.clone(),
                    x: left,
                    y: y - rise,
                    size,
                    color,
                    italic: run.style.italic,
                }),
                Ink::Object(Object::Picture(picture)) => self.ops.push(Op::Picture {
                    y: y - picture.height,
                    picture,
                    x: left,
                }),
                Ink::Object(Object::Formula(formula, size)) => {
                    self.formula(&formula, size, left, y, color);
                }
                Ink::Object(Object::Box(done)) => self.tick(left, y, size, done),
            }
            let thick = size * 0.055;
            if run.style.underline {
                self.rule(left, y + size * 0.12, run.width, thick, color);
            }
            if run.style.strike {
                self.rule(left, y - size * 0.32, run.width, thick, color);
            }
        }
    }
    fn formula(&mut self, formula: &math::Formula, size: f32, x: f32, y: f32, color: u32) {
        for ink in &formula.ink {
            let path = math::path(&ink.shape, x + ink.x * size, y - ink.y * size, size);
            if let Some(path) = path.and_then(converted) {
                self.ops.push(Op::Shape {
                    path,
                    color: ink.colour.unwrap_or(color),
                    stroke: None,
                });
            }
        }
    }
    fn tick(&mut self, x: f32, y: f32, size: f32, done: bool) {
        let (side, top) = (size * 0.72, y - size * 0.68);
        let mut frame = PathBuilder::new();
        if let Some(area) = Rect::from_xywh(x + 0.6, top, side, side) {
            frame.push_rect(area);
        }
        let shape = |path: PathBuilder, width: f32| {
            path.finish().map(|path| Op::Shape {
                path,
                color: ACCENT,
                stroke: Some(width),
            })
        };
        self.ops.extend(shape(frame, 0.8));
        if done {
            let mut mark = PathBuilder::new();
            mark.move_to(x + 0.6 + side * 0.2, top + side * 0.52);
            mark.line_to(x + 0.6 + side * 0.42, top + side * 0.75);
            mark.line_to(x + 0.6 + side * 0.82, top + side * 0.25);
            self.ops.extend(shape(mark, 1.2));
        }
    }
}

fn converted(path: tiny_skia::Path) -> Option<Path> {
    let mut to = PathBuilder::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => to.move_to(p.x, p.y),
            PathSegment::LineTo(p) => to.line_to(p.x, p.y),
            PathSegment::QuadTo(a, p) => to.quad_to(a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => to.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => to.close(),
        }
    }
    to.finish()
}
fn rounded([x, y, w, h]: [f32; 4], radius: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    if radius <= 0. {
        path.push_rect(Rect::from_xywh(x, y, w, h)?);
        return path.finish();
    }
    let r = radius.min(w / 2.).min(h / 2.);
    // A quarter of a circle as one curve.
    let k = r * 0.448;
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + k, x + k, y, x + r, y);
    path.close();
    path.finish()
}
/// Puts a picture from a camera upright. The picture fills one unit before.
fn upright(turn: u8) -> Transform {
    let (a, b, c, d, e, f) = match turn {
        2 => (-1., 0., 0., 1., 1., 0.),
        3 => (-1., 0., 0., -1., 1., 1.),
        4 => (1., 0., 0., -1., 0., 1.),
        5 => (0., 1., 1., 0., 0., 0.),
        6 => (0., 1., -1., 0., 1., 0.),
        7 => (0., -1., -1., 0., 1., 1.),
        8 => (0., -1., 1., 0., 0., 1.),
        _ => (1., 0., 0., 1., 0., 0.),
    };
    Transform::from_row(a, b, c, d, e, f)
}

pub struct About {
    pub title: String,
    pub language: &'static str,
}
pub fn write(
    pages: Vec<Page>,
    marks: Vec<Mark>,
    book: &Book,
    (width, height): (f32, f32),
    about: About,
) -> Result<Vec<u8>> {
    let mut document = Document::new_with(SerializeSettings::default());
    let place = |mark: &Mark| XyzDestination::new(mark.page, Point::from_xy(0., mark.y));
    for page in pages {
        let settings = PageSettings::from_wh(width, height).context("no page")?;
        let mut sheet = document.start_page_with(settings);
        let mut surface = sheet.surface();
        let mut under = page.under;
        under.sort_by_key(|(layer, _)| *layer);
        for op in under.into_iter().map(|(_, op)| op).chain(page.ops) {
            let fill = |color: u32, alpha: f32| Fill {
                paint: rgb(color).into(),
                opacity: NormalizedF32::new(alpha).unwrap_or(NormalizedF32::ONE),
                rule: FillRule::NonZero,
            };
            surface.set_stroke(None);
            match op {
                Op::Area {
                    area,
                    color,
                    alpha,
                    radius,
                } => {
                    surface.set_fill(Some(fill(color, alpha)));
                    if let Some(path) = rounded(area, radius) {
                        surface.draw_path(&path);
                    }
                }
                Op::Shape {
                    path,
                    color,
                    stroke,
                } => {
                    surface.set_fill(stroke.is_none().then(|| fill(color, 1.)));
                    surface.set_stroke(stroke.map(|width| Stroke {
                        paint: rgb(color).into(),
                        width,
                        ..Stroke::default()
                    }));
                    surface.draw_path(&path);
                }
                Op::Glyphs {
                    face,
                    glyphs,
                    text,
                    x,
                    y,
                    size,
                    color,
                    italic,
                } => {
                    let face = &book.faces[face];
                    surface.set_fill(Some(fill(color, 1.)));
                    if face.thicken {
                        surface.set_stroke(Some(Stroke {
                            paint: rgb(color).into(),
                            width: size * 0.035,
                            ..Stroke::default()
                        }));
                    }
                    if italic {
                        // Japanese fonts have no italics. The letters lean as they do on the screen.
                        surface.push_transform(&Transform::from_row(1., 0., -0.2, 1., 0.2 * y, 0.));
                    }
                    let font = face.font.clone();
                    surface.draw_glyphs(Point::from_xy(x, y), &glyphs, font, &text, size, false);
                    if italic {
                        surface.pop();
                    }
                }
                Op::Picture { picture, x, y } => {
                    let (w, h) = (picture.width, picture.height);
                    surface.push_transform(&Transform::from_row(w, 0., 0., h, x, y));
                    surface.push_transform(&upright(picture.turn));
                    if let Some(unit) = Size::from_wh(1., 1.) {
                        match &picture.image {
                            Image::Pixels(image) => surface.draw_image(image.clone(), unit),
                            Image::Drawing(tree) => {
                                surface.draw_svg(tree, unit, SvgSettings::default());
                            }
                        }
                    }
                    surface.pop();
                    surface.pop();
                }
            }
        }
        surface.finish();
        for ([x, y, w, h], target) in page.links {
            let goal = match &*target {
                Target::Web(address) => {
                    Goal::Action(Action::Link(LinkAction::new(address.clone())))
                }
                Target::Heading(title) => {
                    let title = crate::markdown::key(title);
                    match marks
                        .iter()
                        .find(|m| crate::markdown::key(&m.title) == title)
                    {
                        Some(mark) => Goal::Destination(Destination::Xyz(place(mark))),
                        None => continue,
                    }
                }
            };
            if let Some(area) = Rect::from_xywh(x, y, w, h) {
                sheet.add_annotation(Annotation::new_link(LinkAnnotation::new(area, goal), None));
            }
        }
        sheet.finish();
    }
    if !marks.is_empty() {
        let mut outline = Outline::new();
        // A heading holds the deeper ones that follow it.
        fn below(marks: &[Mark], place: &dyn Fn(&Mark) -> XyzDestination) -> Vec<OutlineNode> {
            let mut nodes = vec![];
            let mut at = 0;
            while let Some(mark) = marks.get(at) {
                let more = marks[at + 1..]
                    .iter()
                    .take_while(|next| next.level > mark.level)
                    .count();
                let mut node = OutlineNode::new(mark.title.clone(), place(mark));
                for child in below(&marks[at + 1..at + 1 + more], place) {
                    node.push_child(child);
                }
                nodes.push(node);
                at += 1 + more;
            }
            nodes
        }
        for node in below(&marks, &place) {
            outline.push_child(node);
        }
        document.set_outline(outline);
    }
    document.set_metadata(
        Metadata::new()
            .title(about.title)
            .language(about.language.to_owned())
            .creator("Sanukite".to_owned()),
    );
    document
        .finish()
        .map_err(|error| anyhow::anyhow!("{error:?}"))
}
