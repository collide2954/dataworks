// SPDX-License-Identifier: Apache-2.0
//! Smooth wheel scrolling, through real events: a notch glides over frames,
//! a touchpad and Ctrl+wheel go straight through.
#![allow(missing_docs, reason = "integration test crate")]
#![allow(
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    reason = "integration test crate: every item is a test or fixture"
)]

use std::time::{Duration, Instant};

use dataworks_ui::{fonts, hover, smooth};
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::widget::{Space, mouse_area};
use iced::{Element, Event, Length, Point, Size, window};
use iced_test::simulator::Simulator;

/// What the wrapped widget received: pixels, or lines (as a tagged value).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Got {
    Pixels(f32),
    Lines(f32),
}

fn sim<'a>() -> Simulator<'a, Got> {
    let settings = iced::Settings {
        default_font: fonts::UI,
        fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
        ..iced::Settings::default()
    };
    let target: Element<'_, Got> = smooth::wheel(
        mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_scroll(|d| match d {
            ScrollDelta::Pixels { y, .. } => Got::Pixels(y),
            ScrollDelta::Lines { y, .. } => Got::Lines(y),
        }),
    );
    let mut ui = Simulator::with_size(settings, Size::new(300.0, 400.0), target);
    ui.point_at(Point::new(150.0, 200.0));
    ui
}

fn wheel(delta: ScrollDelta) -> Event {
    Event::Mouse(mouse::Event::WheelScrolled { delta })
}

fn frames(ui: &mut Simulator<'_, Got>, count: u64) {
    let t0 = Instant::now();
    for i in 0..count {
        ui.simulate([Event::Window(window::Event::RedrawRequested(
            t0 + Duration::from_millis(16 * i),
        ))]);
    }
}

#[test]
fn notches_glide_over_frames() {
    hover::set_motion(true);
    let mut ui = sim();
    ui.simulate([wheel(ScrollDelta::Lines { x: 0.0, y: -1.0 })]);
    frames(&mut ui, 40);
    let got: Vec<Got> = ui.into_messages().collect();
    let steps: Vec<f32> = got
        .iter()
        .map(|g| match g {
            Got::Pixels(y) => *y,
            Got::Lines(_) => panic!("a notch reached the list: {got:?}"),
        })
        .collect();
    assert!(steps.len() > 3, "several steps: {steps:?}");
    assert!(steps.iter().all(|y| *y < 0.0), "all one way");
    assert!(
        (steps.iter().sum::<f32>() + 60.0).abs() < 1e-3,
        "a whole notch"
    );
    assert!(steps[0].abs() > steps[1].abs(), "eases out");
}

#[test]
fn touchpads_and_zoom_go_straight_through() {
    hover::set_motion(true);
    let mut ui = sim();
    ui.simulate([wheel(ScrollDelta::Pixels { x: 0.0, y: -25.0 })]);
    frames(&mut ui, 3);
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        vec![Got::Pixels(-25.0)]
    );

    let mut ui = sim();
    ui.simulate([
        Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)),
        wheel(ScrollDelta::Lines { x: 0.0, y: -1.0 }),
    ]);
    frames(&mut ui, 3);
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        vec![Got::Lines(-1.0)],
        "Ctrl+wheel is not smoothed"
    );
}
