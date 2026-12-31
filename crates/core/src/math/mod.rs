//! Formulas in notes: `$…$` and `$$…$$`. The core sets them itself, so every client shows the same
//! picture and none of them needs a web view.
mod layout;
mod parse;
mod symbols;

use crate::{fonts, t};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
pub use layout::FONT;
pub use layout::Formula;
use layout::{FACE, Shape};
use serde_json::{Value, json};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};
use ttf_parser::{GlyphId, OutlineBuilder};

pub fn set(source: &str, display: bool) -> Result<Formula> {
    layout::formula(&parse::parse(source)?, display, &fonts::System)
}

struct Outline {
    path: PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}
impl Outline {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}
/// The outline of one part, where y points down and one em has `size` units.
pub fn has(c: char) -> bool {
    FACE.glyph_index(c).is_some()
}
pub fn path(shape: &Shape, x: f32, y: f32, size: f32) -> Option<Path> {
    let mut outline = Outline {
        path: PathBuilder::new(),
        x,
        y,
        scale: 1.,
    };
    match shape {
        Shape::Glyph { id, size: em } => {
            outline.scale = em * size / f32::from(FACE.units_per_em());
            FACE.outline_glyph(GlyphId(*id), &mut outline)?;
        }
        Shape::Text { glyph, size: em } => {
            // The outline is drawn in its own units first, because only its font knows them.
            (outline.x, outline.y) = (0., 0.);
            let unit = glyph.outline(&mut outline)?;
            let scale = em * size / unit;
            return outline
                .path
                .finish()?
                .transform(Transform::from_row(scale, 0., 0., scale, x, y));
        }
        Shape::Rule { width, height } => {
            let area = Rect::from_xywh(x, y - height * size, width * size, height * size)?;
            outline.path.push_rect(area);
        }
        Shape::Line {
            x: right,
            y: up,
            width,
        } => {
            outline.path.move_to(x, y);
            outline.path.line_to(x + right * size, y - up * size);
            let stroke = Stroke {
                width: width * size,
                ..Stroke::default()
            };
            return outline.path.finish()?.stroke(&stroke, 1.);
        }
    }
    outline.path.finish()
}

struct Picture {
    png: Vec<u8>,
    width: u32,
    height: u32,
    /// How many of the rows stand below the baseline.
    depth: u32,
}
/// Draws a formula whose em has `size` pixels on a clear page.
fn picture(formula: &Formula, size: f32, colour: u32) -> Result<Picture> {
    let above = (formula.height * size).ceil().max(1.) + 1.;
    let below = (formula.depth * size).ceil().max(0.) + 1.;
    let (width, height) = (
        (formula.width * size).ceil() as u32 + 2,
        (above + below) as u32,
    );
    ensure!(
        width <= 8_000 && height <= 8_000 && width * height <= 12_000_000,
        "formula too large"
    );
    let mut page = Pixmap::new(width, height).context("no room for the formula")?;
    for ink in &formula.ink {
        let (x, mut y) = (1. + ink.x * size, above - ink.y * size);
        let mut shape = ink.shape.clone();
        if let Shape::Rule { height, .. } = &mut shape
            && *height * size < 6.
        {
            // A thin line covers whole pixels, or it would look grey.
            let thick = (*height * size).round().max(1.);
            y = (y - *height * size / 2. + thick / 2.).round();
            *height = thick / size;
        }
        let Some(path) = path(&shape, x, y, size) else {
            continue;
        };
        let [_, r, g, b] = ink.colour.unwrap_or(colour).to_be_bytes();
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(r, g, b, 255));
        paint.anti_alias = true;
        page.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let pixels: Vec<u8> = page
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let c = pixel.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    let mut png = vec![];
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(Picture {
        png,
        width,
        height,
        depth: below as u32,
    })
}

/// Pictures of formulas for a client. One that cannot be read is null, and the note shows its source.
pub fn pictures(r: &Value) -> Result<Value> {
    let items = r["items"].as_array().context(t("Invalid request."))?;
    ensure!(items.len() <= 200, t("Invalid request."));
    let size = r["size"].as_f64().unwrap_or(16.) as f32;
    ensure!((4. ..=400.).contains(&size), t("Invalid request."));
    let room = r["width"].as_f64().map(|width| width.max(1.) as f32);
    let colour = r["color"]
        .as_str()
        .and_then(symbols::colour)
        .unwrap_or_default();
    fonts::add(
        r["fonts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|path| path.as_str().map(Into::into)),
    );
    let draw = |item: &Value| {
        // Formulas in headings are larger.
        let size = size * item["scale"].as_f64().unwrap_or(1.).clamp(0.5, 4.) as f32;
        let formula = set(item["tex"].as_str()?, item["display"] == true).ok()?;
        let whole = (formula.width * size).ceil() as u32 + 2;
        let formula = match room {
            Some(room) => formula.folded((room - 2.) / size),
            None => formula,
        };
        let done = picture(&formula, size, colour).ok()?;
        Some(json!({
            "png": STANDARD.encode(done.png),
            "width": done.width,
            "height": done.height,
            "depth": done.depth,
            "whole": whole,
        }))
    };
    Ok(items.iter().map(draw).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_has_every_character_a_command_names() {
        let missing: String = symbols::all()
            .filter(|c| FACE.glyph_index(*c).is_none())
            .collect();
        assert_eq!(missing, "");
    }
    #[test]
    fn formulas_have_the_proportions_of_tex() {
        let of = |tex: &str, display| set(tex, display).unwrap_or_else(|e| panic!("{tex}: {e}"));
        let x = of("x", false);
        assert!(x.width > 0.4 && x.width < 0.6 && x.height < 0.5);
        // A script is raised, a fraction stands on both sides of the axis.
        assert!(of("x^2", false).height > x.height + 0.2);
        let half = of(r"\frac{1}{2}", true);
        assert!(half.height > 1.1 && half.depth > 0.5, "{half:?}");
        assert!(of(r"\frac{1}{2}", false).height < half.height);
        // A sign grows with what it encloses, and limits widen a displayed sum only.
        assert!(of(r"\left(\frac{a}{b}\right)", true).height > of("(", true).height + 0.2);
        assert!(of(r"\sum_{i=1}^{n}", true).height > of(r"\sum_{i=1}^{n}", false).height + 0.4);
        assert!(of(r"\sqrt{\frac{a}{b}}", true).height > half.height);
        // Spaces around a relation, none around a sign that stands alone.
        assert!(of("a=b", false).width > of("ab", false).width + 1.1);
        assert!(of("-b", false).width < of("a-b", false).width - x.width - 0.3);
        assert!(of(r"\begin{matrix}a\\b\\c\end{matrix}", true).depth > 1.2);
        let tall = of(
            r"\left(\begin{matrix}a\\b\\c\\d\\e\\f\\g\end{matrix}\right)",
            true,
        );
        assert!(tall.height > 3.9 && tall.height < 5., "{}", tall.height);
        // A narrow page breaks a sum before its signs, outside brackets where it can.
        let long = of("f(a+b)=a+b+c+d", true);
        let folded = long.clone().folded(5.);
        assert!(folded.width <= 5. && folded.depth > long.depth + 1.);
        assert_eq!(folded.ink.len(), long.ink.len());
        assert_eq!(long.clone().folded(50.).width, long.width);
        let lines = |f: &Formula| {
            let mut lines: Vec<_> = f.ink.iter().map(|i| (i.y * 10.) as i32).collect();
            lines.dedup();
            lines.len()
        };
        let whole = of("(a+b+c)=d", true);
        let halves = whole.clone().folded(whole.width - 0.1);
        assert_eq!((lines(&long), lines(&halves)), (1, 2));
        // The sign of equality starts the second line, not the last plus.
        assert!(halves.width > whole.width * 0.6);
        for bad in [r"\x", "{"] {
            assert!(set(bad, true).is_err());
        }
    }
    #[test]
    fn pictures_are_clear_where_there_is_no_ink() {
        let reply =
            pictures(&json!({"items":[{"tex":"x"},{"tex":r"\no"}],"size":40,"color":"#ff0000"}))
                .unwrap();
        assert_eq!(reply[1], Value::Null);
        let data = STANDARD.decode(reply[0]["png"].as_str().unwrap()).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(data))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(&pixels[..4], [0, 0, 0, 0]);
        assert!(pixels.chunks(4).any(|p| p == [255, 0, 0, 255]));
        assert_eq!(
            pixels.len() as u64,
            4 * reply[0]["width"].as_u64().unwrap() * reply[0]["height"].as_u64().unwrap()
        );
    }
}
