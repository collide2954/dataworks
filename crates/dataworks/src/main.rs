// SPDX-License-Identifier: Apache-2.0
//! DataWorks: a fast, visual data science IDE.
#![forbid(unsafe_code)]
// Release builds on Windows are GUI apps (no console window).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod args;
mod brand;
mod capture;
mod crash;
mod explorer;
mod keymap;
mod project;
mod recent;
mod search;
mod settings;
mod structure;
mod textsearch;
mod tools;
mod view;
mod workspace;

use std::io::Write as _;
use std::process::ExitCode;

use dataworks_platform::Chrome;
use dataworks_ui::fonts;
use iced::{Size, Subscription, window};

use crate::app::{App, KeyPress, Message};
use crate::args::{Args, USAGE};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,dataworks=info".into()),
        )
        .init();

    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(mut a) => {
            a.config = a.config.or_else(dataworks_platform::user_config_dir);
            a.absolute()
        }
        Err(e) => {
            tracing::error!("{e}");
            let _ignored = std::io::stderr().write_all(USAGE.as_bytes());
            return ExitCode::from(2);
        }
    };
    if let Some(config) = &args.config {
        crash::install(config.join("crashes"));
    }
    if args.help {
        let _ignored = std::io::stdout().write_all(USAGE.as_bytes());
        return ExitCode::SUCCESS;
    }

    let size = args
        .size
        .map_or(Size::new(1440.0, 900.0), |(w, h)| Size::new(w, h));
    let chrome = Chrome::detect_for(
        args.chrome
            .unwrap_or_else(dataworks_platform::Platform::current),
    );
    let mut app = iced::application(move || App::boot(args.clone()), App::update, view::view)
        .title(App::title)
        .theme(|app: &App| app.tokens.iced_theme())
        .subscription(subscription)
        .window(window_settings(&chrome, size))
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

fn subscription(app: &App) -> Subscription<Message> {
    let frames = if app.is_animating() {
        window::frames().map(Message::Frame)
    } else {
        Subscription::none()
    };
    let watch = if app.is_watching() {
        iced::time::every(app::POLL).map(|_| Message::Watch(app::WatchEvent::Poll))
    } else {
        Subscription::none()
    };
    // Balloons go after a few seconds, with nothing moving meanwhile.
    let clock = if app.wants_ticks() {
        iced::time::every(app::BALLOON_TICK).map(Message::Frame)
    } else {
        Subscription::none()
    };
    // A dragged tab lets go wherever the button goes up.
    let drop = if app.dragging_tab() {
        iced::event::listen_with(tab_released)
    } else {
        Subscription::none()
    };
    // A press in the Project tree: follow the pointer until it lets go.
    let tree = if app.tree_pressed() {
        iced::event::listen_with(tree_pointer)
    } else {
        Subscription::none()
    };
    Subscription::batch([
        clock,
        drop,
        tree,
        window::resize_events().map(|(_, size)| Message::Resized(size)),
        iced::event::listen_with(key_event),
        frames,
        watch,
        window::close_requests().map(|_| Message::TitleBar(dataworks_ui::titlebar::Action::Close)),
    ])
}

/// The left button going up, ending a tab drag.
fn tab_released(event: iced::Event, _: iced::event::Status, _: window::Id) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left
        ))
    )
    .then_some(Message::Tab(app::TabEvent::Release))
}

/// The pointer moving and letting go, during a press in the Project tree.
fn tree_pointer(event: iced::Event, _: iced::event::Status, _: window::Id) -> Option<Message> {
    use app::TreeDragEvent::{Moved, Release};
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::TreeDrag(Moved(position)))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::TreeDrag(Release))
        }
        _ => None,
    }
}

/// Forwards key presses, noting whether a widget already handled them,
/// Ctrl going up, and the mouse's Back and Forward buttons.
fn key_event(event: iced::Event, status: iced::event::Status, _: window::Id) -> Option<Message> {
    // A mouse's side buttons go Back and Forward, as in JetBrains IDEs.
    if let iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)) = event {
        return match button {
            iced::mouse::Button::Back => Some(Message::Command(keymap::Command::Back)),
            iced::mouse::Button::Forward => Some(Message::Command(keymap::Command::Forward)),
            // A press on a Project tree row may start a drag.
            iced::mouse::Button::Left => Some(Message::TreeDrag(app::TreeDragEvent::Press)),
            _ => None,
        };
    }
    // Ctrl going up ends a Ctrl+Tab in the Switcher. Always listened for:
    // a quick Ctrl+Tab lets go before a listener started with the Switcher
    // would hear it.
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) = event {
        return (!m.control()).then_some(Message::Switcher(app::SwitcherEvent::Release));
    }
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        repeat,
        ..
    }) = event
    else {
        return None;
    };
    Some(Message::Key(KeyPress {
        key,
        physical: physical_key,
        modifiers,
        repeat,
        captured: status == iced::event::Status::Captured,
    }))
}

/// Native window configuration matching the custom chrome.
fn window_settings(chrome: &Chrome, size: Size) -> window::Settings {
    let min = Size::new(900.0, 560.0);
    window::Settings {
        size: size.max(min),
        min_size: Some(min),
        icon: brand::window_icon(),
        // macOS keeps native decorations (traffic lights) under a transparent
        // title bar; Windows and Linux draw everything themselves.
        decorations: chrome.native_buttons,
        platform_specific: platform_specific(),
        // Closing goes through the app, which saves consoles first.
        exit_on_close_request: false,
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
            let s = window_settings(&chrome, Size::new(100.0, 2000.0));
            assert_eq!(
                s.size,
                Size::new(900.0, 2000.0),
                "at least the minimum size"
            );
            assert_eq!(
                s.decorations,
                os == Platform::MacOs,
                "{os}: native decorations only on macOS"
            );
            assert!(s.min_size.is_some(), "min size set");
        }
    }

    /// A tab drag and a tree press listen for the pointer only while they
    /// last; a release ends a tab drag.
    #[test]
    fn subscribes_while_dragging() {
        let (_d, mut a, id) = app::tests::ready();
        let _quiet = subscription(&a);
        let _task = a.update(Message::Tab(app::TabEvent::Press(id)));
        assert!(a.dragging_tab());
        let root = a.explorer.root.clone().unwrap();
        let _task = a.update(Message::TreeDrag(app::TreeDragEvent::Enter(root)));
        let _task = a.update(Message::TreeDrag(app::TreeDragEvent::Press));
        assert!(a.tree_pressed());
        let _busy = subscription(&a);
        let w = window::Id::unique();
        let up = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        assert!(matches!(
            tab_released(up, iced::event::Status::Ignored, w),
            Some(Message::Tab(app::TabEvent::Release))
        ));
        let other = iced::Event::Mouse(iced::mouse::Event::CursorLeft);
        assert!(tab_released(other.clone(), iced::event::Status::Ignored, w).is_none());
        assert!(tree_pointer(other, iced::event::Status::Ignored, w).is_none());
        for button in [iced::mouse::Button::Back, iced::mouse::Button::Forward] {
            let side = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button));
            assert!(matches!(
                key_event(side, iced::event::Status::Ignored, w),
                Some(Message::Command(_))
            ));
        }
        let right = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Right,
        ));
        assert!(key_event(right, iced::event::Status::Ignored, w).is_none());
    }

    #[test]
    fn forwards_key_presses() {
        use iced::keyboard::{Event, Key, Location, Modifiers, key};
        let physical = key::Physical::Code(key::Code::KeyA);
        let pressed = iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Character("a".into()),
            modified_key: Key::Character("a".into()),
            physical_key: physical,
            location: Location::Standard,
            modifiers: Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        let id = window::Id::unique();
        let Some(Message::Key(k)) = key_event(pressed, iced::event::Status::Captured, id) else {
            panic!("key press forwarded");
        };
        assert!(k.captured, "capture status kept");
        assert_eq!(k.modifiers, Modifiers::CTRL, "modifiers kept");
        let released = iced::Event::Keyboard(Event::ModifiersChanged(Modifiers::empty()));
        assert!(
            matches!(
                key_event(released, iced::event::Status::Ignored, id),
                Some(Message::Switcher(app::SwitcherEvent::Release))
            ),
            "Ctrl going up"
        );
        let held = iced::Event::Keyboard(Event::ModifiersChanged(Modifiers::CTRL));
        assert!(
            key_event(held, iced::event::Status::Ignored, id).is_none(),
            "Ctrl going down"
        );
        let pressed =
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
        assert!(
            matches!(
                key_event(pressed, iced::event::Status::Captured, id),
                Some(Message::TreeDrag(app::TreeDragEvent::Press))
            ),
            "a press may start a tree drag"
        );
        let at = iced::Point::new(3.0, 4.0);
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at });
        assert!(matches!(
            tree_pointer(moved, iced::event::Status::Ignored, id),
            Some(Message::TreeDrag(app::TreeDragEvent::Moved(p))) if p == at
        ));
        let released = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        assert!(matches!(
            tree_pointer(released, iced::event::Status::Ignored, id),
            Some(Message::TreeDrag(app::TreeDragEvent::Release))
        ));
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorLeft);
        assert!(
            key_event(moved, iced::event::Status::Ignored, id).is_none(),
            "other events dropped"
        );
    }
}
