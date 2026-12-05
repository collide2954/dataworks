// SPDX-License-Identifier: Apache-2.0
//! Design tokens: the single source of truth for every color in DataWorks.

use dataworks_data::ColumnKind;
use iced::Color;
use iced::theme::{Palette, Theme};

/// Light or dark appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Appearance {
    /// Dark appearance (default).
    #[default]
    Dark,
    /// Light appearance.
    Light,
}

impl Appearance {
    /// The other appearance.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Semantic color tokens. Widgets never use raw colors; they use these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    /// Which appearance these tokens describe.
    pub appearance: Appearance,
    /// The window canvas behind the islands (title bar, rail, status bar).
    pub bg_canvas: Color,
    /// The main island: editor and data grid.
    pub bg_base: Color,
    /// Tool-window islands (explorer, inspector) and grid headers.
    pub bg_panel: Color,
    /// Raised surfaces: cards, popovers, active tabs.
    pub bg_raised: Color,
    /// Hover highlight.
    pub bg_hover: Color,
    /// Alternate grid rows.
    pub bg_stripe: Color,
    /// Hairline borders and dividers.
    pub border: Color,
    /// Primary text.
    pub text: Color,
    /// Secondary text.
    pub text_dim: Color,
    /// Tertiary text: hints, row numbers, nulls.
    pub text_faint: Color,
    /// Brand accent.
    pub accent: Color,
    /// Accent at low opacity for selections.
    pub accent_soft: Color,
    /// Positive state.
    pub success: Color,
    /// Warning state.
    pub warning: Color,
    /// Error state; also the close-button hover.
    pub danger: Color,
}

#[allow(
    clippy::cast_precision_loss,
    reason = "8-bit channels are exact in f32"
)]
const fn channel(hex: u32, shift: u32) -> f32 {
    ((hex >> shift) & 0xFF) as f32 / 255.0
}

const fn rgb(hex: u32) -> Color {
    Color {
        r: channel(hex, 16),
        g: channel(hex, 8),
        b: channel(hex, 0),
        a: 1.0,
    }
}

const fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

impl Tokens {
    /// The dark palette.
    pub const DARK: Self = Self {
        appearance: Appearance::Dark,
        bg_canvas: rgb(0x08_0A_0E),
        bg_base: rgb(0x12_15_1B),
        bg_panel: rgb(0x16_1A_21),
        bg_raised: rgb(0x1E_23_2C),
        bg_hover: rgb(0x25_2B_36),
        bg_stripe: rgb(0x15_18_1F),
        border: rgb(0x26_2C_37),
        text: rgb(0xE6_E9_EF),
        text_dim: rgb(0x9A_A3_B2),
        text_faint: rgb(0x5F_68_79),
        accent: rgb(0x7C_6C_FF),
        accent_soft: alpha(rgb(0x7C_6C_FF), 0.16),
        success: rgb(0x3F_B9_50),
        warning: rgb(0xE3_B3_41),
        danger: rgb(0xE8_11_23),
    };

    /// The light palette.
    pub const LIGHT: Self = Self {
        appearance: Appearance::Light,
        bg_canvas: rgb(0xE6_E9_EE),
        bg_base: rgb(0xFF_FF_FF),
        bg_panel: rgb(0xF6_F7_F9),
        bg_raised: rgb(0xFF_FF_FF),
        bg_hover: rgb(0xEB_ED_F2),
        bg_stripe: rgb(0xF9_FA_FB),
        border: rgb(0xE1_E4_EA),
        text: rgb(0x1B_1F_27),
        text_dim: rgb(0x55_5E_6E),
        text_faint: rgb(0x8E_96_A4),
        accent: rgb(0x5B_4B_F5),
        accent_soft: alpha(rgb(0x5B_4B_F5), 0.12),
        success: rgb(0x1A_7F_37),
        warning: rgb(0x9A_67_00),
        danger: rgb(0xE8_11_23),
    };

    /// Tokens for an appearance.
    #[must_use]
    pub const fn for_appearance(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Dark => Self::DARK,
            Appearance::Light => Self::LIGHT,
        }
    }

    /// The color identifying a column kind (type badges, histograms).
    #[must_use]
    pub const fn kind_color(&self, kind: ColumnKind) -> Color {
        let dark = matches!(self.appearance, Appearance::Dark);
        match kind {
            ColumnKind::Integer => {
                if dark {
                    rgb(0x4F_B4_FF)
                } else {
                    rgb(0x0B_6B_CB)
                }
            }
            ColumnKind::Float => {
                if dark {
                    rgb(0x34_D3_99)
                } else {
                    rgb(0x0E_8A_5F)
                }
            }
            ColumnKind::Text => {
                if dark {
                    rgb(0xF5_A9_7F)
                } else {
                    rgb(0xC2_4E_12)
                }
            }
            ColumnKind::Boolean => {
                if dark {
                    rgb(0xF4_72_B6)
                } else {
                    rgb(0xBE_18_5D)
                }
            }
            ColumnKind::Temporal => {
                if dark {
                    rgb(0xFB_BF_24)
                } else {
                    rgb(0xA1_62_07)
                }
            }
            ColumnKind::Other => self.text_dim,
        }
    }

    /// An iced [`Theme`] derived from these tokens, so stock widgets match.
    #[must_use]
    pub fn iced_theme(&self) -> Theme {
        let name = match self.appearance {
            Appearance::Dark => "DataWorks Dark",
            Appearance::Light => "DataWorks Light",
        };
        Theme::custom(
            name,
            Palette {
                background: self.bg_base,
                text: self.text,
                primary: self.accent,
                success: self.success,
                warning: self.warning,
                danger: self.danger,
            },
        )
    }
}

/// Blends `top` over `base` with `top`'s alpha replaced by `amount`.
#[must_use]
pub fn mix(base: Color, top: Color, amount: f32) -> Color {
    let t = amount.clamp(0.0, 1.0);
    Color {
        r: base.r + (top.r - base.r) * t,
        g: base.g + (top.g - base.g) * t,
        b: base.b + (top.b - base.b) * t,
        a: base.a + (top.a - base.a) * t,
    }
}

/// Returns `c` with alpha `a`.
#[must_use]
pub const fn with_alpha(c: Color, a: f32) -> Color {
    alpha(c, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn luminance(c: Color) -> f32 {
        let lin = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (l1, l2) = (luminance(a), luminance(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn text_meets_wcag_contrast() {
        for t in [Tokens::DARK, Tokens::LIGHT] {
            for bg in [t.bg_canvas, t.bg_base, t.bg_panel, t.bg_raised] {
                assert!(
                    contrast(t.text, bg) >= 7.0,
                    "AAA body text on {:?}",
                    t.appearance
                );
                assert!(
                    contrast(t.text_dim, bg) >= 4.5,
                    "AA secondary on {:?}",
                    t.appearance
                );
            }
            for kind in [
                ColumnKind::Integer,
                ColumnKind::Float,
                ColumnKind::Text,
                ColumnKind::Boolean,
                ColumnKind::Temporal,
                ColumnKind::Other,
            ] {
                assert!(
                    contrast(t.kind_color(kind), t.bg_base) >= 3.0,
                    "{kind:?} badge legible on {:?}",
                    t.appearance
                );
            }
        }
    }

    #[test]
    fn appearance_round_trips() {
        let a = Appearance::default();
        assert_eq!(a, Appearance::Dark, "dark first");
        assert_eq!(a.toggled().toggled(), a, "toggle is an involution");
        assert_eq!(
            Tokens::for_appearance(Appearance::Light),
            Tokens::LIGHT,
            "light"
        );
        assert_eq!(
            Tokens::for_appearance(Appearance::Dark),
            Tokens::DARK,
            "dark"
        );
    }

    #[test]
    fn color_helpers() {
        let m = mix(Color::BLACK, Color::WHITE, 0.5);
        assert!((m.r - 0.5).abs() < 1e-6, "midpoint");
        assert_eq!(
            mix(Color::BLACK, Color::WHITE, 7.0),
            Color::WHITE,
            "clamped"
        );
        assert!(
            (with_alpha(Color::WHITE, 0.25).a - 0.25).abs() < f32::EPSILON,
            "alpha"
        );
        assert_eq!(
            rgb(0xFF_00_00),
            Color::from_rgb(1.0, 0.0, 0.0),
            "hex decode"
        );
        let theme = Tokens::DARK.iced_theme();
        assert_eq!(
            theme.palette().primary,
            Tokens::DARK.accent,
            "theme uses accent"
        );
        assert_eq!(
            Tokens::LIGHT.iced_theme().palette().background,
            Tokens::LIGHT.bg_base,
            "bg"
        );
    }
}
