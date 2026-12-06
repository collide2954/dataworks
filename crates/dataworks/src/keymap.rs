// SPDX-License-Identifier: Apache-2.0
//! Keyboard commands and the default JetBrains keymap.
//!
//! Key handling is split in two: [`Chord::from_iced`] turns a raw key event
//! into a layout-independent chord, and [`Keymap`] maps chords to commands.
//! Both are plain data, so every binding is unit-tested.

use std::time::{Duration, Instant};

use dataworks_platform::Platform;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Modifiers};

use crate::tools::Tool;

/// Something the user can invoke from the keyboard or Find Action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Command {
    SearchEverywhere,
    GoToFile,
    GoToColumn,
    GoToLine,
    RecentFiles,
    FileStructure,
    Back,
    Forward,
    Find,
    FindInFiles,
    FindNext,
    FindPrevious,
    Replace,
    CommentLine,
    DuplicateLine,
    MoveLineUp,
    MoveLineDown,
    ExtendSelection,
    ShrinkSelection,
    ReformatCode,
    NextProblem,
    PreviousProblem,
    Undo,
    Redo,
    FindAction,
    NewConsole,
    RunCell,
    RunCellAndAdvance,
    RunSelection,
    Tool(Tool),
    HideAllTools,
    SaveAll,
    Run,
    Stop,
    CloseTab,
    SplitRight,
    SplitDown,
    MoveToOppositeGroup,
    Unsplit,
    NextTab,
    Switcher,
    PreviousTab,
    ToggleTheme,
    OpenSettings,
    IncreaseFontSize,
    DecreaseFontSize,
    ResetFontSize,
    CloseProject,
    UpdateLockFile,
    InstallEnvironment,
    Help,
    ReportProblem,
    About,
}

impl Command {
    /// Every command, in the order Find Action lists them.
    pub(crate) const ALL: [Self; 65] = [
        Self::SearchEverywhere,
        Self::GoToFile,
        Self::GoToColumn,
        Self::GoToLine,
        Self::RecentFiles,
        Self::FileStructure,
        Self::Back,
        Self::Forward,
        Self::Find,
        Self::FindInFiles,
        Self::FindNext,
        Self::FindPrevious,
        Self::Replace,
        Self::CommentLine,
        Self::DuplicateLine,
        Self::MoveLineUp,
        Self::MoveLineDown,
        Self::ExtendSelection,
        Self::ShrinkSelection,
        Self::ReformatCode,
        Self::NextProblem,
        Self::PreviousProblem,
        Self::Undo,
        Self::Redo,
        Self::FindAction,
        Self::NewConsole,
        Self::RunCell,
        Self::RunCellAndAdvance,
        Self::RunSelection,
        Self::Tool(Tool::Project),
        Self::Tool(Tool::Database),
        Self::Tool(Tool::Packages),
        Self::Tool(Tool::Console),
        Self::Tool(Tool::Results),
        Self::Tool(Tool::Run),
        Self::Tool(Tool::Python),
        Self::Tool(Tool::R),
        Self::Tool(Tool::Problems),
        Self::Tool(Tool::Terminal),
        Self::Tool(Tool::Inspector),
        Self::Tool(Tool::Clean),
        Self::Tool(Tool::Notifications),
        Self::HideAllTools,
        Self::SaveAll,
        Self::Run,
        Self::Stop,
        Self::UpdateLockFile,
        Self::InstallEnvironment,
        Self::CloseTab,
        Self::SplitRight,
        Self::SplitDown,
        Self::MoveToOppositeGroup,
        Self::Unsplit,
        Self::NextTab,
        Self::Switcher,
        Self::PreviousTab,
        Self::ToggleTheme,
        Self::OpenSettings,
        Self::IncreaseFontSize,
        Self::DecreaseFontSize,
        Self::ResetFontSize,
        Self::CloseProject,
        Self::Help,
        Self::ReportProblem,
        Self::About,
    ];

    /// Human-readable name, as shown in Find Action.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::SearchEverywhere => "Search Everywhere",
            Self::GoToFile => "Go to File…",
            Self::GoToColumn => "Go to Column…",
            Self::GoToLine => "Go to Line:Column…",
            Self::RecentFiles => "Recent Files",
            Self::FileStructure => "File Structure",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::FindInFiles => "Find in Files…",
            Self::Find => "Find…",
            Self::FindNext => "Find Next",
            Self::FindPrevious => "Find Previous",
            Self::Replace => "Replace…",
            Self::CommentLine => "Comment with Line Comment",
            Self::DuplicateLine => "Duplicate Line or Selection",
            Self::MoveLineUp => "Move Line Up",
            Self::MoveLineDown => "Move Line Down",
            Self::ExtendSelection => "Extend Selection",
            Self::ShrinkSelection => "Shrink Selection",
            Self::ReformatCode => "Reformat Code",
            Self::NextProblem => "Next Highlighted Error",
            Self::PreviousProblem => "Previous Highlighted Error",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::FindAction => "Find Action…",
            Self::NewConsole => "New SQL Console",
            Self::RunCell => "Run Cell",
            Self::RunCellAndAdvance => "Run Cell and Select Below",
            Self::RunSelection => "Execute Selection in Console",
            Self::Tool(tool) => match tool {
                Tool::Project => "Project Tool Window",
                Tool::Database => "Database Tool Window",
                Tool::Packages => "Packages Tool Window",
                Tool::Console => "Console Tool Window",
                Tool::Results => "Results Tool Window",
                Tool::Run => "Run Tool Window",
                Tool::Python => "Python Console Tool Window",
                Tool::R => "R Console Tool Window",
                Tool::Problems => "Problems Tool Window",
                Tool::Terminal => "Terminal Tool Window",
                Tool::Inspector => "Column Inspector Tool Window",
                Tool::Clean => "Clean Tool Window",
                Tool::Notifications => "Notifications Tool Window",
            },
            Self::HideAllTools => "Hide All Tool Windows",
            Self::SaveAll => "Save All",
            Self::Run => "Run Current File",
            Self::Stop => "Stop",
            Self::CloseTab => "Close Tab",
            Self::SplitRight => "Split and Move Right",
            Self::SplitDown => "Split and Move Down",
            Self::MoveToOppositeGroup => "Move to Opposite Group",
            Self::Unsplit => "Unsplit All",
            Self::NextTab => "Select Next Tab",
            Self::PreviousTab => "Select Previous Tab",
            Self::Switcher => "Switcher",
            Self::ToggleTheme => "Switch Light/Dark Theme",
            Self::OpenSettings => "Settings…",
            Self::IncreaseFontSize => "Increase Font Size",
            Self::DecreaseFontSize => "Decrease Font Size",
            Self::ResetFontSize => "Reset Font Size",
            Self::CloseProject => "Close Project",
            Self::UpdateLockFile => "Update Lock File",
            Self::InstallEnvironment => "Install Environment",
            Self::Help => "Help",
            Self::ReportProblem => "Report a Problem…",
            Self::About => "About DataWorks",
        }
    }
}

/// A layout-independent key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyCode {
    Char(char),
    F(u8),
    Left,
    Right,
    Up,
    Down,
    Enter,
    Escape,
    Tab,
    Shift,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
}

/// What the Project tree's own keys do to the selected file or folder, as
/// in JetBrains IDEs. Its right-click menu shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeKey {
    CopyPath,
    CopyRelativePath,
    Rename,
    Delete,
}

impl TreeKey {
    const ALL: [Self; 4] = [
        Self::CopyPath,
        Self::CopyRelativePath,
        Self::Rename,
        Self::Delete,
    ];

    /// Its chord on `platform`.
    pub(crate) const fn chord(self, platform: Platform) -> Chord {
        let mac = matches!(platform, Platform::MacOs);
        let copy = if mac {
            Chord::new(KeyCode::Char('c')).shift().logo()
        } else {
            Chord::new(KeyCode::Char('c')).ctrl().shift()
        };
        match self {
            Self::CopyPath => copy,
            Self::CopyRelativePath => copy.alt(),
            Self::Rename => Chord::new(KeyCode::F(6)).shift(),
            Self::Delete if mac => Chord::new(KeyCode::Backspace),
            Self::Delete => Chord::new(KeyCode::Delete),
        }
    }

    /// The tree key `chord` is on `platform`.
    pub(crate) fn of(chord: Chord, platform: Platform) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.chord(platform) == chord)
    }

    /// Its chord as the menu shows it.
    pub(crate) fn label(self, platform: Platform) -> String {
        self.chord(platform).label(platform)
    }
}

/// A key plus modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "one flag per modifier key")]
pub(crate) struct Chord {
    pub key: KeyCode,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Command on macOS, the Windows key elsewhere.
    pub logo: bool,
}

impl Chord {
    pub(crate) const fn new(key: KeyCode) -> Self {
        Self {
            key,
            ctrl: false,
            alt: false,
            shift: false,
            logo: false,
        }
    }
    const fn ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }
    const fn alt(mut self) -> Self {
        self.alt = true;
        self
    }
    const fn shift(mut self) -> Self {
        self.shift = true;
        self
    }
    const fn logo(mut self) -> Self {
        self.logo = true;
        self
    }

    /// Converts an iced key event. Letters and digits come from the physical
    /// key, so bindings work on every keyboard layout and with Option on macOS.
    pub(crate) fn from_iced(key: &Key, physical: Physical, mods: Modifiers) -> Option<Self> {
        let code = match key {
            Key::Named(named) => named_key(*named)?,
            Key::Character(_) => {
                KeyCode::Char(physical_char(physical).or_else(|| key.to_latin(physical))?)
            }
            Key::Unidentified => return None,
        };
        let code = match code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        Some(Self {
            key: code,
            ctrl: mods.control(),
            alt: mods.alt(),
            shift: mods.shift(),
            logo: mods.logo(),
        })
    }

    /// Whether the chord uses a modifier other than Shift (or is a function
    /// key), so it may fire while a text field has focus.
    pub(crate) const fn is_global(self) -> bool {
        self.ctrl || self.alt || self.logo || matches!(self.key, KeyCode::F(_))
    }

    /// Display form: `Ctrl+Shift+A` on Windows and Linux, `⇧⌘A` on macOS.
    pub(crate) fn label(self, platform: Platform) -> String {
        let key = match self.key {
            KeyCode::Char(c) => c.to_ascii_uppercase().to_string(),
            KeyCode::F(n) => format!("F{n}"),
            KeyCode::Left => "←".to_owned(),
            KeyCode::Right => "→".to_owned(),
            KeyCode::Up => "↑".to_owned(),
            KeyCode::Down => "↓".to_owned(),
            KeyCode::Enter => "Enter".to_owned(),
            KeyCode::Escape => "Esc".to_owned(),
            KeyCode::Tab => "Tab".to_owned(),
            KeyCode::Shift => "Shift".to_owned(),
            KeyCode::Home => "Home".to_owned(),
            KeyCode::End => "End".to_owned(),
            KeyCode::PageUp => "Page Up".to_owned(),
            KeyCode::PageDown => "Page Down".to_owned(),
            KeyCode::Backspace if platform == Platform::MacOs => "⌫".to_owned(),
            KeyCode::Backspace => "Backspace".to_owned(),
            KeyCode::Delete if platform == Platform::MacOs => "⌦".to_owned(),
            KeyCode::Delete => "Delete".to_owned(),
        };
        if platform == Platform::MacOs {
            let mut out = String::new();
            for (on, sym) in [
                (self.ctrl, '⌃'),
                (self.alt, '⌥'),
                (self.shift, '⇧'),
                (self.logo, '⌘'),
            ] {
                if on {
                    out.push(sym);
                }
            }
            out + &key
        } else {
            let mut parts: Vec<&str> = Vec::new();
            for (on, name) in [
                (self.ctrl, "Ctrl"),
                (self.alt, "Alt"),
                (self.shift, "Shift"),
                (self.logo, "Win"),
            ] {
                if on {
                    parts.push(name);
                }
            }
            parts.push(&key);
            parts.join("+")
        }
    }
}

const fn named_key(named: Named) -> Option<KeyCode> {
    Some(match named {
        Named::ArrowLeft => KeyCode::Left,
        Named::ArrowRight => KeyCode::Right,
        Named::ArrowUp => KeyCode::Up,
        Named::ArrowDown => KeyCode::Down,
        Named::Enter => KeyCode::Enter,
        Named::Escape => KeyCode::Escape,
        Named::Tab => KeyCode::Tab,
        Named::Shift => KeyCode::Shift,
        Named::Home => KeyCode::Home,
        Named::End => KeyCode::End,
        Named::PageUp => KeyCode::PageUp,
        Named::PageDown => KeyCode::PageDown,
        Named::Backspace => KeyCode::Backspace,
        Named::Delete => KeyCode::Delete,
        Named::F1 => KeyCode::F(1),
        Named::F2 => KeyCode::F(2),
        Named::F3 => KeyCode::F(3),
        Named::F4 => KeyCode::F(4),
        Named::F5 => KeyCode::F(5),
        Named::F6 => KeyCode::F(6),
        Named::F7 => KeyCode::F(7),
        Named::F8 => KeyCode::F(8),
        Named::F9 => KeyCode::F(9),
        Named::F10 => KeyCode::F(10),
        Named::F11 => KeyCode::F(11),
        Named::F12 => KeyCode::F(12),
        _ => return None,
    })
}

const fn physical_char(physical: Physical) -> Option<char> {
    let Physical::Code(code) = physical else {
        return None;
    };
    Some(match code {
        Code::KeyA => 'a',
        Code::KeyC => 'c',
        Code::KeyD => 'd',
        Code::KeyE => 'e',
        Code::KeyN => 'n',
        Code::KeyO => 'o',
        Code::KeyW => 'w',
        Code::KeyZ => 'z',
        Code::Digit1 => '1',
        Code::Digit4 => '4',
        Code::Digit6 => '6',
        Code::Digit7 => '7',
        Code::Backquote => '`',
        Code::Slash => '/',
        // Shift turns these into `>` and `<` on many layouts.
        Code::Period => '.',
        Code::Comma => ',',
        _ => return None,
    })
}

/// The macOS bindings.
fn mac_bindings() -> Vec<(Chord, Command)> {
    use KeyCode::{Char, Down, Enter, F, Left, Right, Up};
    let c = Chord::new;
    vec![
        (c(Char('o')).shift().logo(), Command::GoToFile),
        (c(Char('o')).alt().logo(), Command::GoToColumn),
        (c(Char('l')).logo(), Command::GoToLine),
        (c(Char('e')).logo(), Command::RecentFiles),
        (c(F(12)).logo(), Command::FileStructure),
        (c(Char('[')).logo(), Command::Back),
        (c(Char(']')).logo(), Command::Forward),
        (c(Char('f')).shift().logo(), Command::FindInFiles),
        (c(Char('f')).logo(), Command::Find),
        (c(Char('g')).logo(), Command::FindNext),
        (c(Char('g')).shift().logo(), Command::FindPrevious),
        (c(Char('r')).logo(), Command::Replace),
        (c(Char('/')).logo(), Command::CommentLine),
        (c(Char('d')).logo(), Command::DuplicateLine),
        (c(Up).alt(), Command::ExtendSelection),
        (c(Down).alt(), Command::ShrinkSelection),
        (c(Char('z')).logo(), Command::Undo),
        (c(Char('z')).shift().logo(), Command::Redo),
        (c(Char('l')).alt().logo(), Command::ReformatCode),
        (c(Enter).logo(), Command::RunCell),
        (c(Char('a')).shift().logo(), Command::FindAction),
        (c(Char('1')).logo(), Command::Tool(Tool::Project)),
        (c(Char('4')).logo(), Command::Tool(Tool::Console)),
        (c(Char('6')).logo(), Command::Tool(Tool::Problems)),
        (c(Char('7')).logo(), Command::Tool(Tool::Inspector)),
        (c(Char('8')).logo(), Command::Tool(Tool::Results)),
        (c(F(10)).shift().logo(), Command::NewConsole),
        (c(F(12)).shift().logo(), Command::HideAllTools),
        (c(Char('w')).logo(), Command::CloseTab),
        (c(Char('s')).logo(), Command::SaveAll),
        (c(Char('r')).ctrl(), Command::Run),
        (c(F(2)).logo(), Command::Stop),
        (c(Right).ctrl(), Command::NextTab),
        (c(Left).ctrl(), Command::PreviousTab),
        (c(Char(',')).logo(), Command::OpenSettings),
    ]
}

/// The Windows and Linux bindings.
fn other_bindings() -> Vec<(Chord, Command)> {
    use KeyCode::{Char, Enter, F, Left, Right};
    let c = Chord::new;
    vec![
        (c(Char('n')).ctrl().shift(), Command::GoToFile),
        (c(Char('n')).ctrl().alt().shift(), Command::GoToColumn),
        (c(Char('g')).ctrl(), Command::GoToLine),
        (c(Char('e')).ctrl(), Command::RecentFiles),
        (c(F(12)).ctrl(), Command::FileStructure),
        (c(Left).ctrl().alt(), Command::Back),
        (c(Right).ctrl().alt(), Command::Forward),
        (c(Char('f')).ctrl().shift(), Command::FindInFiles),
        (c(Char('f')).ctrl(), Command::Find),
        (c(F(3)), Command::FindNext),
        (c(F(3)).shift(), Command::FindPrevious),
        (c(Char('r')).ctrl(), Command::Replace),
        (c(Char('/')).ctrl(), Command::CommentLine),
        (c(Char('d')).ctrl(), Command::DuplicateLine),
        (c(Char('w')).ctrl(), Command::ExtendSelection),
        (c(Char('w')).ctrl().shift(), Command::ShrinkSelection),
        (c(Char('z')).ctrl(), Command::Undo),
        (c(Char('z')).ctrl().shift(), Command::Redo),
        (c(Char('l')).ctrl().alt(), Command::ReformatCode),
        (c(Enter).ctrl(), Command::RunCell),
        (c(Char('a')).ctrl().shift(), Command::FindAction),
        (c(Char('1')).alt(), Command::Tool(Tool::Project)),
        (c(Char('4')).alt(), Command::Tool(Tool::Console)),
        (c(Char('6')).alt(), Command::Tool(Tool::Problems)),
        (c(Char('7')).alt(), Command::Tool(Tool::Inspector)),
        (c(Char('8')).alt(), Command::Tool(Tool::Results)),
        (c(F(10)).ctrl().shift(), Command::NewConsole),
        (c(F(12)).ctrl().shift(), Command::HideAllTools),
        (c(F(4)).ctrl(), Command::CloseTab),
        (c(Char('s')).ctrl(), Command::SaveAll),
        (c(F(10)).shift(), Command::Run),
        (c(F(2)).ctrl(), Command::Stop),
        (c(Right).alt(), Command::NextTab),
        (c(Left).alt(), Command::PreviousTab),
        (c(Char('s')).ctrl().alt(), Command::OpenSettings),
    ]
}

/// Maps chords to commands.
#[derive(Debug, Clone)]
pub(crate) struct Keymap {
    platform: Platform,
    bindings: Vec<(Chord, Command)>,
}

impl Keymap {
    /// The default JetBrains keymap ("macOS" variant on macOS).
    pub(crate) fn jetbrains(platform: Platform) -> Self {
        use KeyCode::{Char, Down, Enter, F, Tab, Up};
        let c = Chord::new;
        let mut bindings = if platform == Platform::MacOs {
            mac_bindings()
        } else {
            other_bindings()
        };
        // The same everywhere.
        bindings.extend([
            (c(Up).alt().shift(), Command::MoveLineUp),
            (c(Down).alt().shift(), Command::MoveLineDown),
            (c(F(2)), Command::NextProblem),
            (c(F(2)).shift(), Command::PreviousProblem),
            (c(Enter).shift(), Command::RunCellAndAdvance),
            (c(Char('e')).alt().shift(), Command::RunSelection),
            (c(F(12)).alt(), Command::Tool(Tool::Terminal)),
            (c(Char('`')).ctrl(), Command::ToggleTheme),
            (c(Char('.')).alt().shift(), Command::IncreaseFontSize),
            (c(Char(',')).alt().shift(), Command::DecreaseFontSize),
            (c(F(1)), Command::Help),
            (c(Tab).ctrl(), Command::Switcher),
        ]);
        Self { platform, bindings }
    }

    /// The command bound to `chord`.
    pub(crate) fn command(&self, chord: Chord) -> Option<Command> {
        self.bindings
            .iter()
            .find(|(c, _)| *c == chord)
            .map(|(_, cmd)| *cmd)
    }

    /// Display form of the shortcut for `command`, if it has one.
    pub(crate) fn shortcut(&self, command: Command) -> Option<String> {
        if command == Command::SearchEverywhere {
            return Some(if self.platform == Platform::MacOs {
                "Double ⇧".to_owned()
            } else {
                "Double Shift".to_owned()
            });
        }
        self.bindings
            .iter()
            .find(|(_, cmd)| *cmd == command)
            .map(|(c, _)| c.label(self.platform))
    }
}

/// Detects Shift pressed twice in quick succession (Search Everywhere).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DoubleShift {
    last: Option<Instant>,
}

impl DoubleShift {
    /// Longest gap between the two presses.
    pub(crate) const WINDOW: Duration = Duration::from_millis(400);

    /// Feeds one key press; returns `true` on the second of two quick,
    /// uninterrupted Shift presses.
    pub(crate) fn press(&mut self, is_shift: bool, now: Instant) -> bool {
        if !is_shift {
            self.last = None;
            return false;
        }
        match self.last.take() {
            Some(prev) if now.saturating_duration_since(prev) <= Self::WINDOW => true,
            _ => {
                self.last = Some(now);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::NativeCode;

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn chords_from_iced_events() {
        let code = |c| Physical::Code(c);
        let chord = Chord::from_iced(
            &ch("A"),
            code(Code::KeyA),
            Modifiers::CTRL | Modifiers::SHIFT,
        )
        .unwrap();
        assert_eq!(
            chord,
            Chord::new(KeyCode::Char('a')).ctrl().shift(),
            "ctrl+shift+a"
        );
        // Option+1 on macOS types "¡": the physical key wins.
        let alt1 = Chord::from_iced(&ch("¡"), code(Code::Digit1), Modifiers::ALT).unwrap();
        assert_eq!(alt1.key, KeyCode::Char('1'), "physical digit");
        // Keys outside the physical table fall back to the logical character.
        let z = Chord::from_iced(&ch("z"), code(Code::KeyZ), Modifiers::LOGO).unwrap();
        assert_eq!(z, Chord::new(KeyCode::Char('z')).logo(), "logical fallback");
        let unknown = Physical::Unidentified(NativeCode::Unidentified);
        assert!(
            Chord::from_iced(&ch("ж"), unknown, Modifiers::empty()).is_none(),
            "non-latin without physical key"
        );
        assert!(
            Chord::from_iced(&Key::Unidentified, unknown, Modifiers::empty()).is_none(),
            "unidentified"
        );
        assert!(
            Chord::from_iced(&Key::Named(Named::CapsLock), unknown, Modifiers::empty()).is_none(),
            "unbound named key"
        );
        for (named, want) in [
            (Named::ArrowLeft, KeyCode::Left),
            (Named::ArrowRight, KeyCode::Right),
            (Named::ArrowUp, KeyCode::Up),
            (Named::ArrowDown, KeyCode::Down),
            (Named::Enter, KeyCode::Enter),
            (Named::Escape, KeyCode::Escape),
            (Named::Tab, KeyCode::Tab),
            (Named::Shift, KeyCode::Shift),
            (Named::F1, KeyCode::F(1)),
            (Named::F2, KeyCode::F(2)),
            (Named::F3, KeyCode::F(3)),
            (Named::F4, KeyCode::F(4)),
            (Named::F5, KeyCode::F(5)),
            (Named::F6, KeyCode::F(6)),
            (Named::F7, KeyCode::F(7)),
            (Named::F8, KeyCode::F(8)),
            (Named::F9, KeyCode::F(9)),
            (Named::F10, KeyCode::F(10)),
            (Named::F11, KeyCode::F(11)),
            (Named::F12, KeyCode::F(12)),
        ] {
            let got = Chord::from_iced(&Key::Named(named), unknown, Modifiers::empty());
            assert_eq!(got.map(|c| c.key), Some(want), "{named:?}");
        }
        for (c, want) in [
            (Code::KeyE, 'e'),
            (Code::KeyN, 'n'),
            (Code::KeyO, 'o'),
            (Code::KeyW, 'w'),
            (Code::Digit4, '4'),
            (Code::Digit6, '6'),
            (Code::Digit7, '7'),
            (Code::Backquote, '`'),
        ] {
            assert_eq!(physical_char(code(c)), Some(want), "{c:?}");
        }
    }

    #[test]
    fn global_chords() {
        let a = Chord::new(KeyCode::Char('a'));
        assert!(!a.is_global(), "plain key types text");
        assert!(!a.shift().is_global(), "shift types text");
        assert!(a.ctrl().is_global(), "ctrl");
        assert!(a.alt().is_global(), "alt");
        assert!(a.logo().is_global(), "logo");
        assert!(Chord::new(KeyCode::F(12)).is_global(), "function key");
    }

    #[test]
    fn tree_keys_follow_platform() {
        let pc = Platform::Linux;
        let mac = Platform::MacOs;
        assert_eq!(TreeKey::CopyPath.label(pc), "Ctrl+Shift+C");
        assert_eq!(TreeKey::CopyRelativePath.label(pc), "Ctrl+Alt+Shift+C");
        assert_eq!(TreeKey::CopyPath.label(mac), "⇧⌘C");
        assert_eq!(TreeKey::Rename.label(mac), "⇧F6");
        assert_eq!(TreeKey::Delete.label(pc), "Delete");
        assert_eq!(TreeKey::Delete.label(mac), "⌫");
        let del = Chord::new(KeyCode::Delete);
        assert_eq!(TreeKey::of(del, pc), Some(TreeKey::Delete));
        assert_eq!(TreeKey::of(del, mac), None);
        assert_eq!(del.label(mac), "⌦");
        assert_eq!(Chord::new(KeyCode::Backspace).label(pc), "Backspace");
    }

    #[test]
    fn labels_follow_platform() {
        let c = Chord::new(KeyCode::Char('a')).ctrl().alt().shift().logo();
        assert_eq!(c.label(Platform::Linux), "Ctrl+Alt+Shift+Win+A", "pc");
        assert_eq!(c.label(Platform::MacOs), "⌃⌥⇧⌘A", "mac");
        let keys = [
            (KeyCode::F(4), "F4"),
            (KeyCode::Left, "←"),
            (KeyCode::Right, "→"),
            (KeyCode::Up, "↑"),
            (KeyCode::Down, "↓"),
            (KeyCode::Enter, "Enter"),
            (KeyCode::Escape, "Esc"),
            (KeyCode::Tab, "Tab"),
            (KeyCode::Shift, "Shift"),
        ];
        for (k, want) in keys {
            assert_eq!(Chord::new(k).label(Platform::Windows), want, "{k:?}");
        }
    }

    #[test]
    fn jetbrains_bindings() {
        let pc = Keymap::jetbrains(Platform::Windows);
        let c = Chord::new;
        assert_eq!(
            pc.command(c(KeyCode::Char('a')).ctrl().shift()),
            Some(Command::FindAction),
            "find action"
        );
        assert_eq!(
            pc.command(c(KeyCode::Char('1')).alt()),
            Some(Command::Tool(Tool::Project)),
            "alt+1"
        );
        assert_eq!(pc.command(c(KeyCode::Char('1'))), None, "unbound");
        assert_eq!(
            pc.shortcut(Command::FindAction).as_deref(),
            Some("Ctrl+Shift+A"),
            "label"
        );
        assert_eq!(
            pc.shortcut(Command::SearchEverywhere).as_deref(),
            Some("Double Shift"),
            "double"
        );
        assert_eq!(
            pc.shortcut(Command::Tool(Tool::Database)),
            None,
            "no shortcut"
        );

        let mac = Keymap::jetbrains(Platform::MacOs);
        assert_eq!(
            mac.command(c(KeyCode::Char('o')).shift().logo()),
            Some(Command::GoToFile),
            "mac go to file"
        );
        assert_eq!(
            mac.shortcut(Command::CloseTab).as_deref(),
            Some("⌘W"),
            "mac label"
        );
        assert_eq!(
            mac.shortcut(Command::SearchEverywhere).as_deref(),
            Some("Double ⇧"),
            "mac double"
        );

        // No chord is bound twice on either platform.
        for map in [&pc, &mac] {
            for (i, (a, _)) in map.bindings.iter().enumerate() {
                assert!(
                    map.bindings[i + 1..].iter().all(|(b, _)| b != a),
                    "{a:?} bound twice"
                );
            }
        }
    }

    #[test]
    fn actions_are_unique_and_labelled() {
        let mut labels = std::collections::HashSet::new();
        for a in Command::ALL {
            assert!(labels.insert(a.label()), "{a:?} label unique");
        }
    }

    #[test]
    fn double_shift() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = DoubleShift::default();
        assert!(!d.press(true, t0), "first press arms");
        assert!(d.press(true, ms(200)), "second quick press fires");
        assert!(!d.press(true, ms(300)), "re-armed after firing");
        assert!(!d.press(true, ms(300 + 401)), "too slow: re-arms");
        assert!(d.press(true, ms(300 + 401 + 400)), "boundary is inclusive");
        assert!(!d.press(true, ms(2_000)), "arm");
        assert!(!d.press(false, ms(2_050)), "another key interrupts");
        assert!(!d.press(true, ms(2_100)), "so this only arms");
    }
}
