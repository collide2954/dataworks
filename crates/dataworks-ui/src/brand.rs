// SPDX-License-Identifier: Apache-2.0
//! The DataWorks logo, drawn from `assets/logo/dataworks.svg`.

use iced::widget::{Svg, svg};

/// The logo's SVG source.
pub const LOGO_SVG: &[u8] = include_bytes!("../../../assets/logo/dataworks.svg");

/// The logo, `size` pixels square.
#[must_use]
pub fn logo<'a>(size: f32) -> Svg<'a> {
    svg(svg::Handle::from_memory(LOGO_SVG))
        .width(size)
        .height(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_the_svg() {
        assert!(LOGO_SVG.starts_with(b"<svg"), "an SVG document");
        let _logo = logo(32.0);
    }
}
