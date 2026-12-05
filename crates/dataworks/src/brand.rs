// SPDX-License-Identifier: Apache-2.0
//! The window icon, from the images `cargo xtask icons` renders.

use iced::window;

/// The icon PNG the window shows (the taskbar and window switchers scale it).
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/dataworks-128.png");

/// The window icon; `None` if the embedded PNG cannot be decoded.
pub(crate) fn window_icon() -> Option<window::Icon> {
    let (width, height, rgba) = decode(ICON_PNG)?;
    window::icon::from_rgba(rgba, width, height).ok()
}

/// Decodes an 8-bit RGBA PNG into its size and pixels.
fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight).then_some((
        info.width,
        info.height,
        rgba,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_icon() {
        let (w, h, rgba) = decode(ICON_PNG).unwrap();
        assert_eq!((w, h, rgba.len()), (128, 128, 128 * 128 * 4), "RGBA");
        assert!(window_icon().is_some(), "a window icon");
        assert!(decode(b"not a png").is_none(), "garbage");
    }
}
