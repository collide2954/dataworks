// SPDX-License-Identifier: Apache-2.0
//! The Settings dialog, as in JetBrains IDEs: pages on the left, changes
//! previewed live, kept with OK or Apply and undone with Cancel.

use dataworks_platform::reduced_motion;
use iced::Task;
use iced::widget::Id;

use super::{App, Level, Message, blocking};
use crate::keymap::Command;
use crate::settings::{self, Motion, Settings};

/// The dialog's search field.
pub(crate) const SETTINGS_SEARCH: Id = Id::new("settings-search");

/// A page of the Settings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsPage {
    /// Theme and motion.
    #[default]
    Appearance,
    /// Keyboard shortcuts.
    Keymap,
}

impl SettingsPage {
    pub(crate) const ALL: [Self; 2] = [Self::Appearance, Self::Keymap];

    /// The page's name in the dialog's list.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Keymap => "Keymap",
        }
    }

    /// Words that find the page, besides its name.
    const fn keywords(self) -> &'static str {
        match self {
            Self::Appearance => {
                "theme color colour dark light high contrast accessibility motion animation reduce \
                 hover preview tooltip card"
            }
            Self::Keymap => "keyboard shortcuts keys bindings",
        }
    }

    /// Whether a search for `query` finds this page.
    pub(crate) fn matches(self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || self.label().to_lowercase().contains(&q)
            || self.keywords().contains(&q)
            || (self == Self::Keymap && Command::ALL.iter().any(|c| command_matches(*c, &q)))
    }
}

/// Whether `command`'s name contains the lowercase `query`.
fn command_matches(command: Command, query: &str) -> bool {
    command.label().to_lowercase().contains(query)
}

/// The commands the Keymap page lists for `query`: all of them unless the
/// query names some.
pub(crate) fn listed_commands(query: &str) -> Vec<Command> {
    let q = query.trim().to_lowercase();
    let named: Vec<Command> = Command::ALL
        .into_iter()
        .filter(|c| command_matches(*c, &q))
        .collect();
    if named.is_empty() {
        Command::ALL.to_vec()
    } else {
        named
    }
}

/// Settings dialog events.
#[derive(Debug, Clone)]
pub(crate) enum SettingsEvent {
    Open,
    Page(SettingsPage),
    Search(String),
    Theme(String),
    Motion(Motion),
    /// Hover previews on or off.
    Previews(bool),
    /// Keep the changes and stay open.
    Apply,
    /// Keep the changes and close.
    Ok,
    /// Undo the changes and close.
    Cancel,
    /// `settings.toml` was written.
    Saved(Result<(), String>),
    /// The operating system's reduce-motion preference, if it has one.
    SystemMotion(Option<bool>),
}

/// The open Settings dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingsDialog {
    pub page: SettingsPage,
    /// The settings as edited, shown live.
    pub draft: Settings,
    /// The search field's text.
    pub query: String,
}

impl App {
    pub(super) fn settings_event(&mut self, event: SettingsEvent) -> Task<Message> {
        match event {
            SettingsEvent::Open => {
                self.popup = None;
                self.dialog = Some(SettingsDialog {
                    page: SettingsPage::default(),
                    draft: self.settings.clone(),
                    query: String::new(),
                });
                return iced::widget::operation::focus(SETTINGS_SEARCH);
            }
            SettingsEvent::Search(query) => {
                if let Some(d) = &mut self.dialog {
                    if !d.page.matches(&query)
                        && let Some(first) =
                            SettingsPage::ALL.into_iter().find(|p| p.matches(&query))
                    {
                        d.page = first;
                    }
                    d.query = query;
                }
            }
            SettingsEvent::Page(page) => {
                if let Some(d) = &mut self.dialog {
                    d.page = page;
                }
            }
            SettingsEvent::Theme(id) => return self.edit_draft(|s| s.theme = id),
            SettingsEvent::Motion(m) => return self.edit_draft(|s| s.motion = m),
            SettingsEvent::Previews(on) => return self.edit_draft(|s| s.previews = on),
            SettingsEvent::Apply => return self.keep_draft(),
            SettingsEvent::Ok => {
                let task = self.keep_draft();
                self.dialog = None;
                return task;
            }
            SettingsEvent::Cancel => {
                self.dialog = None;
                let settings = self.settings.clone();
                self.show(&settings);
            }
            SettingsEvent::Saved(Ok(())) => {}
            SettingsEvent::Saved(Err(e)) => {
                self.log(Level::Error, format!("Settings not saved: {e}"));
            }
            SettingsEvent::SystemMotion(reduced) => {
                self.system_motion = reduced;
                let settings = self.shown_settings().clone();
                self.show(&settings);
            }
        }
        Task::none()
    }

    /// Asks the OS whether it wants reduced motion.
    pub(super) fn query_system_motion(&self) -> Task<Message> {
        if self.screenshot.is_some() {
            return Task::none();
        }
        Task::perform(blocking(|| Ok(reduced_motion())), |r| {
            Message::Settings(SettingsEvent::SystemMotion(r.ok().flatten()))
        })
    }

    /// The settings on screen: the dialog's draft while it is open.
    pub(crate) fn shown_settings(&self) -> &Settings {
        self.dialog.as_ref().map_or(&self.settings, |d| &d.draft)
    }

    /// The OS's reduce-motion preference, if known.
    pub(crate) const fn system_motion(&self) -> Option<bool> {
        self.system_motion
    }

    /// Shows `settings`: their theme's colors and their motion.
    pub(super) fn show(&mut self, settings: &Settings) {
        if let Some(theme) = settings::find(&self.themes, &settings.theme) {
            self.tokens = theme.tokens;
        }
        self.motion = self.screenshot.is_none() && !settings.motion.is_reduced(self.system_motion);
        dataworks_ui::hover::set_motion(self.motion);
    }

    fn edit_draft(&mut self, change: impl FnOnce(&mut Settings)) -> Task<Message> {
        let Some(dialog) = &mut self.dialog else {
            return Task::none();
        };
        change(&mut dialog.draft);
        let draft = dialog.draft.clone();
        self.show(&draft);
        Task::none()
    }

    fn keep_draft(&mut self) -> Task<Message> {
        match self.dialog.as_ref().map(|d| d.draft.clone()) {
            Some(draft) => self.keep(draft),
            None => Task::none(),
        }
    }

    /// Makes `settings` current and saves them.
    pub(super) fn keep(&mut self, settings: Settings) -> Task<Message> {
        self.show(&settings);
        if settings == self.settings {
            return Task::none();
        }
        self.settings = settings.clone();
        let Some(dir) = self.config.clone() else {
            return Task::none();
        };
        Task::perform(blocking(move || settings.save(&dir)), |r| {
            Message::Settings(SettingsEvent::Saved(r))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;
    use crate::keymap::Command;
    use dataworks_ui::Tokens;
    use std::fs;

    fn settings(a: &mut App, e: SettingsEvent) {
        let _task = a.update(Message::Settings(e));
    }

    #[test]
    fn previews_keeps_and_cancels() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            config: Some(d.path().into()),
            ..Args::default()
        });
        assert!(a.motion && a.tokens == Tokens::DARK, "defaults");
        settings(&mut a, SettingsEvent::Theme("light".into()));
        assert!(
            a.dialog.is_none() && a.tokens == Tokens::DARK,
            "closed: ignored"
        );

        settings(&mut a, SettingsEvent::Open);
        settings(&mut a, SettingsEvent::Page(SettingsPage::Keymap));
        assert_eq!(
            a.dialog.as_ref().unwrap().page,
            SettingsPage::Keymap,
            "page"
        );
        settings(&mut a, SettingsEvent::Theme("high-contrast-dark".into()));
        settings(&mut a, SettingsEvent::Motion(Motion::Reduced));
        assert_eq!(a.tokens, Tokens::HIGH_CONTRAST_DARK, "previewed");
        assert!(!a.motion, "motion previewed");
        settings(&mut a, SettingsEvent::Cancel);
        assert!(a.dialog.is_none(), "closed");
        assert!(a.motion && a.tokens == Tokens::DARK, "undone");

        settings(&mut a, SettingsEvent::Open);
        settings(&mut a, SettingsEvent::Theme("light".into()));
        let task = a.update(Message::Settings(SettingsEvent::Apply));
        drop(task);
        assert_eq!(a.settings.theme, "light", "applied");
        assert!(a.dialog.is_some(), "still open");
        // Write synchronously what the returned task would.
        a.settings.save(d.path()).unwrap();
        settings(&mut a, SettingsEvent::Saved(Ok(())));
        settings(&mut a, SettingsEvent::Motion(Motion::Full));
        settings(&mut a, SettingsEvent::Ok);
        assert!(
            a.dialog.is_none() && a.settings.motion == Motion::Full,
            "ok"
        );
        settings(&mut a, SettingsEvent::Apply);
        settings(&mut a, SettingsEvent::Page(SettingsPage::Appearance));

        // Settings load at the next start.
        let b = app(Args {
            config: Some(d.path().into()),
            ..Args::default()
        });
        assert_eq!(b.tokens, Tokens::LIGHT, "theme restored");

        settings(&mut a, SettingsEvent::Saved(Err("disk full".into())));
        assert!(
            a.log.iter().any(|l| l.text.contains("disk full")),
            "save errors are logged"
        );
    }

    #[test]
    fn searches_pages_and_shortcuts() {
        let mut a = app(Args::default());
        settings(&mut a, SettingsEvent::Search("ignored".into()));
        settings(&mut a, SettingsEvent::Open);
        settings(&mut a, SettingsEvent::Search("Tab".into()));
        let d = a.dialog.as_ref().unwrap();
        assert_eq!(
            d.page,
            SettingsPage::Keymap,
            "a shortcut name finds the keymap"
        );
        assert!(!SettingsPage::Appearance.matches("tab"), "not appearance");
        let listed = listed_commands(&d.query);
        assert!(
            listed.len() > 1 && listed.len() < Command::ALL.len(),
            "only matching shortcuts: {listed:?}"
        );
        settings(&mut a, SettingsEvent::Search("contrast".into()));
        assert_eq!(
            a.dialog.as_ref().unwrap().page,
            SettingsPage::Appearance,
            "keywords find pages"
        );
        settings(&mut a, SettingsEvent::Search("zzz".into()));
        assert_eq!(
            a.dialog.as_ref().unwrap().page,
            SettingsPage::Appearance,
            "no match keeps the page"
        );
        assert_eq!(
            listed_commands("keys").len(),
            Command::ALL.len(),
            "page words list all"
        );
        assert!(
            SettingsPage::Keymap.matches("  "),
            "blank matches everything"
        );
    }

    #[test]
    fn follows_the_system_motion_preference() {
        let mut a = app(Args::default());
        assert!(a.motion, "animated by default");
        settings(&mut a, SettingsEvent::SystemMotion(Some(true)));
        assert!(!a.motion, "the OS reduces motion");
        settings(&mut a, SettingsEvent::Open);
        settings(&mut a, SettingsEvent::Motion(Motion::Full));
        assert!(a.motion, "the setting overrides the OS");
        drop(a.query_system_motion());
    }

    #[test]
    fn loads_user_themes_and_reports_problems() {
        let d = tempfile::tempdir().unwrap();
        let themes = d.path().join(settings::THEMES);
        fs::create_dir_all(&themes).unwrap();
        fs::write(themes.join("mine.toml"), "[colors]\naccent = \"#FF0000\"\n").unwrap();
        fs::write(themes.join("bad.toml"), "[colors]\nnope = \"#FF0000\"\n").unwrap();
        fs::write(
            d.path().join(settings::FILE),
            "[appearance]\ntheme = \"mine\"\n",
        )
        .unwrap();
        let a = app(Args {
            config: Some(d.path().into()),
            ..Args::default()
        });
        assert_eq!(
            a.tokens.accent,
            iced::Color::from_rgb8(255, 0, 0),
            "user theme"
        );
        assert!(
            a.log.iter().any(|l| l.text.contains("bad.toml")),
            "broken themes are logged"
        );
        fs::write(d.path().join(settings::FILE), "[[").unwrap();
        let b = app(Args {
            config: Some(d.path().into()),
            theme: Some("light".into()),
            ..Args::default()
        });
        assert_eq!(b.tokens, Tokens::LIGHT, "--theme wins for the run");
        assert!(
            b.log.iter().any(|l| l.text.contains("Settings not loaded")),
            "unreadable settings are logged"
        );
        let mut c = app(Args {
            config: Some(d.path().into()),
            ..Args::default()
        });
        let _task = c.update(Message::Command(Command::ToggleTheme));
        assert_eq!(c.tokens, Tokens::LIGHT, "quick switch");
        assert_eq!(c.settings.theme, "light", "and kept");
        let _task = c.update(Message::Command(Command::OpenSettings));
        assert!(c.dialog.is_some(), "command opens Settings");
    }
}
