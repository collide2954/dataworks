// SPDX-License-Identifier: Apache-2.0
//! Reusable style functions built from [`Tokens`].

use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};

use crate::theme::{Tokens, mix, with_alpha};

/// Corner radius for small controls.
pub const RADIUS_SM: f32 = 5.0;
/// Corner radius for cards and popovers.
pub const RADIUS_MD: f32 = 8.0;
/// Corner radius of islands (JetBrains Islands-style panels).
pub const RADIUS_ISLAND: f32 = 10.0;
/// Gap between islands and around the window edge.
pub const ISLAND_GAP: f32 = 6.0;

/// A rounded island floating on the window canvas.
pub fn island(t: Tokens, bg: Color) -> impl Fn(&Theme) -> container::Style {
    let light = matches!(t.appearance, crate::Appearance::Light);
    move |_| container::Style {
        background: Some(bg.into()),
        border: Border {
            color: if light {
                t.border
            } else {
                with_alpha(t.border, 0.6)
            },
            width: 1.0,
            radius: RADIUS_ISLAND.into(),
        },
        ..container::Style::default()
    }
}

/// A flat surface with a background color.
pub fn surface(bg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(bg.into()),
        ..container::Style::default()
    }
}

/// Side panels.
pub fn panel(t: Tokens) -> impl Fn(&Theme) -> container::Style {
    surface(t.bg_panel)
}

/// A raised card with a hairline border and soft shadow.
pub fn card(t: Tokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(t.bg_raised.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        shadow: Shadow {
            color: with_alpha(Color::BLACK, 0.18),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 10.0,
        },
        ..container::Style::default()
    }
}

/// The footer strip of a card, as Quick Documentation popups show where a
/// name is defined: a shade off the card, with a line above, and the card's
/// bottom corners.
pub fn card_footer(t: Tokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(t.bg_panel.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: iced::border::Radius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: RADIUS_MD - 1.0,
                bottom_left: RADIUS_MD - 1.0,
            },
        },
        ..container::Style::default()
    }
}

/// A 1px divider line.
pub fn divider(t: Tokens) -> impl Fn(&Theme) -> container::Style {
    surface(t.border)
}

/// A small rounded badge with a tinted background.
pub fn badge(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(with_alpha(color, 0.14).into()),
        text_color: Some(color),
        border: Border {
            radius: RADIUS_SM.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// A borderless button that highlights on hover; `active` keeps it lit.
pub fn ghost(t: Tokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match (active, status) {
            (true, _) => Some(t.accent_soft),
            (false, button::Status::Hovered) => Some(t.bg_hover),
            (false, button::Status::Pressed) => Some(with_alpha(t.bg_hover, 0.7)),
            (false, button::Status::Active | button::Status::Disabled) => None,
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color: if active { t.text } else { t.text_dim },
            border: Border {
                radius: RADIUS_SM.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    }
}

/// A tab in a tab strip: a rounded pill, filled when active.
pub fn tab(t: Tokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            Some(t.bg_raised)
        } else if matches!(status, button::Status::Hovered) {
            Some(t.bg_hover)
        } else {
            None
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color: if active { t.text } else { t.text_dim },
            border: Border {
                color: if active { t.border } else { Color::TRANSPARENT },
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..button::Style::default()
        }
    }
}

/// [`ghost`] without its hover background, for buttons wrapped in
/// [`hover::fade`](crate::hover::fade), which draws it fading instead.
pub fn quiet(t: Tokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| ghost(t, active)(theme, unhovered(status))
}

/// [`tab`] without its hover background, as [`quiet`].
pub fn quiet_tab(t: Tokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| tab(t, active)(theme, unhovered(status))
}

const fn unhovered(status: button::Status) -> button::Status {
    match status {
        button::Status::Hovered => button::Status::Active,
        other => other,
    }
}

/// A dialog's default button: filled with the accent.
pub fn primary(t: Tokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => mix(t.accent, Color::WHITE, 0.12),
            button::Status::Pressed => mix(t.accent, Color::BLACK, 0.12),
            button::Status::Active | button::Status::Disabled => t.accent,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: Color::WHITE,
            border: Border {
                radius: RADIUS_SM.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    }
}

/// The outline of buttons and other controls: stronger than [`Tokens::border`],
/// which separates surfaces, so a control reads as something to press
/// (about `#4E5157` in the dark theme, as in JetBrains IDEs).
#[must_use]
pub fn control_border(t: Tokens) -> Color {
    mix(t.border, t.text, 0.18)
}

/// A dialog's other buttons: outlined, on a faint fill.
pub fn secondary(t: Tokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let lift = match status {
            button::Status::Hovered => 0.07,
            button::Status::Pressed => 0.11,
            button::Status::Active | button::Status::Disabled => 0.03,
        };
        button::Style {
            background: Some(mix(t.bg_raised, t.text, lift).into()),
            text_color: t.text,
            border: Border {
                color: control_border(t),
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..button::Style::default()
        }
    }
}

/// The outline around a row of [`segment`]s.
pub fn segmented(t: Tokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(mix(t.bg_raised, t.bg_canvas, 0.35).into()),
        border: Border {
            color: control_border(t),
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        ..container::Style::default()
    }
}

/// One choice of a segmented control: the chosen one is raised and
/// outlined, the others light up on hover.
pub fn segment(t: Tokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = if active {
            Some(mix(t.bg_raised, t.text, 0.12))
        } else {
            match status {
                button::Status::Hovered => Some(t.bg_hover),
                button::Status::Pressed => Some(mix(t.bg_hover, t.text, 0.05)),
                button::Status::Active | button::Status::Disabled => None,
            }
        };
        button::Style {
            background: background.map(Background::Color),
            text_color: if active { t.text } else { t.text_dim },
            border: Border {
                color: if active {
                    control_border(t)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: (RADIUS_SM - 2.0).into(),
            },
            ..button::Style::default()
        }
    }
}

/// The command palette / search field.
pub fn search_field(t: Tokens) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let focused = matches!(status, text_input::Status::Focused { .. });
        text_input::Style {
            background: t.bg_base.into(),
            border: Border {
                color: if focused { t.accent } else { t.border },
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            icon: t.text_faint,
            placeholder: t.text_faint,
            value: t.text,
            selection: t.accent_soft,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_buttons() {
        let t = Tokens::DARK;
        let theme = t.iced_theme();
        let p = primary(t);
        assert_eq!(
            p(&theme, button::Status::Active).background,
            Some(t.accent.into()),
            "primary is the accent"
        );
        for status in [button::Status::Hovered, button::Status::Pressed] {
            assert_ne!(
                p(&theme, status).background,
                Some(t.accent.into()),
                "primary reacts to {status:?}"
            );
        }
        let sec = secondary(t);
        let idle = sec(&theme, button::Status::Active);
        assert!(idle.background.is_some(), "secondary has a faint fill");
        assert_ne!(
            sec(&theme, button::Status::Hovered).background,
            idle.background,
            "secondary hover"
        );
        assert_eq!(idle.border.color, control_border(t), "outlined");
        assert!(
            segment(t, true)(&theme, button::Status::Active)
                .background
                .is_some()
                && segment(t, false)(&theme, button::Status::Active)
                    .background
                    .is_none(),
            "the chosen segment stands out"
        );
    }

    #[test]
    fn controls_are_outlined_visibly_in_every_theme() {
        for t in [
            Tokens::DARK,
            Tokens::LIGHT,
            Tokens::HIGH_CONTRAST_DARK,
            Tokens::HIGH_CONTRAST_LIGHT,
        ] {
            let c = crate::contrast(control_border(t), t.bg_raised);
            assert!(c >= 1.6, "{:?}: outline contrast {c}", t.appearance);
            assert!(
                c > crate::contrast(t.border, t.bg_raised),
                "stronger than a divider"
            );
        }
    }

    #[test]
    fn styles_follow_tokens() {
        let t = Tokens::DARK;
        let theme = t.iced_theme();
        assert_eq!(
            panel(t)(&theme).background,
            Some(t.bg_panel.into()),
            "panel bg"
        );
        assert_eq!(
            divider(t)(&theme).background,
            Some(t.border.into()),
            "divider"
        );
        assert_eq!(card(t)(&theme).border.color, t.border, "card border");
        assert_eq!(
            badge(t.accent)(&theme).text_color,
            Some(t.accent),
            "badge text"
        );

        let g = ghost(t, false);
        assert!(
            g(&theme, button::Status::Active).background.is_none(),
            "idle ghost is flat"
        );
        assert!(
            g(&theme, button::Status::Hovered).background.is_some(),
            "hover lights"
        );
        assert!(
            g(&theme, button::Status::Pressed).background.is_some(),
            "press lights"
        );
        assert_eq!(
            ghost(t, true)(&theme, button::Status::Active).background,
            Some(t.accent_soft.into()),
            "active ghost"
        );

        assert_eq!(
            tab(t, true)(&theme, button::Status::Active).text_color,
            t.text,
            "active tab"
        );
        assert_eq!(
            tab(t, false)(&theme, button::Status::Hovered).background,
            Some(t.bg_hover.into()),
            "hovered tab"
        );
        assert_eq!(
            tab(t, false)(&theme, button::Status::Active).background,
            None,
            "idle tab is flat"
        );

        let f = search_field(t);
        assert_eq!(
            f(&theme, text_input::Status::Active).border.color,
            t.border,
            "idle field"
        );
        assert_eq!(
            f(&theme, text_input::Status::Focused { is_hovered: false })
                .border
                .color,
            t.accent,
            "focused field"
        );
    }
}
