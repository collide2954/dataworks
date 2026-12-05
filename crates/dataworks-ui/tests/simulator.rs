// SPDX-License-Identifier: Apache-2.0
//! Headless UI tests: real layout, events and CPU rendering via `iced_test`.
//!
//! Golden images live in `tests/snapshots/`. They are compared on Linux only
//! (pixel output is deterministic there with the tiny-skia renderer); delete a
//! golden and re-run to regenerate it after an intentional visual change.
#![allow(missing_docs, reason = "integration test crate")]
#![allow(
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    reason = "integration test crate: every item is a test or fixture"
)]

use std::path::PathBuf;

use dataworks_data::polars::prelude::*;
use dataworks_data::{Dataset, Page};
use dataworks_platform::{ButtonLayout, Chrome, Platform};
use dataworks_ui::chart::Histogram;
use dataworks_ui::grid::{self, DataGrid, Layout, Metrics, SortOrder, View};
use dataworks_ui::titlebar::{Action, TitleBar};
use dataworks_ui::{Tokens, fonts};
use iced::mouse::{self, ScrollDelta};
use iced::{Element, Event, Point, Size};
use iced_test::simulator::Simulator;

#[derive(Debug, Clone, PartialEq)]
enum Msg {
    Scrolled(View),
    Wheel(View),
    Selected(usize),
    Sorted(usize),
    Bar(Action),
}

fn settings() -> iced::Settings {
    iced::Settings {
        default_font: fonts::UI,
        fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
        ..iced::Settings::default()
    }
}

fn dataset(rows: i64) -> Dataset {
    let ids: Vec<i64> = (0..rows).collect();
    let names: Vec<Option<String>> = ids
        .iter()
        .map(|i| (i % 5 != 0).then(|| format!("name {i}")))
        .collect();
    let values: Vec<f64> = ids
        .iter()
        .map(|i| f64::from(i32::try_from(*i % 97).unwrap()) * 1.5)
        .collect();
    let df = df!("id" => ids, "name" => names, "value" => values).unwrap();
    Dataset::from_frame("t", df).unwrap()
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name)
}

struct GridFixture {
    ds: Dataset,
    widths: Vec<f32>,
    page: Page,
}

impl GridFixture {
    fn new(rows: i64, loaded: usize) -> Self {
        let ds = dataset(rows);
        let page = ds.page(0, loaded).unwrap();
        let widths = grid::auto_widths(ds.columns(), &page, Metrics::default());
        Self { ds, widths, page }
    }

    fn element(&self, view: View, selected: Option<usize>) -> Element<'_, Msg> {
        DataGrid::new(
            self.ds.columns(),
            &self.widths,
            self.ds.row_count(),
            &self.page,
            Tokens::DARK,
        )
        .view(view)
        .selected(selected)
        .on_scroll(Msg::Scrolled)
        .on_select(Msg::Selected)
        .into_element()
    }
}

fn sim(size: Size, e: Element<'_, Msg>) -> Simulator<'_, Msg> {
    Simulator::with_size(settings(), size, e)
}

#[test]
fn grid_scrolls_selects_and_drags() {
    let fx = GridFixture::new(10_000, 100);
    let mut ui = sim(Size::new(240.0, 400.0), fx.element(View::default(), None));

    // Wheel down three notches over the body.
    ui.point_at(Point::new(150.0, 200.0));
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    })]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: -30.0, y: 0.0 },
    })]);
    // Hover then click a header.
    ui.point_at(Point::new(100.0, 20.0));
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: Point::new(100.0, 20.0),
    })]);
    ui.simulate(iced_test::simulator::click());
    // Drag the scrollbar thumb to the bottom.
    ui.point_at(Point::new(236.0, 60.0));
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: Point::new(236.0, 60.0),
    })]);
    ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    ui.point_at(Point::new(236.0, 399.0));
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: Point::new(236.0, 399.0),
    })]);
    ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    ui.simulate([Event::Mouse(mouse::Event::CursorLeft)]);

    let msgs: Vec<Msg> = ui.into_messages().collect();
    let scrolls: Vec<View> = msgs
        .iter()
        .filter_map(|m| {
            if let Msg::Scrolled(v) = m {
                Some(*v)
            } else {
                None
            }
        })
        .collect();
    assert!(
        (scrolls[0].y - 78.0).abs() < 1e-6,
        "one notch = 3 rows: {scrolls:?}"
    );
    assert!(
        (scrolls[1].x - 30.0).abs() < 1e-3,
        "horizontal pixels: {scrolls:?}"
    );
    assert!(
        msgs.contains(&Msg::Selected(0)),
        "header click selects column: {msgs:?}"
    );
    let last = scrolls.last().unwrap();
    assert!(last.y > 250_000.0, "thumb drag reaches the end: {last:?}");
}

#[test]
fn grid_wheel_notches_accumulate_smoothly() {
    let fx = GridFixture::new(10_000, 100);
    let grid = DataGrid::new(
        fx.ds.columns(),
        &fx.widths,
        fx.ds.row_count(),
        &fx.page,
        Tokens::DARK,
    )
    .on_scroll(Msg::Scrolled)
    .on_wheel(Msg::Wheel)
    // A previous notch is still easing towards 3 rows down.
    .scroll_target(Some(78.0))
    .into_element();
    let mut ui = sim(Size::new(240.0, 400.0), grid);
    ui.point_at(Point::new(150.0, 200.0));
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    })]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0.0, y: -10.0 },
    })]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        msgs,
        [
            Msg::Wheel(View { y: 156.0, x: 0.0 }),
            Msg::Scrolled(View { y: 10.0, x: 0.0 }),
        ],
        "notches add to the target; touchpad pixels stay immediate"
    );
}

#[test]
fn grid_ignores_noop_scrolls() {
    let fx = GridFixture::new(3, 3);
    let mut ui = sim(Size::new(600.0, 400.0), fx.element(View::default(), None));
    ui.point_at(Point::new(200.0, 100.0));
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: 1.0 },
    })]);
    ui.point_at(Point::new(5.0, 100.0));
    ui.simulate(iced_test::simulator::click());
    assert_eq!(
        ui.into_messages().count(),
        0,
        "nothing to scroll, gutter is inert"
    );
}

#[test]
fn grid_sorts_from_header_buttons() {
    let fx = GridFixture::new(1_000, 20);
    let size = Size::new(640.0, 200.0);
    let layout = Layout {
        metrics: Metrics::default(),
        widths: fx.widths.clone(),
        rows: fx.ds.row_count(),
        width: size.width,
        height: size.height,
    };
    let name_end = layout.column_end(1, View::default()).unwrap();
    let grid = DataGrid::new(
        fx.ds.columns(),
        &fx.widths,
        fx.ds.row_count(),
        &fx.page,
        Tokens::DARK,
    )
    .sort(Some((2, SortOrder::Descending)))
    .on_select(Msg::Selected)
    .on_sort(Msg::Sorted)
    .into_element();
    let mut ui = sim(size, grid);
    // Hover the sort button of `name`, then click it and then its title.
    let button = Point::new(name_end - 10.0, 20.0);
    ui.point_at(button);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: button })]);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("grid-sort")).unwrap(),
            "sorted grid pixels changed; see tests/snapshots"
        );
    }
    ui.simulate(iced_test::simulator::click());
    let title = Point::new(name_end - 60.0, 20.0);
    ui.point_at(title);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: title })]);
    ui.simulate(iced_test::simulator::click());
    ui.simulate([Event::Mouse(mouse::Event::CursorLeft)]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        msgs,
        [Msg::Sorted(1), Msg::Selected(1)],
        "the arrow sorts, the title selects"
    );
}

#[test]
fn grid_renders_loaded_and_placeholder_rows() {
    // Only 5 rows loaded: the rest render as loading placeholders.
    let fx = GridFixture::new(1_000, 5);
    let mut ui = sim(
        Size::new(640.0, 360.0),
        fx.element(View { y: 0.0, x: 40.0 }, Some(2)),
    );
    ui.point_at(Point::new(300.0, 100.0));
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: Point::new(300.0, 100.0),
    })]);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("grid")).unwrap(),
            "grid pixels changed; see tests/snapshots"
        );
    }
}

#[test]
fn title_bars_render_for_every_platform() {
    for platform in Platform::ALL {
        for maximized in [false, true] {
            let chrome = Chrome::for_os(
                platform,
                ButtonLayout::parse_gnome("close:minimize,maximize,close"),
            );
            let bar: Element<'_, Msg> = TitleBar::new(&chrome, Tokens::LIGHT)
                .maximized(maximized)
                .leading("DataWorks")
                .view(Msg::Bar);
            let mut ui = sim(Size::new(800.0, 40.0), bar);
            let snap = ui.snapshot(&Tokens::LIGHT.iced_theme()).unwrap();
            if cfg!(target_os = "linux") && !maximized {
                let name = format!("titlebar-{platform}");
                assert!(
                    snap.matches_hash(golden(&name)).unwrap(),
                    "{name} pixels changed"
                );
            }
            // Pressing empty title bar space starts a drag.
            ui.point_at(Point::new(400.0, 20.0));
            ui.simulate(iced_test::simulator::click());
            assert!(
                ui.into_messages().any(|m| m == Msg::Bar(Action::Drag)),
                "{platform}: drag on empty space"
            );
        }
    }
}

#[test]
fn histogram_renders() {
    let h: Element<'_, Msg> = Histogram::new(
        vec![1, 3, 9, 4, 0, 2],
        Tokens::DARK.accent,
        Tokens::DARK.border,
    )
    .into_element(60.0);
    let mut ui = sim(Size::new(200.0, 60.0), h);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("histogram")).unwrap(),
            "histogram pixels changed"
        );
    }
}
