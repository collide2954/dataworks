// SPDX-License-Identifier: Apache-2.0
//! # dataworks-platform
//!
//! Everything DataWorks needs to know about the host operating system to draw
//! *idiomatic* custom window chrome:
//!
//! * **macOS** keeps the native traffic lights; the window uses a transparent,
//!   full-size content view and our title bar reserves a leading inset.
//! * **Windows** draws Windows 11 style caption buttons on the right.
//! * **Linux** draws client-side decorations and honours the desktop's
//!   button layout (e.g. GNOME's `button-layout` setting).
//!
//!
//! It also interrupts console programs on Windows, which have no signals.
//!
//! This is the *only* crate allowed to contain `unsafe` code (native FFI).
//! `unsafe` lives in dedicated modules, allowed one by one, with `// SAFETY:`
//! comments, which clippy enforces workspace-wide.
#![deny(unsafe_code)]

#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 console FFI, quarantined here")]
mod console_event;
mod desktop;
mod dialog;
mod layout;

#[cfg(windows)]
pub use console_event::interrupt_console;
pub use desktop::{
    config_dir, open, opener, parse_reduced_motion, reduced_motion, reduced_motion_query,
    user_config_dir,
};
pub use dialog::{pick_folder, save_file, start_folder};
pub use layout::{ButtonLayout, WindowButton};

use std::fmt;
use std::str::FromStr;

/// Left inset of custom (Windows/Linux) title bars: a 30 px control placed
/// here is centered over the app's 40 px tool-window stripe.
pub const LEADING_INSET: f32 = 5.0;

/// Desktop platform families with distinct window-chrome conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// Apple macOS.
    MacOs,
    /// Microsoft Windows.
    Windows,
    /// Linux and other free desktops (X11 or Wayland).
    Linux,
}

impl Platform {
    /// Whether a dialog's default button (OK) comes last in its row, as
    /// on macOS. Windows and Linux put it first: OK, Cancel, Apply.
    #[must_use]
    pub const fn default_button_last(self) -> bool {
        matches!(self, Self::MacOs)
    }

    /// The platform this binary was compiled for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    /// All supported platforms.
    pub const ALL: [Self; 3] = [Self::MacOs, Self::Windows, Self::Linux];
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MacOs => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        })
    }
}

/// Error returned when parsing an unknown platform name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownPlatform(pub String);

impl fmt::Display for UnknownPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown platform {:?}; expected macos, windows or linux",
            self.0
        )
    }
}

impl std::error::Error for UnknownPlatform {}

impl FromStr for Platform {
    type Err = UnknownPlatform;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "macos" | "mac" | "darwin" => Ok(Self::MacOs),
            "windows" | "win" => Ok(Self::Windows),
            "linux" | "gnome" | "kde" => Ok(Self::Linux),
            _ => Err(UnknownPlatform(s.to_owned())),
        }
    }
}

/// Window chrome description for one platform.
#[derive(Debug, Clone, PartialEq)]
pub struct Chrome {
    /// Platform conventions in effect.
    pub os: Platform,
    /// Title bar height in logical pixels.
    pub height: f32,
    /// Space reserved before the first title bar item (macOS traffic lights).
    pub leading_inset: f32,
    /// Width of a self-drawn caption button.
    pub button_width: f32,
    /// Self-drawn caption buttons. Empty on macOS, where the OS draws them.
    pub buttons: ButtonLayout,
    /// Whether the OS draws the window frame and caption buttons.
    pub native_buttons: bool,
}

impl Chrome {
    /// Chrome conventions for `os`, using `linux_layout` on Linux.
    #[must_use]
    pub fn for_os(os: Platform, linux_layout: ButtonLayout) -> Self {
        match os {
            Platform::MacOs => Self {
                os,
                height: 38.0,
                leading_inset: 78.0,
                button_width: 0.0,
                buttons: ButtonLayout::default_empty(),
                native_buttons: true,
            },
            Platform::Windows => Self {
                os,
                height: 36.0,
                leading_inset: LEADING_INSET,
                button_width: 46.0,
                buttons: ButtonLayout::windows(),
                native_buttons: false,
            },
            Platform::Linux => Self {
                os,
                height: 38.0,
                leading_inset: LEADING_INSET,
                button_width: 30.0,
                buttons: linux_layout,
                native_buttons: false,
            },
        }
    }

    /// Chrome for the current platform, querying the desktop where needed.
    #[must_use]
    pub fn detect() -> Self {
        Self::detect_for(Platform::current())
    }

    /// Chrome for `os`, querying the desktop's Linux button layout if needed.
    #[must_use]
    pub fn detect_for(os: Platform) -> Self {
        let layout = if os == Platform::Linux {
            layout::detect_linux().unwrap_or_else(ButtonLayout::gnome_default)
        } else {
            ButtonLayout::default_empty()
        };
        Self::for_os(os, layout)
    }

    /// Total width of the self-drawn buttons on the leading (left) edge.
    #[must_use]
    pub fn leading_buttons_width(&self) -> f32 {
        width(self.buttons.left.len(), self.button_width)
    }

    /// Total width of the self-drawn buttons on the trailing (right) edge.
    #[must_use]
    pub fn trailing_buttons_width(&self) -> f32 {
        width(self.buttons.right.len(), self.button_width)
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "button counts are tiny (at most 3)"
)]
fn width(count: usize, each: f32) -> f32 {
    count as f32 * each
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_goes_last_only_on_macos() {
        assert!(Platform::MacOs.default_button_last());
        assert!(!Platform::Windows.default_button_last());
        assert!(!Platform::Linux.default_button_last());
    }

    #[test]
    fn parses_platform_names() {
        assert_eq!(
            "macOS".parse::<Platform>().unwrap(),
            Platform::MacOs,
            "case insensitive"
        );
        assert_eq!(
            " win ".parse::<Platform>().unwrap(),
            Platform::Windows,
            "trimmed alias"
        );
        assert_eq!(
            "kde".parse::<Platform>().unwrap(),
            Platform::Linux,
            "desktop alias"
        );
        let err = "beos".parse::<Platform>().unwrap_err();
        assert!(err.to_string().contains("beos"), "error names input: {err}");
        for os in Platform::ALL {
            assert_eq!(
                os.to_string().parse::<Platform>().unwrap(),
                os,
                "display round trips"
            );
        }
    }

    #[test]
    fn current_is_one_of_all() {
        assert!(
            Platform::ALL.contains(&Platform::current()),
            "current platform is supported"
        );
    }

    #[test]
    fn chrome_matches_platform_conventions() {
        let mac = Chrome::for_os(Platform::MacOs, ButtonLayout::gnome_default());
        assert!(mac.native_buttons, "macOS keeps traffic lights");
        assert!(mac.buttons.is_empty(), "no self-drawn buttons on macOS");
        assert!(mac.leading_inset > 60.0, "room for traffic lights");

        let win = Chrome::for_os(Platform::Windows, ButtonLayout::default_empty());
        assert_eq!(
            win.buttons,
            ButtonLayout::windows(),
            "Windows buttons on the right"
        );
        assert!(
            (win.trailing_buttons_width() - 138.0).abs() < f32::EPSILON,
            "3 x 46px"
        );
        assert!(
            win.leading_buttons_width().abs() < f32::EPSILON,
            "nothing on the left"
        );

        let layout = ButtonLayout::parse_gnome("close,minimize:");
        let linux = Chrome::for_os(Platform::Linux, layout.clone());
        assert_eq!(linux.buttons, layout, "Linux honours the desktop layout");
        assert!(
            (linux.leading_buttons_width() - 60.0).abs() < f32::EPSILON,
            "2 x 30px"
        );
    }

    #[test]
    fn detect_produces_consistent_chrome() {
        for os in Platform::ALL {
            let chrome = Chrome::detect_for(os);
            assert_eq!(chrome.os, os, "requested platform");
            assert_eq!(
                chrome.native_buttons,
                os == Platform::MacOs,
                "native buttons only on macOS"
            );
            assert_eq!(
                chrome.buttons.is_empty(),
                os == Platform::MacOs,
                "self-drawn buttons everywhere but macOS"
            );
        }
        assert_eq!(
            Chrome::detect().os,
            Platform::current(),
            "detect uses current platform"
        );
    }
}
