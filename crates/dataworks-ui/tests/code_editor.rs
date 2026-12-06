// SPDX-License-Identifier: Apache-2.0
//! Headless tests of the code editor widget: real layout, events and CPU
//! rendering via `iced_test`.
#![allow(missing_docs, reason = "integration test crate")]
#![allow(
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    reason = "integration test crate: every item is a test or fixture"
)]

use std::path::PathBuf;

use dataworks_editor::{Action, Click, Editor, Language, Motion};
use dataworks_ui::code::{Binding, CodeEditor, Metrics, Palette};
use dataworks_ui::{Tokens, fonts};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::{Element, Event, Point, Size, window};
use iced_test::simulator::{self, Simulator};

#[derive(Debug, Clone, PartialEq)]
enum Msg {
    Edit(Action),
    Run,
    Zoom(f32),
}

fn settings() -> iced::Settings {
    iced::Settings {
        default_font: fonts::UI,
        fonts: fonts::ALL.iter().map(|f| (*f).into()).collect(),
        ..iced::Settings::default()
    }
}

const SIZE: Size = Size::new(480.0, 220.0);

const SOURCE: &str = r#"import polars as pl

def load(path):
    """Read trips."""
    df = pl.read_parquet(path)  # fast
    return df.filter(pl.col("fare") > 2.5)

TRIPS = load("trips.parquet")
print(len(TRIPS))
"#;

fn view(editor: &Editor) -> Element<'_, Msg> {
    CodeEditor::new(editor, Msg::Edit)
        .palette(&Palette::new(Tokens::DARK))
        .key_binding(|press| match press.key {
            Key::Named(Named::F5) => Binding::Custom(Msg::Run),
            Key::Named(Named::F6) => Binding::Ignore,
            _ => Binding::Default,
        })
        .into()
}

fn key(key: Key, code: Code, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn click_at(ui: &mut Simulator<'_, Msg>, p: Point) {
    ui.point_at(p);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    ui.simulate(simulator::click());
}

#[test]
fn turns_keys_into_actions() {
    let editor = Editor::new(SOURCE, Language::Python);
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    // Keys do nothing until a click focuses the editor.
    ui.simulate([key(
        Key::Named(Named::Enter),
        Code::Enter,
        Modifiers::empty(),
        None,
    )]);
    click_at(&mut ui, Point::new(200.0, 30.0));
    ui.typewrite("x");
    ui.simulate([
        key(
            Key::Named(Named::ArrowDown),
            Code::ArrowDown,
            Modifiers::SHIFT,
            None,
        ),
        key(Key::Named(Named::F5), Code::F5, Modifiers::empty(), None),
        key(Key::Named(Named::F6), Code::F6, Modifiers::empty(), None),
        key(
            Key::Character("c".into()),
            Code::KeyC,
            Modifiers::COMMAND,
            None,
        ),
        key(
            Key::Character("x".into()),
            Code::KeyX,
            Modifiers::COMMAND,
            None,
        ),
        key(
            Key::Character("v".into()),
            Code::KeyV,
            Modifiers::COMMAND,
            None,
        ),
    ]);
    // Clicking outside unfocuses: keys are ignored again.
    click_at(&mut ui, Point::new(200.0, 400.0));
    ui.typewrite("y");
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(
        msgs.contains(&Msg::Edit(Action::Insert("x".into()))),
        "typed: {msgs:?}"
    );
    assert!(
        msgs.contains(&Msg::Edit(Action::Move(Motion::Down, true))),
        "moved"
    );
    assert!(msgs.contains(&Msg::Run), "the app's own key");
    assert!(
        msgs.contains(&Msg::Edit(Action::DeleteLines)),
        "cut a whole line"
    );
    assert!(
        !msgs.contains(&Msg::Edit(Action::Insert("y".into()))),
        "unfocused"
    );
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, Msg::Edit(Action::Insert(s)) if s == "\n")),
        "Enter before focus: {msgs:?}"
    );
}

#[test]
fn turns_clicks_into_actions() {
    let editor = Editor::new(SOURCE, Language::Python);
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    click_at(&mut ui, Point::new(200.0, 30.0));
    // Shift+click extends; a second quick click selects a word.
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::SHIFT,
    ))]);
    click_at(&mut ui, Point::new(120.0, 30.0));
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::empty(),
    ))]);
    click_at(&mut ui, Point::new(120.0, 30.0));
    // Drag to the second row.
    ui.simulate([
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(150.0, 50.0),
        }),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(160.0, 50.0),
        }),
    ]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    let clicks: Vec<(usize, Click, bool)> = msgs
        .iter()
        .filter_map(|m| match m {
            Msg::Edit(Action::Click {
                row, kind, extend, ..
            }) => Some((*row, *kind, *extend)),
            _ => None,
        })
        .collect();
    assert_eq!(
        clicks,
        [
            (1, Click::Caret, false),
            (1, Click::Caret, true),
            (1, Click::Word, false),
            (1, Click::Line, false)
        ],
        "rows from the top, Shift extends, double and triple clicks"
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::Edit(Action::Drag { row: 2, .. }))),
        "dragged: {msgs:?}"
    );
}

#[test]
fn ctrl_wheel_zooms_instead_of_scrolling() {
    let long = SOURCE.repeat(20);
    let editor = Editor::new(&long, Language::Python);
    let zooming: Element<'_, Msg> = CodeEditor::new(&editor, Msg::Edit)
        .on_zoom(Msg::Zoom)
        .into();
    let mut ui = Simulator::with_size(settings(), SIZE, zooming);
    ui.point_at(Point::new(200.0, 100.0));
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::COMMAND,
    ))]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: 1.0 },
    })]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0.0, y: -25.0 },
    })]);
    assert_eq!(editor.view.top(), 0, "no scrolling");
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(msgs, vec![Msg::Zoom(1.0), Msg::Zoom(-0.5)]);

    // Without a zoom handler the wheel scrolls as usual.
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    ui.point_at(Point::new(200.0, 100.0));
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::COMMAND,
    ))]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    })]);
    assert_eq!(editor.view.top(), 3);
}

#[test]
fn scrolls_and_folds_from_the_gutter() {
    let long = SOURCE.repeat(20);
    let editor = Editor::new(&long, Language::Python);
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    ui.point_at(Point::new(200.0, 100.0));
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -2.0 },
    })]);
    assert_eq!(editor.view.top(), 6, "two notches, three rows each");
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0.0, y: 10.0 },
    })]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0.0, y: 20.0 },
    })]);
    assert_eq!(editor.view.top(), 5, "pixels add up to a row");
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::SHIFT,
    ))]);
    ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    })]);
    assert_eq!(editor.view.left(), 3, "Shift scrolls sideways");
    ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::empty(),
    ))]);
    // Row 6 shows line 11 (`def load`): its fold marker, then a number.
    let row = |r: f32| Metrics::default().padding_top + (r + 0.5) * Metrics::default().line_height;
    click_at(&mut ui, Point::new(50.0, row(6.0)));
    click_at(&mut ui, Point::new(14.0, row(3.0)));
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(
        msgs[0],
        Msg::Edit(Action::ToggleFold(11)),
        "the fold marker: {msgs:?}"
    );
    assert!(
        matches!(
            msgs[1],
            Msg::Edit(Action::Click {
                row: 8,
                kind: Click::Line,
                ..
            })
        ),
        "a line number selects its line: {msgs:?}"
    );
}

#[test]
fn keeps_the_caret_blinking_and_the_input_method_placed() {
    let editor = Editor::new(SOURCE, Language::Python);
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    click_at(&mut ui, Point::new(200.0, 30.0));
    let now = iced::time::Instant::now();
    ui.simulate([
        Event::Window(window::Event::RedrawRequested(now)),
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::InputMethod(iced::advanced::input_method::Event::Opened),
        Event::InputMethod(iced::advanced::input_method::Event::Preedit(
            "に".into(),
            None,
        )),
        Event::InputMethod(iced::advanced::input_method::Event::Commit("日本".into())),
        Event::InputMethod(iced::advanced::input_method::Event::Closed),
    ]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(
        msgs.contains(&Msg::Edit(Action::Insert("日本".into()))),
        "committed: {msgs:?}"
    );
}

#[test]
fn keeps_a_big_files_parse_going_each_frame() {
    let line = "def f(x):\n    return [x, 'y', 2.5]  # long enough to fill a file\n";
    let editor = Editor::new(&line.repeat((4 << 20) / line.len()), Language::Python);
    assert!(editor.is_parsing(), "too big to parse at once");
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    ui.simulate([Event::Window(window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ))]);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert_eq!(msgs, [Msg::Edit(Action::Parse)], "another slice");
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name)
}

#[test]
fn renders_code() {
    let mut editor = Editor::new(SOURCE, Language::Python);
    editor.apply(Action::ToggleFold(2));
    editor.apply(Action::Click {
        row: 4,
        column: 2,
        kind: Click::Word,
        extend: false,
        add: false,
    });
    editor.apply(Action::AddCaret { below: true });
    let mut ui = Simulator::with_size(settings(), SIZE, view(&editor));
    // Focus it, so the carets show.
    click_at(&mut ui, Point::new(470.0, 210.0));
    let p = Point::new(10.0, 60.0);
    ui.point_at(p);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    let snap = ui.snapshot(&Tokens::DARK.iced_theme()).unwrap();
    if let Some(dir) = std::env::var_os("DW_SNAPSHOT_DIR") {
        snap.matches_image(PathBuf::from(dir).join("code-editor"))
            .unwrap();
    }
    if cfg!(target_os = "linux") {
        assert!(
            snap.matches_hash(golden("code-editor")).unwrap(),
            "code editor pixels changed; see tests/snapshots"
        );
    }
}
