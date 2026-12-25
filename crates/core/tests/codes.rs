use base64::{Engine, engine::general_purpose::STANDARD};
use sanukite::execute;
use serde_json::json;

/// The picture that the `qr` operation draws for a text: one byte a point, and the length of
/// its side.
fn drawn(text: &str) -> (Vec<u8>, usize) {
    let answer = execute(&json!({"op":"qr","text":text})).unwrap();
    let file = STANDARD.decode(answer["png"].as_str().unwrap()).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Grayscale, png::BitDepth::Eight)
    );
    assert_eq!(info.width, info.height);
    assert_eq!(pixels.len(), (info.width * info.height) as usize);
    (pixels, info.width as usize)
}

#[test]
fn a_code_is_drawn_black_on_white_with_a_white_edge() {
    let (pixels, side) = drawn("https://example.com/");
    // Version 1 or more: 21 modules and four more on each side, four points a module.
    assert!(side >= (21 + 8) * 4 && side % 4 == 0);
    assert!(pixels.iter().all(|&point| point == 0 || point == 255));
    let edge = |x: usize, y: usize| x < 16 || y < 16 || x >= side - 16 || y >= side - 16;
    for y in 0..side {
        for x in 0..side {
            assert!(!edge(x, y) || pixels[y * side + x] == 255);
        }
    }
    // The corner of the finder pattern at the top left.
    assert_eq!(pixels[16 * side + 16], 0);
}

#[cfg(windows)]
#[test]
fn a_code_is_read_from_a_picture_with_gaps_between_its_rows() {
    use std::ffi::CStr;
    // As long as an invitation of a Sanukite Server.
    let text = format!(
        "sanukite://pair#v1|https://192.0.2.1:8443|vault|{}",
        "0123456789abcdef".repeat(45)
    );
    let (grey, side) = drawn(&text);
    let (start, stride) = (7, side * 4 + 12);
    let mut pixels = vec![0x55u8; start + stride * side];
    for y in 0..side {
        for x in 0..side {
            let at = start + y * stride + x * 4;
            pixels[at..at + 3].fill(grey[y * side + x]);
            pixels[at + 3] = 255;
        }
    }
    let read = |pixels: &[u8], start, stride, width, height| unsafe {
        let text = sanukite::sanukite_read_code(
            pixels.as_ptr(),
            pixels.len(),
            start,
            stride,
            width,
            height,
        );
        if text.is_null() {
            return None;
        }
        let copy = CStr::from_ptr(text).to_str().unwrap().to_owned();
        sanukite::sanukite_free(text);
        Some(copy)
    };
    assert_eq!(read(&pixels, start, stride, side, side), Some(text.clone()));
    // The last row ends twelve bytes before the end of the bytes. Without those twelve the
    // picture is still read, and with one byte fewer it is not searched.
    let last = pixels.len() - 12;
    assert_eq!(read(&pixels[..last], start, stride, side, side), Some(text));
    assert_eq!(read(&pixels[..last - 1], start, stride, side, side), None);
    assert_eq!(read(&pixels, start, side * 4 - 1, side, side), None);
    assert_eq!(read(&pixels, start, usize::MAX, side, side), None);
    assert_eq!(read(&pixels, usize::MAX, stride, side, side), None);
    assert_eq!(read(&pixels, start, stride, 0, side), None);
    assert_eq!(read(&pixels, start, stride, side, 0), None);
    // A picture without a code.
    assert_eq!(read(&vec![255; 64 * 64 * 4], 0, 64 * 4, 64, 64), None);
}
