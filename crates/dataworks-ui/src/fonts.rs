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
pub const ALL: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/lucide.ttf"),
];

/// Interface text.
pub const UI: Font = Font::with_name("DataWorks Inter");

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

/// Italic interface text: the title of a preview tab.
pub const UI_ITALIC: Font = Font {
    style: iced::font::Style::Italic,
    ..UI
};

/// Data and code.
pub const MONO: Font = Font::with_name("DataWorks JetBrains Mono");

/// Icon glyphs.
pub const ICONS: Font = Font {
    family: Family::Name("lucide"),
    ..Font::DEFAULT
};

/// Interface text size, as in JetBrains IDEs. Most text uses this.
pub const BODY: f32 = 13.0;
/// Secondary text: status bar, hints, details next to a primary label.
pub const SMALL: f32 = 12.0;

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
        assert_ne!(UI, UI_ITALIC, "an italic face");
        assert_ne!(ICONS, UI, "icon font");
    }
}
