//! The fonts of the system, for characters that the font of the formulas lacks.
use fontdb::{Database, ID};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex},
};
use ttf_parser::{Face, OutlineBuilder};

/// Fonts for Japanese text, the best first. Any other font with the character follows.
const PREFERRED: &[&str] = &[
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Yu Gothic UI",
    "Yu Gothic",
    "Meiryo",
    "IPAexGothic",
    "IPAGothic",
    "MS Gothic",
    "Droid Sans Fallback",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    font: ID,
    pub id: u16,
    /// In em.
    pub advance: f32,
}
pub trait Fonts {
    fn glyph(&self, c: char) -> Option<Glyph>;
}
#[derive(Default)]
struct Known {
    db: Database,
    loaded: bool,
    extra: Vec<PathBuf>,
    found: HashMap<char, Option<Glyph>>,
}
static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

/// Font files that the client found, for a system that has no folder of fonts to read.
pub fn add(paths: impl IntoIterator<Item = PathBuf>) {
    let mut known = KNOWN.lock().unwrap_or_else(|known| known.into_inner());
    for path in paths {
        if !known.extra.contains(&path) {
            let _ = known.db.load_font_file(&path);
            known.extra.push(path);
            known.found.retain(|_, glyph| glyph.is_some());
        }
    }
}

/// The fonts of this device. They are looked for when a formula needs one.
pub struct System;
impl Fonts for System {
    fn glyph(&self, c: char) -> Option<Glyph> {
        let mut known = KNOWN.lock().unwrap_or_else(|known| known.into_inner());
        if !known.loaded {
            known.loaded = true;
            known.db.load_system_fonts();
            #[cfg(target_os = "android")]
            known.db.load_fonts_dir("/system/fonts");
        }
        if let Some(glyph) = known.found.get(&c) {
            return *glyph;
        }
        let rank = |face: &fontdb::FaceInfo| {
            let name = PREFERRED
                .iter()
                .position(|name| face.families.iter().any(|(family, _)| family == name))
                .unwrap_or(PREFERRED.len());
            // Closest to a regular upright face first.
            (
                name,
                face.style != fontdb::Style::Normal,
                face.weight.0.abs_diff(400),
            )
        };
        let mut faces: Vec<_> = known.db.faces().map(|face| (rank(face), face.id)).collect();
        faces.sort_by_key(|(rank, _)| *rank);
        let glyph = faces.into_iter().find_map(|(_, font)| {
            known.db.with_face_data(font, |data, index| {
                let face = Face::parse(data, index).ok()?;
                let id = face.glyph_index(c)?;
                // A font of pictures has no outline to draw.
                face.glyph_bounding_box(id)?;
                Some(Glyph {
                    font,
                    id: id.0,
                    advance: f32::from(face.glyph_hor_advance(id)?)
                        / f32::from(face.units_per_em()),
                })
            })?
        });
        known.found.insert(c, glyph);
        glyph
    }
}
impl Glyph {
    /// Draws the outline in units of the font and returns how many of them make one em.
    pub fn outline(&self, to: &mut dyn OutlineBuilder) -> Option<f32> {
        let known = KNOWN.lock().unwrap_or_else(|known| known.into_inner());
        known.db.with_face_data(self.font, |data, index| {
            let face = Face::parse(data, index).ok()?;
            face.outline_glyph(ttf_parser::GlyphId(self.id), to)?;
            Some(f32::from(face.units_per_em()))
        })?
    }
}
