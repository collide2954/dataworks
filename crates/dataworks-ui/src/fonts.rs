// SPDX-License-Identifier: Apache-2.0
//! Embedded fonts. DataWorks ships its own typography so it renders
//! identically on every platform.
//!
//! * Inter (OFL-1.1) for interface text.
//! * JetBrains Mono (OFL-1.1) for data and code.
//! * Lucide (ISC) for icons.

use iced::Font;
use iced::font::{Family, Weight};

/// Every font file to register with the application at startup.
pub const ALL: [&[u8]; 5] = [
    include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/lucide.ttf"),
];

/// Interface text.
pub const UI: Font = Font::with_name("Inter");

/// Emphasized interface text (labels, headers).
pub const UI_MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..UI
};

/// Strong interface text (titles).
pub const UI_SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..UI
};

/// Data and code.
pub const MONO: Font = Font::with_name("JetBrains Mono");

/// Icon glyphs.
pub const ICONS: Font = Font {
    family: Family::Name("lucide"),
    ..Font::DEFAULT
};

/// Advance width of one [`MONO`] glyph as a fraction of the font size.
pub const MONO_ADVANCE: f32 = 0.6;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_are_embedded_truetype() {
        for bytes in ALL {
            assert!(bytes.len() > 10_000, "font is not a stub");
            assert_eq!(&bytes[..4], &[0, 1, 0, 0], "TrueType header");
        }
        assert_ne!(UI_MEDIUM, UI_SEMIBOLD, "weights differ");
        assert_ne!(UI, MONO, "families differ");
        assert_ne!(ICONS, UI, "icon font");
    }
}
