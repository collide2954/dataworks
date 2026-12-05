// SPDX-License-Identifier: Apache-2.0
//! DataWorks: a fast, visual data science IDE.
#![forbid(unsafe_code)]
// Release builds on Windows are GUI apps (no console window).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod args;
mod capture;
mod explorer;
mod view;

use std::io::Write as _;
use std::process::ExitCode;

use dataworks_platform::Chrome;
use dataworks_ui::fonts;
use iced::{Size, Subscription, window};

use crate::app::{App, Message};
use crate::args::{Args, USAGE};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,dataworks=info".into()),
        )
        .init();

    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            tracing::error!("{e}");
            let _ignored = std::io::stderr().write_all(USAGE.as_bytes());
            return ExitCode::from(2);
        }
    };
    if args.help {
        let _ignored = std::io::stdout().write_all(USAGE.as_bytes());
        return ExitCode::SUCCESS;
    }

    let chrome = Chrome::detect_for(
        args.chrome
            .unwrap_or_else(dataworks_platform::Platform::current),
    );
    let mut app = iced::application(move || App::boot(args.clone()), App::update, view::view)
        .title(App::title)
        .theme(|app: &App| app.tokens.iced_theme())
        .subscription(subscription)
        .window(window_settings(&chrome))
        .default_font(fonts::UI)
        .antialiasing(true);
    for font in fonts::ALL {
        app = app.font(font);
    }
    match app.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("DataWorks failed to start: {e}");
            ExitCode::FAILURE
        }
    }
}

fn subscription(_app: &App) -> Subscription<Message> {
    window::resize_events().map(|(_, size)| Message::Resized(size))
}

/// Native window configuration matching the custom chrome.
fn window_settings(chrome: &Chrome) -> window::Settings {
    window::Settings {
        size: Size::new(1440.0, 900.0),
        min_size: Some(Size::new(900.0, 560.0)),
        // macOS keeps native decorations (traffic lights) under a transparent
        // title bar; Windows and Linux draw everything themselves.
        decorations: chrome.native_buttons,
        platform_specific: platform_specific(),
        ..window::Settings::default()
    }
}

#[cfg(target_os = "macos")]
fn platform_specific() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        title_hidden: true,
        titlebar_transparent: true,
        fullsize_content_view: true,
    }
}

#[cfg(target_os = "windows")]
fn platform_specific() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        undecorated_shadow: true,
        corner_preference: window::settings::platform::CornerPreference::Round,
        ..window::settings::PlatformSpecific::default()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_specific() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        application_id: "dev.dataworks.DataWorks".to_owned(),
        ..window::settings::PlatformSpecific::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_platform::{ButtonLayout, Platform};

    #[test]
    fn window_matches_chrome() {
        for os in Platform::ALL {
            let chrome = Chrome::for_os(os, ButtonLayout::windows());
            let s = window_settings(&chrome);
            assert_eq!(
                s.decorations,
                os == Platform::MacOs,
                "{os}: native decorations only on macOS"
            );
            assert!(s.min_size.is_some(), "min size set");
        }
    }
}
