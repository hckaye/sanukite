use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use qrcode::{Color, QrCode};

pub(super) fn begin(settings: &Value) -> Result<Value> {
    let mut login = sanukite_providers::device_begin(settings)?;
    let value = login["qr_url"].take();
    login["qr"] = json!(picture(
        value.as_str().context(crate::t("Check the sign-in URL."))?
    )?);
    Ok(login)
}

/// The QR code of a text as a PNG in base64: four points a module, with four modules of white
/// around it.
pub(super) fn picture(text: &str) -> Result<String> {
    let code = QrCode::new(text)?;
    let width = code.width();
    let edge = (width + 8) * 4;
    let mut pixels = vec![255u8; edge * edge];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                for row in 0..4 {
                    let start = ((y + 4) * 4 + row) * edge + (x + 4) * 4;
                    pixels[start..start + 4].fill(0);
                }
            }
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, edge as u32, edge as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(STANDARD.encode(png))
}
