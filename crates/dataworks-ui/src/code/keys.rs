// SPDX-License-Identifier: Apache-2.0
//! The code editor's keys, after the JetBrains keymaps: the Windows and
//! Linux one, and the macOS one where ⌘ takes Ctrl's place and a few
//! chords differ.

use dataworks_editor::{Action, Motion};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Modifiers};

/// What a key press does in the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// An editor action.
    Edit(Action),
    /// Copy the selection, or the caret's line.
    Copy,
    /// Cut the selection, or the caret's line.
    Cut,
    /// Paste from the clipboard.
    Paste,
}

/// One key press.
#[derive(Debug, Clone, Copy)]
pub struct Press<'a> {
    /// The key, without modifiers applied.
    pub key: &'a Key,
    /// Where it is on the keyboard.
    pub physical: Physical,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// The text it types, if any.
    pub text: Option<&'a str>,
}

/// The command for `press`, on macOS or elsewhere.
#[must_use]
pub fn command(press: Press<'_>, mac: bool) -> Option<Command> {
    let m = press.modifiers;
    if let Key::Named(named) = press.key {
        return named_command(*named, m, mac).map(Command::Edit);
    }
    if let Some(c) = chord(press, mac) {
        return Some(c);
    }
    let text = press.text.filter(|t| !t.chars().any(char::is_control))?;
    // AltGr arrives as Ctrl+Alt on Windows and Linux; it types.
    let typing = if mac {
        !m.logo() && !m.control()
    } else {
        !m.control() || m.alt()
    };
    typing.then(|| Command::Edit(Action::Insert(text.to_owned())))
}

fn named_command(named: Named, m: Modifiers, mac: bool) -> Option<Action> {
    // ⌘ on macOS, Ctrl elsewhere.
    let primary = if mac { m.logo() } else { m.control() };
    // The word modifier: ⌥ on macOS, Ctrl elsewhere.
    let word = if mac { m.alt() } else { m.control() };
    let shift = m.shift();
    let to = |motion| Some(Action::Move(motion, shift));
    match named {
        Named::ArrowLeft if mac && m.logo() => to(Motion::Home),
        Named::ArrowRight if mac && m.logo() => to(Motion::End),
        Named::ArrowUp if mac && m.logo() => to(Motion::DocumentStart),
        Named::ArrowDown if mac && m.logo() => to(Motion::DocumentEnd),
        Named::ArrowLeft if word => to(Motion::WordLeft),
        Named::ArrowRight if word => to(Motion::WordRight),
        Named::ArrowLeft => to(Motion::Left),
        Named::ArrowRight => to(Motion::Right),
        Named::ArrowUp => to(Motion::Up),
        Named::ArrowDown => to(Motion::Down),
        Named::Home if primary => to(Motion::DocumentStart),
        Named::End if primary => to(Motion::DocumentEnd),
        Named::Home => to(Motion::Home),
        Named::End => to(Motion::End),
        Named::PageUp => to(Motion::PageUp),
        Named::PageDown => to(Motion::PageDown),
        Named::Backspace if mac && m.logo() => Some(Action::DeleteLines),
        Named::Backspace if word => Some(Action::DeleteWordLeft),
        Named::Delete if word => Some(Action::DeleteWordRight),
        Named::Backspace => Some(Action::Backspace),
        Named::Delete => Some(Action::Delete),
        Named::Enter => Some(Action::Enter),
        // Ctrl+Tab and the like belong to the app: the switcher.
        Named::Tab if m.control() || m.alt() || m.logo() => None,
        Named::Tab if shift => Some(Action::Unindent),
        Named::Tab => Some(Action::Indent),
        Named::Escape => Some(Action::Collapse),
        Named::Space if !primary => Some(Action::Insert(" ".into())),
        _ => None,
    }
}

/// Chords on character keys: clipboard, undo, occurrences and folding.
fn chord(press: Press<'_>, mac: bool) -> Option<Command> {
    let m = press.modifiers;
    let primary = if mac { m.logo() } else { m.control() };
    let c = match press.physical {
        Physical::Code(code) => code_char(code),
        Physical::Unidentified(_) => None,
    }
    .or_else(|| match press.key {
        Key::Character(s) => s.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    })?;
    let edit = |a| Some(Command::Edit(a));
    match c {
        'a' if primary && !m.shift() => edit(Action::SelectAll),
        'c' if primary => Some(Command::Copy),
        'x' if primary => Some(Command::Cut),
        'v' if primary => Some(Command::Paste),
        'z' if primary && m.shift() => edit(Action::Redo),
        'z' if primary => edit(Action::Undo),
        'y' if !mac && m.control() && !m.alt() => edit(Action::DeleteLines),
        // Add Selection for Next Occurrence and its friends.
        'j' if !mac && m.alt() && m.control() && m.shift() => edit(Action::SelectAllOccurrences),
        'j' if !mac && m.alt() && m.shift() => edit(Action::UnselectOccurrence),
        'j' if !mac && m.alt() && !m.control() => edit(Action::SelectNextOccurrence),
        'g' if mac && m.control() && m.logo() => edit(Action::SelectAllOccurrences),
        'g' if mac && m.control() && m.shift() => edit(Action::UnselectOccurrence),
        'g' if mac && m.control() => edit(Action::SelectNextOccurrence),
        '-' if primary && m.shift() => edit(Action::FoldAll),
        '-' if primary => edit(Action::Fold),
        '=' | '+' if primary && m.shift() => edit(Action::UnfoldAll),
        '=' | '+' if primary => edit(Action::Unfold),
        _ => None,
    }
}

/// The letter or symbol on a key, for layout-independent chords.
const fn code_char(code: Code) -> Option<char> {
    Some(match code {
        Code::KeyA => 'a',
        Code::KeyC => 'c',
        Code::KeyG => 'g',
        Code::KeyJ => 'j',
        Code::KeyV => 'v',
        Code::KeyX => 'x',
        Code::KeyY => 'y',
        Code::KeyZ => 'z',
        Code::Minus | Code::NumpadSubtract => '-',
        Code::Equal | Code::NumpadAdd => '=',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::NativeCode;

    use super::*;

    fn press(
        key: &Key,
        physical: Physical,
        modifiers: Modifiers,
        text: Option<&str>,
        mac: bool,
    ) -> Option<Command> {
        command(
            Press {
                key,
                physical,
                modifiers,
                text,
            },
            mac,
        )
    }

    fn named(n: Named, modifiers: Modifiers, mac: bool) -> Option<Command> {
        press(
            &Key::Named(n),
            Physical::Unidentified(NativeCode::Unidentified),
            modifiers,
            None,
            mac,
        )
    }

    fn letter(c: &str, code: Code, modifiers: Modifiers, mac: bool) -> Option<Command> {
        press(
            &Key::Character(c.into()),
            Physical::Code(code),
            modifiers,
            Some(c),
            mac,
        )
    }

    #[allow(clippy::unnecessary_wraps, reason = "compared with optional commands")]
    fn edit(a: Action) -> Option<Command> {
        Some(Command::Edit(a))
    }

    const NONE: Modifiers = Modifiers::empty();
    const CTRL: Modifiers = Modifiers::CTRL;
    const SHIFT: Modifiers = Modifiers::SHIFT;
    const ALT: Modifiers = Modifiers::ALT;
    const CMD: Modifiers = Modifiers::LOGO;

    #[test]
    fn moves() {
        use {Action as A, Motion as M, Named as N};
        let cases = [
            (N::ArrowLeft, NONE, false, M::Left, false, "left"),
            (N::ArrowRight, SHIFT, false, M::Right, true, "extends"),
            (N::ArrowLeft, CTRL, false, M::WordLeft, false, "a word"),
            (N::ArrowRight, ALT, true, M::WordRight, false, "⌥ on a Mac"),
            (N::ArrowLeft, CMD, true, M::Home, false, "⌘← line start"),
            (N::ArrowRight, CMD, true, M::End, false, "⌘→ line end"),
            (N::ArrowUp, CMD, true, M::DocumentStart, false, "⌘↑"),
            (N::ArrowDown, CMD, true, M::DocumentEnd, false, "⌘↓"),
            (N::ArrowUp, NONE, false, M::Up, false, "up"),
            (N::ArrowDown, NONE, false, M::Down, false, "down"),
            (N::Home, CTRL, false, M::DocumentStart, false, "Ctrl+Home"),
            (N::End, CTRL, false, M::DocumentEnd, false, "Ctrl+End"),
            (N::Home, NONE, false, M::Home, false, "home"),
            (N::End, NONE, false, M::End, false, "end"),
            (N::PageUp, NONE, false, M::PageUp, false, "page up"),
            (N::PageDown, NONE, false, M::PageDown, false, "page down"),
        ];
        for (key, modifiers, mac, motion, extend, what) in cases {
            assert_eq!(
                named(key, modifiers, mac),
                edit(A::Move(motion, extend)),
                "{what}"
            );
        }
    }

    #[test]
    fn edits() {
        assert_eq!(
            named(Named::Backspace, NONE, false),
            edit(Action::Backspace),
            "backspace"
        );
        assert_eq!(
            named(Named::Backspace, CTRL, false),
            edit(Action::DeleteWordLeft),
            "a word"
        );
        assert_eq!(
            named(Named::Backspace, CMD, true),
            edit(Action::DeleteLines),
            "⌘⌫"
        );
        assert_eq!(
            named(Named::Delete, NONE, false),
            edit(Action::Delete),
            "delete"
        );
        assert_eq!(
            named(Named::Delete, CTRL, false),
            edit(Action::DeleteWordRight),
            "a word on"
        );
        assert_eq!(
            named(Named::Enter, NONE, false),
            edit(Action::Enter),
            "enter"
        );
        assert_eq!(named(Named::Tab, NONE, false), edit(Action::Indent), "tab");
        assert_eq!(
            named(Named::Tab, CTRL, false),
            None,
            "ctrl+tab is the app's"
        );
        assert_eq!(
            named(Named::Tab, SHIFT, false),
            edit(Action::Unindent),
            "shift+tab"
        );
        assert_eq!(
            named(Named::Escape, NONE, false),
            edit(Action::Collapse),
            "escape"
        );
        assert_eq!(
            named(Named::Space, NONE, false),
            edit(Action::Insert(" ".into())),
            "space"
        );
        assert_eq!(
            named(Named::Space, CTRL, false),
            None,
            "Ctrl+Space is not typing"
        );
        assert_eq!(named(Named::F1, NONE, false), None, "other keys");
    }

    #[test]
    fn types() {
        assert_eq!(
            letter("q", Code::KeyQ, NONE, false),
            edit(Action::Insert("q".into())),
            "a letter"
        );
        assert_eq!(
            letter("Q", Code::KeyQ, SHIFT, true),
            edit(Action::Insert("Q".into())),
            "shifted"
        );
        assert_eq!(
            letter("@", Code::KeyQ, CTRL | ALT, false),
            edit(Action::Insert("@".into())),
            "AltGr"
        );
        assert_eq!(letter("q", Code::KeyQ, CTRL, false), None, "a chord");
        assert_eq!(letter("q", Code::KeyQ, CMD, true), None, "a ⌘ chord");
        assert_eq!(
            letter("å", Code::KeyQ, ALT, true),
            edit(Action::Insert("å".into())),
            "⌥ types on a Mac"
        );
        assert_eq!(
            press(
                &Key::Character("\u{7f}".into()),
                Physical::Code(Code::KeyQ),
                NONE,
                Some("\u{7f}"),
                false
            ),
            None,
            "control characters"
        );
        assert_eq!(
            press(
                &Key::Unidentified,
                Physical::Unidentified(NativeCode::Unidentified),
                NONE,
                None,
                false
            ),
            None,
            "nothing typed"
        );
    }

    #[test]
    fn chords() {
        use {Action as A, Code as C};
        let cases = [
            ("a", C::KeyA, CTRL, false, edit(A::SelectAll), "select all"),
            ("c", C::KeyC, CMD, true, Some(Command::Copy), "copy"),
            ("x", C::KeyX, CTRL, false, Some(Command::Cut), "cut"),
            ("v", C::KeyV, CTRL, false, Some(Command::Paste), "paste"),
            ("z", C::KeyZ, CTRL, false, edit(A::Undo), "undo"),
            ("z", C::KeyZ, CMD | SHIFT, true, edit(A::Redo), "redo"),
            ("y", C::KeyY, CTRL, false, edit(A::DeleteLines), "Ctrl+Y"),
            ("-", C::Minus, CTRL, false, edit(A::Fold), "fold"),
            (
                "-",
                C::Minus,
                CTRL | SHIFT,
                false,
                edit(A::FoldAll),
                "fold all",
            ),
            ("=", C::Equal, CMD, true, edit(A::Unfold), "unfold"),
            (
                "+",
                C::NumpadAdd,
                CTRL | SHIFT,
                false,
                edit(A::UnfoldAll),
                "all",
            ),
        ];
        for (key, code, modifiers, mac, command, what) in cases {
            assert_eq!(letter(key, code, modifiers, mac), command, "{what}");
        }
    }

    #[test]
    fn occurrences() {
        use Action::UnselectOccurrence as Unselect;
        use Action::{SelectAllOccurrences as All, SelectNextOccurrence as Next};
        let cases = [
            ("j", Code::KeyJ, ALT, false, Next, "Alt+J"),
            ("j", Code::KeyJ, ALT | SHIFT, false, Unselect, "Alt+Shift+J"),
            ("j", Code::KeyJ, CTRL | ALT | SHIFT, false, All, "all"),
            ("g", Code::KeyG, CTRL, true, Next, "⌃G"),
            ("g", Code::KeyG, CTRL | SHIFT, true, Unselect, "⌃⇧G"),
            ("g", Code::KeyG, CTRL | CMD, true, All, "⌃⌘G"),
        ];
        for (key, code, modifiers, mac, action, what) in cases {
            assert_eq!(letter(key, code, modifiers, mac), edit(action), "{what}");
        }
        assert_eq!(
            press(
                &Key::Character("ф".into()),
                Physical::Code(Code::KeyA),
                CTRL,
                Some("ф"),
                false
            ),
            edit(Action::SelectAll),
            "by the key's place, whatever the layout"
        );
        assert_eq!(
            press(
                &Key::Character("A".into()),
                Physical::Unidentified(NativeCode::Unidentified),
                CTRL,
                None,
                false
            ),
            edit(Action::SelectAll),
            "by the character when the place is unknown"
        );
    }
}
