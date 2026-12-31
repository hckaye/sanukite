//! The fonts of the system, for a PDF and for characters that the font of the formulas lacks.
use fontdb::{Database, ID};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, MutexGuard},
};
use ttf_parser::{Face, OutlineBuilder};

/// Fonts for Japanese text, the best first. Any other font with the character follows.
pub const TEXT: &[&str] = &[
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
    "Segoe UI",
    "Helvetica Neue",
    "Roboto",
    "Noto Sans",
    "Inter",
    "Liberation Sans",
    "DejaVu Sans",
    "Arial",
];
/// Fonts for code, the best first.
pub const CODE: &[&str] = &[
    "Cascadia Mono",
    "Consolas",
    "SF Mono",
    "Menlo",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Droid Sans Mono",
    "Cousine",
    "Courier New",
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
        let mut known = known();
        if let Some(glyph) = known.found.get(&c) {
            return *glyph;
        }
        let glyph = ranked(&known.db, TEXT, 400).into_iter().find_map(|font| {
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
fn known() -> MutexGuard<'static, Known> {
    let mut known = KNOWN.lock().unwrap_or_else(|known| known.into_inner());
    if !known.loaded {
        known.loaded = true;
        known.db.load_system_fonts();
        #[cfg(target_os = "android")]
        known.db.load_fonts_dir("/system/fonts");
    }
    known
}
/// Every face, those of the preferred families first, and then the closest to an upright face
/// of this weight.
fn ranked(db: &Database, families: &[&str], weight: u16) -> Vec<ID> {
    let mut faces: Vec<_> = db
        .faces()
        .map(|face| {
            let name = families
                .iter()
                .position(|name| face.families.iter().any(|(family, _)| family == name))
                .unwrap_or(families.len());
            let rank = (
                name,
                face.style != fontdb::Style::Normal,
                face.stretch != fontdb::Stretch::Normal,
                face.weight.0.abs_diff(weight),
            );
            (rank, face.id)
        })
        .collect();
    faces.sort_by_key(|(rank, _)| *rank);
    faces.into_iter().map(|(_, id)| id).collect()
}

/// All fonts, with those of Japanese text and of code as the general ones, and the usual face.
pub fn all() -> (Database, Option<ID>) {
    let known = known();
    let mut db = known.db.clone();
    let usual = ranked(&db, TEXT, 400).into_iter().next();
    let family = |id: Option<ID>| Some(db.face(id?)?.families.first()?.0.clone());
    let (text, code) = (
        family(usual),
        family(ranked(&db, CODE, 400).into_iter().next()),
    );
    if let Some(text) = text {
        db.set_sans_serif_family(text.clone());
        db.set_serif_family(text);
    }
    if let Some(code) = code {
        db.set_monospace_family(code);
    }
    (db, usual)
}

/// A face for text that is shaped, with the file it comes from.
pub struct Found {
    pub id: ID,
    pub file: Option<PathBuf>,
    pub index: u32,
    pub weight: u16,
}
/// The faces in the order to look for a character.
pub fn faces(families: &[&str], weight: u16) -> Vec<Found> {
    let known = known();
    ranked(&known.db, families, weight)
        .into_iter()
        .filter_map(|id| {
            let face = known.db.face(id)?;
            let file = match &face.source {
                fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                    Some(path.clone())
                }
                fontdb::Source::Binary(_) => None,
            };
            Some(Found {
                id,
                file,
                index: face.index,
                weight: face.weight.0,
            })
        })
        .collect()
}
pub fn with_data<T>(id: ID, work: impl FnOnce(&[u8], u32) -> T) -> Option<T> {
    known().db.with_face_data(id, work)
}
pub fn family(id: ID) -> Option<String> {
    Some(known().db.face(id)?.families.first()?.0.clone())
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
