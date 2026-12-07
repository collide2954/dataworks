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
    Moved(usize, usize),
    Hovered(Option<grid::Hover>),
    Bar(Action),
    At(Point),
    Under(iced::Rectangle),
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

/// The first point at height `y` in `layout` that hits `want`.
fn point_hitting(layout: &Layout, y: f32, want: grid::Hit) -> Point {
    (0..640_u16)
        .map(|x| Point::new(f32::from(x), y))
        .find(|p| layout.hit(p.x, p.y, View::default()) == want)
        .unwrap()
}

#[test]
fn grid_reports_what_the_pointer_rests_on() {
    use std::time::Duration;

    use dataworks_ui::rest::Rest;

    let fx = GridFixture::new(1_000, 20);
    // Narrow columns, so values are cut off.
    let widths = vec![40.0; fx.ds.columns().len()];
    let size = Size::new(640.0, 200.0);
    let layout = Layout {
        metrics: Metrics::default(),
        widths: widths.clone(),
        frozen: 0,
        rows: fx.ds.row_count(),
        width: size.width,
        height: size.height,
    };
    let m = &layout.metrics;
    let header = point_hitting(&layout, m.header_height / 2.0, grid::Hit::Header(1));
    // Row 1: row 0's name is null.
    let row_y = m.header_height + 1.5 * 26.0;
    let cell = point_hitting(&layout, row_y, grid::Hit::Cell(1, 1));
    let gutter = point_hitting(&layout, row_y, grid::Hit::Gutter(1));
    let grid = DataGrid::new(
        fx.ds.columns(),
        &widths,
        fx.ds.row_count(),
        &fx.page,
        Tokens::DARK,
    )
    .on_hover(Msg::Hovered)
    .into_element();
    let card = iced::widget::text("a card").into();
    let rested = Rest::new(grid, Some(card), 7, Duration::ZERO);
    let mut ui = sim(size, rested.into());
    for p in [header, cell, cell, gutter, header] {
        ui.point_at(p);
        ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    }
    let _snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    ui.simulate([Event::Mouse(mouse::Event::CursorLeft)]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        msgs,
        [
            Msg::Hovered(Some(grid::Hover::Header(1))),
            Msg::Hovered(Some(grid::Hover::Cell(1, 1))),
            Msg::Hovered(None),
            Msg::Hovered(Some(grid::Hover::Header(1))),
            Msg::Hovered(None),
        ],
        "headers and cut-off cells, once each"
    );
}

#[test]
fn grid_sorts_from_header_buttons() {
    let fx = GridFixture::new(1_000, 20);
    let size = Size::new(640.0, 200.0);
    let layout = Layout {
        metrics: Metrics::default(),
        widths: fx.widths.clone(),
        frozen: 0,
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
fn grid_moves_columns_dragged_by_their_headers() {
    let fx = GridFixture::new(100, 20);
    let size = Size::new(640.0, 200.0);
    let layout = Layout {
        metrics: Metrics::default(),
        widths: fx.widths.clone(),
        frozen: 0,
        rows: fx.ds.row_count(),
        width: size.width,
        height: size.height,
    };
    let v = View::default();
    let id = Point::new(layout.column_x(0, v).unwrap() + 20.0, 20.0);
    let past_value = Point::new(layout.column_end(2, v).unwrap() - 5.0, 20.0);
    let grid = DataGrid::new(
        fx.ds.columns(),
        &fx.widths,
        fx.ds.row_count(),
        &fx.page,
        Tokens::DARK,
    )
    .on_select(Msg::Selected)
    .on_move(Msg::Moved)
    .into_element();
    let mut ui = sim(size, grid);
    ui.point_at(id);
    ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    // A wobble is still a click.
    let wobble = Point::new(id.x + 2.0, id.y);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: wobble })]);
    ui.point_at(past_value);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: past_value,
    })]);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("grid-move")).unwrap(),
            "dragged header pixels changed; see tests/snapshots"
        );
    }
    ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    // A plain click moves nothing.
    ui.point_at(id);
    ui.simulate(iced_test::simulator::click());
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        msgs,
        [Msg::Selected(0), Msg::Moved(0, 3), Msg::Selected(0)],
        "dropped past the last column"
    );
}

#[test]
fn grid_shows_columns_in_order_with_frozen_ones_still() {
    let fx = GridFixture::new(1_000, 20);
    let size = Size::new(360.0, 240.0);
    // `value` first and frozen, then `id`; `name` hidden.
    let order = [2, 0];
    let grid = DataGrid::new(
        fx.ds.columns(),
        &fx.widths,
        fx.ds.row_count(),
        &fx.page,
        Tokens::DARK,
    )
    .order(&order)
    .frozen(1)
    .view(View { y: 0.0, x: 30.0 })
    .selected(Some(0))
    .cell(Some((1, 0)))
    .on_select(Msg::Selected)
    .into_element();
    let mut ui = sim(size, grid);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("grid-frozen")).unwrap(),
            "frozen grid pixels changed; see tests/snapshots"
        );
    }
    // The frozen column is where it was, though the view scrolled.
    let layout = Layout {
        metrics: Metrics::default(),
        widths: vec![fx.widths[2], fx.widths[0]],
        frozen: 1,
        rows: fx.ds.row_count(),
        width: size.width,
        height: size.height,
    };
    let x = layout.gutter_width() + 10.0;
    ui.point_at(Point::new(x, 20.0));
    ui.simulate(iced_test::simulator::click());
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(msgs, [Msg::Selected(2)], "the frozen header is `value`");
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

#[test]
fn cards_arriving_draw_part_way_then_exactly_in_place() {
    use dataworks_ui::appear::{Anchor, appear};
    use iced::widget::{container, text};

    let t = Tokens::DARK;
    let card = |progress: Option<f32>| -> Element<'static, Msg> {
        let body = container(text("Rename").size(13))
            .padding(16)
            .width(160)
            .style(move |_| container::Style {
                background: Some(t.bg_raised.into()),
                ..container::Style::default()
            });
        let content: Element<'static, Msg> = match progress {
            Some(p) => appear(body, p, Anchor::Top, Some((t.bg_raised, 8.0))),
            None => body.into(),
        };
        container(content).padding(20).into()
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("appear");
    let _ignored = std::fs::remove_dir_all(&dir);
    let plain = dir.join("plain");
    let shot = |progress| {
        let mut ui = sim(Size::new(220.0, 100.0), card(progress));
        ui.snapshot(&t.iced_theme()).unwrap()
    };
    assert!(shot(None).matches_image(&plain).unwrap(), "saved");
    assert!(
        shot(Some(1.0)).matches_image(&plain).unwrap(),
        "a card that has arrived is drawn as if never moved"
    );
    let mid = shot(Some(0.4));
    if let Some(out) = std::env::var_os("DW_SNAPSHOT_DIR") {
        mid.matches_image(PathBuf::from(out).join("appear-mid"))
            .unwrap();
    }
    assert!(!mid.matches_image(&plain).unwrap(), "part way it differs");
}

#[test]
fn fading_highlights_land_on_the_instant_ones() {
    use dataworks_ui::{hover, style};
    use iced::widget::{button, container, text};

    let t = Tokens::DARK;
    let label = || text("Run").size(13);
    let wrap =
        |b: Element<'static, Msg>| -> Element<'static, Msg> { container(b).padding(10).into() };
    let instant = || {
        wrap(
            button(label())
                .padding([4, 10])
                .style(style::ghost(t, false))
                .on_press(Msg::Selected(0))
                .into(),
        )
    };
    let faded = || {
        wrap(hover::ghost(
            button(label()).padding([4, 10]),
            t,
            false,
            Some(Msg::Selected(0)),
        ))
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hover");
    let _ignored = std::fs::remove_dir_all(&dir);
    let shot = |el: Element<'static, Msg>, hovered: bool| {
        let mut ui = sim(Size::new(120.0, 50.0), el);
        if hovered {
            ui.point_at(Point::new(30.0, 22.0));
            // A move event, as the pointer arriving, then the frame it asks for.
            ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(30.0, 22.0),
            })]);
        }
        ui.snapshot(&t.iced_theme()).unwrap()
    };
    assert!(
        shot(instant(), true)
            .matches_image(dir.join("lit"))
            .unwrap()
    );
    assert!(
        shot(instant(), false)
            .matches_image(dir.join("unlit"))
            .unwrap()
    );
    assert!(
        !shot(instant(), true)
            .matches_image(dir.join("unlit"))
            .unwrap(),
        "hover shows"
    );
    // Motion is off in tests, so the fade lands at once.
    assert!(
        shot(faded(), true).matches_image(dir.join("lit")).unwrap(),
        "lit the same"
    );
    assert!(
        shot(faded(), false)
            .matches_image(dir.join("unlit"))
            .unwrap(),
        "unlit the same"
    );
}

#[test]
fn a_menu_button_reports_where_its_menu_goes() {
    use iced::widget::{column, container};
    let below = |label| {
        dataworks_ui::menu::opens_below(
            container(iced::widget::text(label)).width(80).height(20),
            Msg::Under,
        )
    };
    let right = dataworks_ui::menu::right_clicks(column![below("a"), below("b")], Msg::At);
    let mut ui = sim(Size::new(200.0, 100.0), right);
    // A left press on the second: its bounds.
    ui.point_at(Point::new(10.0, 30.0));
    ui.simulate(iced_test::simulator::click());
    // A right press anywhere: where it was.
    ui.point_at(Point::new(150.0, 90.0));
    ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Right,
    ))]);
    let got: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        got,
        [
            Msg::Under(iced::Rectangle::new(
                Point::new(0.0, 20.0),
                Size::new(80.0, 20.0)
            )),
            Msg::At(Point::new(150.0, 90.0))
        ]
    );
}
