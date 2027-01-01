use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::fs;

struct Place {
    dir: tempfile::TempDir,
}
impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("vault")).unwrap();
        Self { dir }
    }
    fn add(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let file = self.dir.path().join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    fn call(&self, op: &str, mut request: Value) -> Value {
        request["op"] = json!(op);
        request["root"] = json!(self.dir.path().join("vault"));
        request["stateDir"] = json!(self.dir.path().join("state"));
        sanukite::execute(&request).unwrap()
    }
    fn export(&self, request: Value) -> (Vec<u8>, Value) {
        let reply = self.call("exportPdf", request);
        let pdf = STANDARD.decode(reply["pdf"].as_str().unwrap()).unwrap();
        assert!(pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF"));
        (pdf, reply)
    }
}
fn holds(pdf: &[u8], part: &str) -> bool {
    pdf.windows(part.len()).any(|at| at == part.as_bytes())
}
fn images(pdf: &[u8]) -> usize {
    let mark = b"/Subtype/Image";
    let flat: Vec<u8> = pdf
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    flat.windows(mark.len()).filter(|at| at == mark).count()
}

const PIXEL: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

#[test]
fn a_note_becomes_a_pdf_with_links_and_pictures() {
    let place = Place::new();
    place.add("図/点.png", STANDARD.decode(PIXEL).unwrap());
    place.add("図/写真.heic", b"\0\0\0\x18ftypheic");
    place.add("他.md", "# 他\n**中身**\n\n- 一\n");
    let text = "---\ntag: x\n---\n# 題 $x^2$\n\n[site](https://example.com/a) [[#終わり]]\n\n![[点.png]]\n![[写真.heic]]\n![[ない.png]]\n![[他]]\n\n> [!tip] 箱\n> ```rust\n> let a = 1;\n> ```\n\n|a|b|\n|-|-:|\n|1|2|\n\n$$\\frac{1}{2}$$\n\n- [x] 済\n  続き\n\n---\n\n## 終わり\nعربي 😀\n";
    place.add("ノート.md", text);
    place.call("index", json!({}));
    let (pdf, reply) = place.export(json!({"path": "ノート.md"}));
    assert_eq!(reply["pages"], 1);
    assert_eq!(reply["missing"], json!(["ない.png", "写真.heic"]));
    assert!(holds(&pdf, "https://example.com/a"));
    assert!(holds(&pdf, "/Outlines"));
    let plain = images(&pdf);
    // The client reads a picture that only the system can read.
    let (pdf, reply) = place.export(json!({
        "path": "ノート.md", "paper": "letter",
        "pictures": [{"target": "写真.heic", "base64": PIXEL}],
    }));
    assert_eq!(reply["missing"], json!(["ない.png"]));
    assert!(images(&pdf) >= plain);
    assert_eq!(
        fs::read_to_string(place.dir.path().join("vault/ノート.md")).unwrap(),
        text
    );
}

#[test]
fn unsaved_text_is_exported_and_long_notes_take_more_pages() {
    let place = Place::new();
    place.add("a.md", "短い");
    let pages = |text: &str| {
        place.export(json!({"path": "a.md", "text": text})).1["pages"]
            .as_u64()
            .unwrap()
    };
    // A note without a file is called what its first line will name it.
    let draft = json!({"path": "2026-12-31 120000-1.md", "text": "- **旅**の [記録](https://a.example)\n本文"});
    assert_eq!(place.export(draft).1["name"], "旅の 記録.pdf");
    assert_eq!(
        place.export(json!({"path": "a.md", "text": "# 別の題"})).1["name"],
        "a.pdf"
    );
    assert_eq!(pages(""), 1);
    assert_eq!(pages("一行"), 1);
    assert_eq!(pages(&"行\n".repeat(200)), 5);
    // Every kind of block that can be longer than a page.
    let row = format!("|a|{}|\n", "長い文".repeat(1200));
    for long in [
        format!("```\n{}```\n", "x\n".repeat(120)),
        format!("> [!note]\n{}", "> 行\n".repeat(120)),
        format!("|a|b|\n|-|-|\n{}", "|1|2|\n".repeat(80)),
        format!("|a|b|\n|-|-|\n{row}"),
        "語".repeat(4000),
    ] {
        let count = pages(&long);
        assert!(
            count > 1 && count < 6,
            "{count} {}",
            long.chars().take(9).collect::<String>()
        );
    }
}

#[test]
fn a_formula_in_a_table_has_no_ground_of_code() {
    let place = Place::new();
    place.add("a.md", "");
    let ground = |cell: &str| {
        let text = format!("|a|b|\n|-|-|\n|1|{cell}|\n");
        let (pdf, _) = place.export(json!({"path": "a.md", "text": text}));
        // Only that ground is this transparent.
        holds(&pdf, "ca 0.12")
    };
    assert!(ground("`x`"));
    assert!(ground("$\\oops$"), "the source of one that cannot be drawn");
    assert!(!ground("$x^2$"));
}

#[test]
fn a_drawing_stays_a_drawing_and_reaches_nothing_outside_itself() {
    let place = Place::new();
    place.add("点.png", STANDARD.decode(PIXEL).unwrap());
    let svg = |inside: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="80" height="40">{inside}</svg>"#
        )
    };
    place.add(
        "図.svg",
        svg("<rect width='80' height='40' fill='#2a7'/><text y='20'>図の中の字</text>"),
    );
    let file = place.dir.path().join("vault/点.png");
    place.add(
        "外.svg",
        svg(&format!(
            "<image width='9' height='9' xlink:href='{}'/>",
            file.display()
        )),
    );
    place.add(
        "中.svg",
        svg(&format!(
            "<image width='9' height='9' xlink:href='data:image/png;base64,{PIXEL}'/>"
        )),
    );
    place.add("壊れた.svg", "<svg");
    let note = |name: &str| {
        let (pdf, reply) = place.export(json!({"path": "", "text": format!("![[{name}]]")}));
        (images(&pdf), reply["missing"].clone())
    };
    assert_eq!(note("図.svg"), (0, json!([])));
    assert_eq!(note("外.svg"), (0, json!([])));
    assert_eq!(note("中.svg").1, json!([]));
    assert!(note("中.svg").0 > 0);
    assert_eq!(note("壊れた.svg"), (0, json!(["壊れた.svg"])));
}
