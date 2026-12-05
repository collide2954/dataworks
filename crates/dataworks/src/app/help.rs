// SPDX-License-Identifier: Apache-2.0
//! The Help window (F1): getting started, the shortcuts worth learning
//! first, reporting a problem (crash reports included) and About.

use std::path::{Path, PathBuf};

use iced::Task;

use super::{App, Level, Message, Notification};
use crate::crash;
use crate::keymap::Command;

/// Opens links and files in their default apps (recorded in tests).
#[cfg(not(test))]
const OPEN: fn(&str) -> std::io::Result<()> = dataworks_platform::open;
#[cfg(test)]
const OPEN: fn(&str) -> std::io::Result<()> = tests::record_open;

/// The source repository.
pub(crate) const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// A page of the Help window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HelpPage {
    #[default]
    GettingStarted,
    Shortcuts,
    Report,
    About,
}

impl HelpPage {
    pub(crate) const ALL: [Self; 4] = [
        Self::GettingStarted,
        Self::Shortcuts,
        Self::Report,
        Self::About,
    ];

    /// The page's name on the command line.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::GettingStarted => "getting-started",
            Self::Shortcuts => "shortcuts",
            Self::Report => "report",
            Self::About => "about",
        }
    }

    /// The page's name in the window's list.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::GettingStarted => "Getting Started",
            Self::Shortcuts => "Shortcuts",
            Self::Report => "Report a Problem",
            Self::About => "About",
        }
    }
}

/// The open Help window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Help {
    pub page: HelpPage,
    /// Crash reports, newest first, as of opening.
    pub crashes: Vec<PathBuf>,
}

/// Help window events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HelpEvent {
    Open(HelpPage),
    Close,
    /// Opens a link in the browser.
    Link(String),
    /// Shows a crash report in the default text viewer.
    ShowReport(PathBuf),
    /// Opens a new GitHub issue, prefilled with a crash report if given.
    Report(Option<PathBuf>),
}

/// The folder crash reports are kept in, under the config folder.
pub(crate) fn crash_dir(config: &Path) -> PathBuf {
    config.join("crashes")
}

impl App {
    pub(super) fn help_event(&mut self, event: HelpEvent) -> Task<Message> {
        match event {
            HelpEvent::Open(page) => {
                let crashes = self
                    .config
                    .as_deref()
                    .map_or_else(Vec::new, |c| crash::reports(&crash_dir(c)));
                self.help = Some(Help { page, crashes });
            }
            HelpEvent::Close => self.help = None,
            HelpEvent::Link(url) => self.open_external(&url),
            HelpEvent::ShowReport(path) => self.open_external(&path.to_string_lossy()),
            HelpEvent::Report(report) => {
                let text = report.map(|p| std::fs::read_to_string(p).unwrap_or_default());
                self.open_external(&crash::issue_url(text.as_deref()));
            }
        }
        Task::none()
    }

    /// Opens `target` in its default app, noting a failure.
    fn open_external(&mut self, target: &str) {
        if let Err(e) = OPEN(target) {
            self.notifications.push(Notification {
                level: Level::Warning,
                title: if target.starts_with("http") {
                    "Could not open a browser".to_owned()
                } else {
                    "Could not open the file".to_owned()
                },
                body: format!("{e}. Open it yourself: {target}"),
                action: None,
            });
        }
    }

    /// Announces a crash report from the last run, if there is a new one.
    pub(super) fn announce_crash(&mut self) {
        let Some(config) = self.config.as_deref() else {
            return;
        };
        if crash::take_unseen(&crash_dir(config)).is_some() {
            self.notifications.insert(
                0,
                Notification {
                    level: Level::Error,
                    title: "DataWorks quit unexpectedly".to_owned(),
                    body: "A crash report was saved on this computer; nothing was sent. \
                           Reporting it helps fix the problem."
                        .to_owned(),
                    action: Some(("Report…", Command::ReportProblem)),
                },
            );
            self.tools.show(crate::tools::Tool::Notifications);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::fs;

    use super::*;
    use crate::app::tests::app;
    use crate::args::Args;
    use crate::tools::Tool;

    thread_local! {
        static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn record_open(target: &str) -> std::io::Result<()> {
        OPENED.with_borrow_mut(|o| o.push(target.to_owned()));
        if target.contains("unopenable") {
            return Err(std::io::Error::other("no browser"));
        }
        Ok(())
    }

    fn opened() -> Vec<String> {
        OPENED.with_borrow_mut(std::mem::take)
    }

    fn help(a: &mut App, event: HelpEvent) {
        let _task = a.update(Message::Help(event));
    }

    #[test]
    fn opens_pages_from_commands_and_closes() {
        let mut a = app(Args::default());
        for (command, page) in [
            (Command::Help, HelpPage::GettingStarted),
            (Command::About, HelpPage::About),
            (Command::ReportProblem, HelpPage::Report),
        ] {
            let _task = a.update(Message::Command(command));
            assert_eq!(a.help.as_ref().map(|h| h.page), Some(page), "{command:?}");
        }
        help(&mut a, HelpEvent::Close);
        assert_eq!(a.help, None, "closed");
        let _task = a.update(Message::Command(Command::Help));
        let _task = a.update(Message::Command(Command::OpenSettings));
        assert!(
            a.help.is_none() && a.dialog.is_some(),
            "Settings replaces Help"
        );
        let labels: Vec<_> = HelpPage::ALL.iter().map(|p| p.label()).collect();
        assert_eq!(labels.len(), 4, "{labels:?}");
    }

    #[test]
    fn opens_links_and_reports() {
        let mut a = app(Args::default());
        help(&mut a, HelpEvent::Link(REPOSITORY.to_owned()));
        help(&mut a, HelpEvent::Report(None));
        let d = tempfile::tempdir().unwrap();
        let report = d.path().join("crash-1.txt");
        fs::write(
            &report,
            "DataWorks\n\nThread 'main' panicked at a.rs:1:\nboom\n",
        )
        .unwrap();
        help(&mut a, HelpEvent::Report(Some(report.clone())));
        help(&mut a, HelpEvent::ShowReport(report.clone()));
        let o = opened();
        assert_eq!(o[0], REPOSITORY, "the link");
        assert!(o[1].contains("labels=bug"), "a bug: {}", o[1]);
        assert!(
            o[2].contains("title=Crash%3A%20boom"),
            "the crash: {}",
            o[2]
        );
        assert_eq!(o[3], report.to_string_lossy(), "the file");
        assert!(
            a.notifications.iter().all(|n| n.level != Level::Warning),
            "all opened"
        );
        help(&mut a, HelpEvent::Link("unopenable".to_owned()));
        assert_eq!(
            a.notifications.last().unwrap().title,
            "Could not open the file",
            "says so"
        );
    }

    #[test]
    fn announces_a_crash_once_and_lists_reports() {
        let d = tempfile::tempdir().unwrap();
        let crashes = crash_dir(d.path());
        fs::create_dir_all(&crashes).unwrap();
        fs::write(crashes.join("crash-000000000001-000000000.txt"), "boom").unwrap();
        let args = || Args {
            config: Some(d.path().into()),
            ..Args::default()
        };
        let mut a = app(args());
        assert_eq!(
            a.notifications[0].title, "DataWorks quit unexpectedly",
            "announced"
        );
        assert_eq!(
            a.notifications[0].action,
            Some(("Report…", Command::ReportProblem)),
            "with a way to report it"
        );
        assert_eq!(a.tools.right, Some(Tool::Notifications), "shown");
        let _task = a.update(Message::Command(Command::ReportProblem));
        assert_eq!(a.help.unwrap().crashes.len(), 1, "listed");
        let again = app(args());
        assert!(
            again.notifications.iter().all(|n| n.level != Level::Error),
            "only once"
        );
    }
}
