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

/// Code colors for the editor, after the JetBrains default schemes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Syntax {
    /// Reserved words.
    pub keyword: Color,
    /// String literals.
    pub string: Color,
    /// Numeric literals.
    pub number: Color,
    /// Comments.
    pub comment: Color,
    /// Names the engine knows: tables and views.
    pub table: Color,
    /// Functions, called or defined.
    pub function: Color,
    /// Built-in functions such as `print`.
    pub builtin: Color,
    /// Constants, fields and attributes.
    pub constant: Color,
    /// Types and classes.
    pub kind: Color,
    /// Escapes inside strings, and f-string braces.
    pub escape: Color,
    /// Everything else.
    pub plain: Color,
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
    /// The dark palette, after JetBrains Islands Dark: neutral grays and a blue accent.
    pub const DARK: Self = Self {
        appearance: Appearance::Dark,
        bg_canvas: rgb(0x0F_10_12),
        bg_base: rgb(0x1C_1D_20),
        bg_panel: rgb(0x23_24_28),
        bg_raised: rgb(0x2B_2D_30),
        bg_hover: rgb(0x2F_31_35),
        bg_stripe: rgb(0x20_21_24),
        border: rgb(0x31_33_38),
        text: rgb(0xDF_E1_E5),
        text_dim: rgb(0x9C_A0_A8),
        text_faint: rgb(0x6F_73_7A),
        accent: rgb(0x35_74_F0),
        accent_soft: alpha(rgb(0x35_74_F0), 0.24),
        success: rgb(0x5F_B8_65),
        warning: rgb(0xE5_B4_3B),
        danger: rgb(0xE5_48_4D),
    };

    /// The light palette, after JetBrains Islands Light.
    pub const LIGHT: Self = Self {
        appearance: Appearance::Light,
        bg_canvas: rgb(0xE7_E9_ED),
        bg_base: rgb(0xFF_FF_FF),
        bg_panel: rgb(0xF7_F8_FA),
        bg_raised: rgb(0xFF_FF_FF),
        bg_hover: rgb(0xEB_EC_F0),
        bg_stripe: rgb(0xFA_FA_FB),
        border: rgb(0xDF_E1_E5),
        text: rgb(0x1E_1F_22),
        text_dim: rgb(0x5C_60_6B),
        text_faint: rgb(0x81_85_94),
        accent: rgb(0x35_74_F0),
        accent_soft: alpha(rgb(0x35_74_F0), 0.14),
        success: rgb(0x20_80_3A),
        warning: rgb(0x9A_67_00),
        danger: rgb(0xC9_25_2D),
    };

    /// High-contrast dark: black surfaces, white text, visible borders.
    pub const HIGH_CONTRAST_DARK: Self = Self {
        appearance: Appearance::Dark,
        bg_canvas: rgb(0x00_00_00),
        bg_base: rgb(0x0B_0B_0C),
        bg_panel: rgb(0x12_12_14),
        bg_raised: rgb(0x1A_1A_1D),
        bg_hover: rgb(0x2C_2C_33),
        bg_stripe: rgb(0x14_14_17),
        border: rgb(0x8A_8A_93),
        text: rgb(0xFF_FF_FF),
        text_dim: rgb(0xD6_D6_DC),
        text_faint: rgb(0xAE_AE_B6),
        accent: rgb(0x5C_A4_FF),
        accent_soft: alpha(rgb(0x5C_A4_FF), 0.36),
        success: rgb(0x7E_E7_87),
        warning: rgb(0xFF_D3_3D),
        danger: rgb(0xFF_6B_6B),
    };

    /// High-contrast light: white surfaces, black text, dark borders.
    pub const HIGH_CONTRAST_LIGHT: Self = Self {
        appearance: Appearance::Light,
        bg_canvas: rgb(0xD9_DB_E0),
        bg_base: rgb(0xFF_FF_FF),
        bg_panel: rgb(0xFF_FF_FF),
        bg_raised: rgb(0xFF_FF_FF),
        bg_hover: rgb(0xE0_E2_E8),
        bg_stripe: rgb(0xF3_F4_F6),
        border: rgb(0x5A_5D_66),
        text: rgb(0x00_00_00),
        text_dim: rgb(0x2B_2D_33),
        text_faint: rgb(0x4D_50_59),
        accent: rgb(0x0B_50_D0),
        accent_soft: alpha(rgb(0x0B_50_D0), 0.2),
        success: rgb(0x0B_6B_22),
        warning: rgb(0x7A_4F_00),
        danger: rgb(0xA8_14_1B),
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

    /// These tokens with every color's opacity scaled by `opacity` (`0..=1`):
    /// fading a whole surface in or out without touching its widgets.
    #[must_use]
    pub fn faded(self, opacity: f32) -> Self {
        let o = opacity.clamp(0.0, 1.0);
        let f = |c: Color| Color { a: c.a * o, ..c };
        Self {
            appearance: self.appearance,
            bg_canvas: f(self.bg_canvas),
            bg_base: f(self.bg_base),
            bg_panel: f(self.bg_panel),
            bg_raised: f(self.bg_raised),
            bg_hover: f(self.bg_hover),
            bg_stripe: f(self.bg_stripe),
            border: f(self.border),
            text: f(self.text),
            text_dim: f(self.text_dim),
            text_faint: f(self.text_faint),
            accent: f(self.accent),
            accent_soft: f(self.accent_soft),
            success: f(self.success),
            warning: f(self.warning),
            danger: f(self.danger),
        }
    }

    /// Editor code colors for this appearance.
    #[must_use]
    pub const fn syntax(&self) -> Syntax {
        match self.appearance {
            Appearance::Dark => Syntax {
                keyword: rgb(0xCF_8E_6D),
                string: rgb(0x6A_AB_73),
                number: rgb(0x2A_AC_B8),
                comment: rgb(0x8C_90_96),
                table: rgb(0xC7_7D_BB),
                function: rgb(0x56_A8_F5),
                builtin: rgb(0x88_88_C6),
                constant: rgb(0xC7_7D_BB),
                kind: rgb(0x16_BA_AC),
                escape: rgb(0xCF_8E_6D),
                plain: self.text,
            },
            Appearance::Light => Syntax {
                keyword: rgb(0x00_33_B3),
                string: rgb(0x06_7D_17),
                number: rgb(0x17_50_EB),
                comment: rgb(0x6E_6E_6E),
                table: rgb(0x87_10_94),
                function: rgb(0x00_62_7A),
                builtin: rgb(0x00_00_80),
                constant: rgb(0x87_10_94),
                kind: rgb(0x00_80_80),
                escape: rgb(0x00_37_A6),
                plain: self.text,
            },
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

/// WCAG relative luminance of `c`, ignoring alpha.
fn luminance(c: Color) -> f32 {
    let lin = |v: f32| {
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// The WCAG contrast ratio between two opaque colors, from 1 to 21.
#[must_use]
pub fn contrast(a: Color, b: Color) -> f32 {
    let (l1, l2) = (luminance(a), luminance(b));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_colors_are_readable() {
        for t in [Tokens::DARK, Tokens::LIGHT] {
            let s = t.syntax();
            for (name, c) in [
                ("keyword", s.keyword),
                ("string", s.string),
                ("number", s.number),
                ("comment", s.comment),
                ("table", s.table),
                ("function", s.function),
                ("builtin", s.builtin),
                ("constant", s.constant),
                ("kind", s.kind),
                ("escape", s.escape),
                ("plain", s.plain),
            ] {
                assert!(
                    contrast(c, t.bg_base) >= 4.5,
                    "{name} on {:?}: {:.2}",
                    t.appearance,
                    contrast(c, t.bg_base)
                );
            }
        }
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
    fn high_contrast_is_stronger() {
        for (t, normal) in [
            (Tokens::HIGH_CONTRAST_DARK, Tokens::DARK),
            (Tokens::HIGH_CONTRAST_LIGHT, Tokens::LIGHT),
        ] {
            assert_eq!(t.appearance, normal.appearance, "same appearance");
            for bg in [t.bg_canvas, t.bg_base, t.bg_panel, t.bg_raised, t.bg_hover] {
                assert!(contrast(t.text, bg) >= 12.0, "text on {bg:?}");
                assert!(contrast(t.text_dim, bg) >= 7.0, "secondary on {bg:?}");
                assert!(contrast(t.text_faint, bg) >= 4.5, "hints on {bg:?}");
            }
            assert!(
                contrast(t.border, t.bg_base) >= 3.0,
                "borders are visible (WCAG non-text contrast)"
            );
            assert!(
                contrast(t.border, t.bg_base) > contrast(normal.border, normal.bg_base),
                "stronger borders than the normal theme"
            );
            for c in [t.accent, t.success, t.warning, t.danger] {
                assert!(contrast(c, t.bg_base) >= 4.5, "{c:?} legible");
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
    fn fading_scales_every_alpha() {
        let half = Tokens::DARK.faded(0.5);
        for (name, full, faded) in [
            ("canvas", Tokens::DARK.bg_canvas, half.bg_canvas),
            ("base", Tokens::DARK.bg_base, half.bg_base),
            ("panel", Tokens::DARK.bg_panel, half.bg_panel),
            ("raised", Tokens::DARK.bg_raised, half.bg_raised),
            ("hover", Tokens::DARK.bg_hover, half.bg_hover),
            ("stripe", Tokens::DARK.bg_stripe, half.bg_stripe),
            ("border", Tokens::DARK.border, half.border),
            ("text", Tokens::DARK.text, half.text),
            ("dim", Tokens::DARK.text_dim, half.text_dim),
            ("faint", Tokens::DARK.text_faint, half.text_faint),
            ("accent", Tokens::DARK.accent, half.accent),
            ("soft", Tokens::DARK.accent_soft, half.accent_soft),
            ("success", Tokens::DARK.success, half.success),
            ("warning", Tokens::DARK.warning, half.warning),
            ("danger", Tokens::DARK.danger, half.danger),
        ] {
            assert!((faded.a - full.a * 0.5).abs() < 1e-6, "{name} alpha halved");
            assert!((faded.r - full.r).abs() < f32::EPSILON, "{name} hue kept");
        }
        assert_eq!(Tokens::LIGHT.faded(3.0), Tokens::LIGHT, "clamped to opaque");
        assert!(
            Tokens::DARK.faded(-1.0).text.a.abs() < f32::EPSILON,
            "clamped to clear"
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
