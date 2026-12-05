// SPDX-License-Identifier: Apache-2.0
//! Property tests: any sequence of actions keeps the selections inside
//! the text, and undoing every step gets the original text back.

use proptest::prelude::*;

use crate::editor::{Action, Click, Editor, Motion};
use crate::syntax::Language;

fn motion() -> impl Strategy<Value = Motion> {
    prop_oneof![
        Just(Motion::Left),
        Just(Motion::Right),
        Just(Motion::WordLeft),
        Just(Motion::WordRight),
        Just(Motion::Up),
        Just(Motion::Down),
        Just(Motion::Home),
        Just(Motion::End),
        Just(Motion::PageUp),
        Just(Motion::PageDown),
        Just(Motion::DocumentStart),
        Just(Motion::DocumentEnd),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        (motion(), any::<bool>()).prop_map(|(m, extend)| Action::Move(m, extend)),
        "[a-c :é\t\n]{0,3}".prop_map(Action::Insert),
        "[ab\n]{0,4}".prop_map(Action::Paste),
        (0..12_usize, 0..12_usize, any::<bool>(), any::<bool>()).prop_map(
            |(row, column, extend, add)| Action::Click {
                row,
                column,
                kind: Click::Caret,
                extend,
                add,
            }
        ),
        (0..12_usize, 0..12_usize).prop_map(|(row, column)| Action::Drag { row, column }),
        Just(Action::Enter),
        Just(Action::Backspace),
        Just(Action::Delete),
        Just(Action::DeleteWordLeft),
        Just(Action::Indent),
        Just(Action::Unindent),
        any::<bool>().prop_map(|below| Action::AddCaret { below }),
        Just(Action::SelectNextOccurrence),
        Just(Action::SelectAllOccurrences),
        Just(Action::Collapse),
        (0..10_usize).prop_map(Action::ToggleFold),
        Just(Action::FoldAll),
        Just(Action::ToggleComment),
        Just(Action::Duplicate),
        any::<bool>().prop_map(|down| Action::MoveLines { down }),
        Just(Action::Undo),
        Just(Action::Redo),
        Just(Action::SelectAll),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn edits_stay_consistent(
        text in "[a-c :\n\t]{0,40}",
        actions in prop::collection::vec(action(), 0..30),
    ) {
        let mut e = Editor::new(&text, Language::Python);
        e.view.resize(4, 20);
        for a in actions {
            e.apply(a);
            let len = e.rope().len_chars();
            for s in e.selections().all() {
                prop_assert!(s.anchor <= len && s.head <= len, "inside the text");
            }
            prop_assert!(e.rows() >= 1, "rows");
            e.follow();
        }
        while e.apply(Action::Undo) {}
        prop_assert_eq!(e.text(), text, "undone");
        prop_assert!(!e.is_modified(), "as loaded");
    }
}
