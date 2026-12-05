// SPDX-License-Identifier: Apache-2.0
//! Caption button layouts.

use std::process::Command;

/// A self-drawn caption button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowButton {
    /// Minimize the window.
    Minimize,
    /// Toggle maximized state.
    Maximize,
    /// Close the window.
    Close,
}

/// Which caption buttons appear on each side of the title bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonLayout {
    /// Buttons on the leading (left) edge, in order.
    pub left: Vec<WindowButton>,
    /// Buttons on the trailing (right) edge, in order.
    pub right: Vec<WindowButton>,
}

impl ButtonLayout {
    /// No self-drawn buttons (macOS: the OS draws them).
    #[must_use]
    pub const fn default_empty() -> Self {
        Self {
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    /// Windows convention: minimize, maximize, close on the right.
    #[must_use]
    pub fn windows() -> Self {
        Self {
            left: Vec::new(),
            right: vec![
                WindowButton::Minimize,
                WindowButton::Maximize,
                WindowButton::Close,
            ],
        }
    }

    /// GNOME's out-of-the-box layout (`appmenu:minimize,maximize,close`).
    #[must_use]
    pub fn gnome_default() -> Self {
        Self::windows()
    }

    /// Whether there are no buttons at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.left.is_empty() && self.right.is_empty()
    }

    /// Parses a GNOME/GTK `button-layout` string such as
    /// `"close,minimize:appmenu"`. Unknown entries (e.g. `appmenu`, `icon`,
    /// `spacer`) are ignored; a missing `:` puts every button on the left.
    #[must_use]
    pub fn parse_gnome(spec: &str) -> Self {
        let spec = spec.trim().trim_matches(|c| c == '\'' || c == '"');
        let (left, right) = spec.split_once(':').unwrap_or((spec, ""));
        Self {
            left: parse_side(left),
            right: parse_side(right),
        }
    }
}

fn parse_side(side: &str) -> Vec<WindowButton> {
    let mut out = Vec::new();
    for item in side.split(',') {
        let button = match item.trim() {
            "minimize" => WindowButton::Minimize,
            "maximize" => WindowButton::Maximize,
            "close" => WindowButton::Close,
            _ => continue,
        };
        if !out.contains(&button) {
            out.push(button);
        }
    }
    out
}

/// Queries the desktop for its caption button layout.
///
/// Honours `DATAWORKS_BUTTON_LAYOUT` (GNOME syntax) first, then GNOME's
/// `gsettings`. Returns `None` if neither is available.
pub(crate) fn detect_linux() -> Option<ButtonLayout> {
    resolve(
        std::env::var("DATAWORKS_BUTTON_LAYOUT").ok(),
        query_gsettings,
    )
}

fn resolve(
    override_spec: Option<String>,
    query: impl FnOnce() -> Option<String>,
) -> Option<ButtonLayout> {
    if let Some(spec) = override_spec {
        return Some(ButtonLayout::parse_gnome(&spec));
    }
    let layout = ButtonLayout::parse_gnome(&query()?);
    (!layout.is_empty()).then_some(layout)
}

fn query_gsettings() -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use WindowButton::{Close, Maximize, Minimize};

    #[test]
    fn parses_common_gnome_layouts() {
        let cases = [
            (
                "'appmenu:minimize,maximize,close'",
                vec![],
                vec![Minimize, Maximize, Close],
            ),
            (
                "close,minimize,maximize:",
                vec![Close, Minimize, Maximize],
                vec![],
            ),
            ("close:appmenu", vec![Close], vec![]),
            ("icon,spacer:close", vec![], vec![Close]),
            ("close,close:", vec![Close], vec![]),
            ("minimize", vec![Minimize], vec![]),
            ("", vec![], vec![]),
        ];
        for (spec, left, right) in cases {
            assert_eq!(
                ButtonLayout::parse_gnome(spec),
                ButtonLayout { left, right },
                "{spec}"
            );
        }
    }

    #[test]
    fn defaults() {
        assert!(ButtonLayout::default_empty().is_empty(), "empty layout");
        assert!(
            !ButtonLayout::gnome_default().is_empty(),
            "gnome default has buttons"
        );
        assert_eq!(
            ButtonLayout::gnome_default(),
            ButtonLayout::windows(),
            "same order"
        );
    }

    #[test]
    fn resolve_prefers_override_then_desktop() {
        let from_env = resolve(Some("close:".into()), || unreachable!("not queried"));
        assert_eq!(from_env.unwrap().left, vec![Close], "override wins");
        let from_desktop = resolve(None, || Some("':close'".into()));
        assert_eq!(from_desktop.unwrap().right, vec![Close], "desktop used");
        assert_eq!(
            resolve(None, || Some("appmenu:".into())),
            None,
            "empty layout ignored"
        );
        assert_eq!(resolve(None, || None), None, "no desktop");
    }

    #[test]
    fn detection_never_panics() {
        // Result depends on the host desktop; it must simply be well-formed.
        if let Some(layout) = detect_linux() {
            assert!(
                layout.left.len() + layout.right.len() <= 6,
                "bounded: {layout:?}"
            );
        }
    }
}
