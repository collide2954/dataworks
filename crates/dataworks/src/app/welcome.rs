// SPDX-License-Identifier: Apache-2.0
//! The Welcome screen, shown when no project is open: recent projects, Open
//! and New Project, as in JetBrains IDEs.

use std::fs;
use std::path::{Path, PathBuf};

use iced::Task;
use iced::widget::Id;

use super::{App, Level, Message, blocking};
use crate::args::Args;
use crate::recent::Recent;

/// The Welcome screen's text field (search, path or project name).
pub(crate) const WELCOME_INPUT: Id = Id::new("welcome-input");

/// A form on the Welcome screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Form {
    /// Open the folder at `path`.
    Open { path: String },
    /// Create a project called `name` inside `location`.
    New { name: String, location: String },
    /// Clone the Git repository at `url` into a folder inside `location`.
    Clone { url: String, location: String },
}

/// A field of a [`Form`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormField {
    Path,
    Name,
    Location,
    Url,
}

/// The Welcome screen's state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Welcome {
    /// Filters the recent projects.
    pub query: String,
    pub form: Option<Form>,
    /// Why the last Open or New failed.
    pub error: Option<String>,
    /// What is under way, such as a clone.
    pub busy: Option<String>,
}

/// Welcome screen events.
#[derive(Debug, Clone)]
pub(crate) enum WelcomeEvent {
    Search(String),
    ShowOpen,
    ShowNew,
    ShowClone,
    Edit(FormField, String),
    Submit,
    Dismiss,
    Open(PathBuf),
    Forget(PathBuf),
    Created(Result<PathBuf, String>),
    /// Pick the folder for a field with the system picker.
    Browse(FormField),
    /// The picker closed, with the folder chosen if any.
    Browsed(FormField, Option<PathBuf>),
    /// `recent.toml` was written.
    Saved(Result<(), String>),
}

impl App {
    pub(super) fn welcome_event(&mut self, event: WelcomeEvent) -> Task<Message> {
        if let WelcomeEvent::Saved(result) = event {
            if let Err(e) = result {
                self.log(Level::Warning, format!("Recent projects not saved: {e}"));
            }
            return Task::none();
        }
        // The project widget opens recent projects from a project too.
        if let WelcomeEvent::Open(path) = event {
            return self.open_project(path);
        }
        let Some(w) = &mut self.welcome else {
            return Task::none();
        };
        match event {
            WelcomeEvent::Search(q) => w.query = q,
            WelcomeEvent::ShowOpen | WelcomeEvent::ShowNew | WelcomeEvent::ShowClone => {
                return show_form(w, &event);
            }
            WelcomeEvent::Edit(field, value) => match (&mut w.form, field) {
                (Some(Form::Open { path }), FormField::Path) => *path = value,
                (Some(Form::New { name, .. }), FormField::Name) => *name = value,
                (
                    Some(Form::New { location, .. } | Form::Clone { location, .. }),
                    FormField::Location,
                ) => *location = value,
                (Some(Form::Clone { url, .. }), FormField::Url) => *url = value,
                _ => {}
            },
            WelcomeEvent::Submit => match w.form.clone() {
                Some(Form::Open { path }) => return self.open_project(PathBuf::from(path.trim())),
                Some(Form::New { name, location }) => {
                    let location = PathBuf::from(location.trim());
                    return Task::perform(
                        blocking(move || create_project(&location, &name)),
                        |r| Message::Welcome(WelcomeEvent::Created(r)),
                    );
                }
                Some(Form::Clone { url, location }) => {
                    let location = PathBuf::from(location.trim());
                    w.error = None;
                    w.busy = Some(format!("Cloning {}…", url.trim()));
                    return Task::perform(blocking(move || clone_project(&location, &url)), |r| {
                        Message::Welcome(WelcomeEvent::Created(r))
                    });
                }
                None => {}
            },
            WelcomeEvent::Dismiss => {
                w.form = None;
                w.error = None;
            }
            WelcomeEvent::Open(path) | WelcomeEvent::Created(Ok(path)) => {
                return self.open_project(path);
            }
            WelcomeEvent::Forget(path) => {
                self.recent.forget(&path);
                return self.save_recent();
            }
            WelcomeEvent::Created(Err(e)) => {
                w.busy = None;
                w.error = Some(e);
            }
            WelcomeEvent::Browse(field) => return browse(w, field),
            WelcomeEvent::Browsed(field, folder) => return self.browsed(field, folder),
            WelcomeEvent::Saved(_) => {}
        }
        Task::none()
    }

    /// Takes the folder chosen in the picker for `field`.
    fn browsed(&mut self, field: FormField, folder: Option<PathBuf>) -> Task<Message> {
        let (Some(w), Some(folder)) = (&mut self.welcome, folder) else {
            return Task::none();
        };
        match (&mut w.form, field) {
            // Choosing a folder to open opens it, as in JetBrains IDEs.
            (Some(Form::Open { .. }), FormField::Path) => self.open_project(folder),
            (
                Some(Form::New { location, .. } | Form::Clone { location, .. }),
                FormField::Location,
            ) => {
                *location = folder.display().to_string();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Replaces this window's project with the folder at `root`.
    pub(super) fn open_project(&mut self, root: PathBuf) -> Task<Message> {
        if !root.is_dir() {
            if let Some(w) = &mut self.welcome {
                w.error = Some(format!("{} is not a folder", root.display()));
            }
            return Task::none();
        }
        self.reboot(Some(root))
    }

    /// Closes the project and shows the Welcome screen.
    pub(super) fn close_project(&mut self) -> Task<Message> {
        self.reboot(None)
    }

    /// Starts over on `root` (or the Welcome screen), keeping the window,
    /// config folder and theme.
    fn reboot(&mut self, root: Option<PathBuf>) -> Task<Message> {
        let args = Args {
            workspace: root,
            config: self.config.clone(),
            chrome: Some(self.platform()),
            theme: Some(self.shown_settings().theme.clone()),
            screenshot: self.screenshot.clone(),
            ..Args::default()
        };
        let maximized = self.maximized;
        let (app, task) = Self::boot(args);
        *self = app;
        self.maximized = maximized;
        task
    }

    /// Loads the recent projects and, with a project open, moves it to the
    /// front.
    pub(super) fn remember_project(&mut self, root: Option<&Path>) -> Task<Message> {
        let Some(config) = &self.config else {
            return Task::none();
        };
        self.recent = Recent::load(config);
        match root {
            Some(root) if self.screenshot.is_none() => {
                // One entry per folder, however it was named on the
                // command line.
                let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
                self.recent.touch(&root);
                self.save_recent()
            }
            _ => Task::none(),
        }
    }

    fn save_recent(&self) -> Task<Message> {
        let (Some(dir), recent) = (self.config.clone(), self.recent.clone()) else {
            return Task::none();
        };
        Task::perform(blocking(move || recent.save(&dir)), |r| {
            Message::Welcome(WelcomeEvent::Saved(r))
        })
    }

    /// The recent projects matching the Welcome screen's search.
    pub(crate) fn recent_projects(&self) -> Vec<&Path> {
        let q = self
            .welcome
            .as_ref()
            .map_or_default(|w| w.query.trim().to_lowercase());
        self.recent
            .projects
            .iter()
            .map(PathBuf::as_path)
            .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
            .collect()
    }
}

/// Shows the form `event` asks for, focusing its first field.
fn show_form(w: &mut Welcome, event: &WelcomeEvent) -> Task<Message> {
    w.error = None;
    w.busy = None;
    let home = || home().map_or_default(|h| h.join("DataWorksProjects").display().to_string());
    w.form = Some(match event {
        WelcomeEvent::ShowOpen => Form::Open {
            path: home_dir_text(),
        },
        WelcomeEvent::ShowNew => Form::New {
            name: "untitled".to_owned(),
            location: home(),
        },
        _ => Form::Clone {
            url: String::new(),
            location: home(),
        },
    });
    iced::widget::operation::focus(WELCOME_INPUT)
}

/// The home folder with a trailing separator, for typing a path under it.
fn home_dir_text() -> String {
    home().map_or_default(|h| format!("{}{}", h.display(), std::path::MAIN_SEPARATOR))
}

/// Opens the system folder picker for `field` of the open form.
fn browse(w: &Welcome, field: FormField) -> Task<Message> {
    let (title, typed) = match (&w.form, field) {
        (Some(Form::Open { path }), FormField::Path) => ("Open a folder", path),
        (Some(Form::New { location, .. } | Form::Clone { location, .. }), FormField::Location) => {
            ("Where to create the project", location)
        }
        _ => return Task::none(),
    };
    let start = dataworks_platform::start_folder(typed);
    Task::perform(
        dataworks_platform::pick_folder(title.to_owned(), start),
        move |picked| Message::Welcome(WelcomeEvent::Browsed(field, picked)),
    )
}

/// The user's home folder.
pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Creates a pixi project called `name` in `location` and returns its
/// folder.
pub(crate) fn create_project(location: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':', '"', '<', '>', '|', '?', '*'])
    {
        return Err(format!("\"{name}\" is not a valid project name"));
    }
    if location.as_os_str().is_empty() {
        return Err("choose a location".to_owned());
    }
    let dir = location.join(name);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    fs::create_dir_all(dir.join("data")).map_err(io)?;
    let manifest = format!(
        "[workspace]\n\
         name = {}\n\
         channels = [\"conda-forge\"]\n\
         platforms = [\"linux-64\", \"osx-arm64\", \"win-64\"]\n\
         \n\
         [dependencies]\n\
         python = \"3.13.*\"\n\
         polars = \"*\"\n\
         duckdb = \"*\"\n",
        crate::settings::quoted(name)
    );
    fs::write(dir.join("pixi.toml"), manifest).map_err(io)?;
    fs::write(
        dir.join("README.md"),
        format!("# {name}\n\nPut data files in `data/`.\n"),
    )
    .map_err(io)?;
    Ok(dir)
}

/// The folder a clone of `url` goes in: the repository's name.
pub(crate) fn repository_name(url: &str) -> Option<&str> {
    let name = url
        .trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\', ':'])
        .next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (!name.is_empty() && !name.starts_with('.')).then_some(name)
}

/// Clones the Git repository at `url` into a folder named after it inside
/// `location`, with the system's `git`, and returns that folder.
pub(crate) fn clone_project(location: &Path, url: &str) -> Result<PathBuf, String> {
    let url = url.trim();
    let name = repository_name(url).ok_or_else(|| format!("\"{url}\" is not a repository URL"))?;
    if location.as_os_str().is_empty() {
        return Err("choose a location".to_owned());
    }
    let dir = location.join(name);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    fs::create_dir_all(location).map_err(|e| format!("{}: {e}", location.display()))?;
    let out = std::process::Command::new("git")
        .args(["clone", "--quiet", "--"])
        .arg(url)
        .arg(&dir)
        .stdin(std::process::Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(dir)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("git clone failed");
        Err(line.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::keymap::Command;

    fn welcome(a: &mut App, e: WelcomeEvent) {
        let _task = a.update(Message::Welcome(e));
    }

    #[test]
    fn creates_projects() {
        let d = tempfile::tempdir().unwrap();
        let dir = create_project(d.path(), " Taxi \"2026\" ").unwrap_err();
        assert!(dir.contains("not a valid"), "quotes are refused: {dir}");
        let dir = create_project(d.path(), "taxi").unwrap();
        assert!(dir.join("data").is_dir(), "data folder");
        let manifest = fs::read_to_string(dir.join("pixi.toml")).unwrap();
        assert!(manifest.contains("name = \"taxi\""), "{manifest}");
        let pixi = crate::workspace::PixiManifest::load(&dir).unwrap().unwrap();
        assert_eq!(pixi.name.as_deref(), Some("taxi"), "pixi reads it");
        assert!(
            create_project(d.path(), "taxi")
                .unwrap_err()
                .contains("exists"),
            "twice"
        );
        for bad in ["", ".hidden", "a/b"] {
            assert!(create_project(d.path(), bad).is_err(), "{bad:?}");
        }
        assert!(create_project(Path::new(""), "x").is_err(), "no location");
        let file = d.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(create_project(&file, "x").is_err(), "location is a file");
    }

    #[test]
    fn names_repositories() {
        for (url, name) in [
            ("https://github.com/acme/taxi.git", Some("taxi")),
            ("git@github.com:acme/taxi.git", Some("taxi")),
            ("https://example.com/acme/taxi/ ", Some("taxi")),
            ("C:\\repos\\taxi", Some("taxi")),
            ("git@host:taxi", Some("taxi")),
            ("", None),
            ("https://example.com/.git", None),
        ] {
            assert_eq!(repository_name(url), name, "{url:?}");
        }
    }

    #[test]
    fn clones_repositories() {
        let d = tempfile::tempdir().unwrap();
        let source = d.path().join("taxi.git");
        let init = std::process::Command::new("git")
            .args(["init", "--quiet", "--bare"])
            .arg(&source)
            .status()
            .unwrap();
        assert!(init.success(), "git init");
        let into = d.path().join("projects");
        let url = source.to_string_lossy().into_owned();
        let dir = clone_project(&into, &url).unwrap();
        assert_eq!(dir, into.join("taxi"), "named after the repository");
        assert!(dir.join(".git").is_dir(), "a clone");
        assert!(
            clone_project(&into, &url).unwrap_err().contains("exists"),
            "twice"
        );
        assert!(clone_project(&into, "").is_err(), "no URL");
        assert!(clone_project(Path::new(""), &url).is_err(), "no location");
        let missing = d.path().join("missing.git").to_string_lossy().into_owned();
        assert!(
            !clone_project(&into, &missing).unwrap_err().is_empty(),
            "git's reason"
        );
        let file = d.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(clone_project(&file, &url).is_err(), "location is a file");
    }

    #[test]
    fn clones_from_the_welcome_screen() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args::default());
        welcome(&mut a, WelcomeEvent::ShowClone);
        welcome(
            &mut a,
            WelcomeEvent::Edit(FormField::Url, "https://example.com/x/taxi.git".into()),
        );
        welcome(
            &mut a,
            WelcomeEvent::Edit(FormField::Location, d.path().display().to_string()),
        );
        welcome(
            &mut a,
            WelcomeEvent::Edit(FormField::Name, "ignored".into()),
        );
        assert_eq!(
            a.welcome.as_ref().unwrap().form,
            Some(Form::Clone {
                url: "https://example.com/x/taxi.git".into(),
                location: d.path().display().to_string(),
            }),
            "edited"
        );
        welcome(
            &mut a,
            WelcomeEvent::Browsed(FormField::Location, Some(d.path().join("p"))),
        );
        welcome(&mut a, WelcomeEvent::Browse(FormField::Location));
        welcome(&mut a, WelcomeEvent::Submit);
        assert!(
            a.welcome
                .as_ref()
                .unwrap()
                .busy
                .as_deref()
                .unwrap()
                .starts_with("Cloning"),
            "in progress"
        );
        welcome(
            &mut a,
            WelcomeEvent::Created(Err("no such repository".into())),
        );
        assert!(a.welcome.as_ref().unwrap().busy.is_none(), "done");
    }

    #[test]
    fn opens_and_creates_from_the_welcome_screen() {
        let d = tempfile::tempdir().unwrap();
        let config = d.path().join("cfg");
        let mut a = app(Args {
            config: Some(config.clone()),
            ..Args::default()
        });
        assert!(a.welcome.is_some(), "no project: welcome");
        welcome(&mut a, WelcomeEvent::ShowOpen);
        welcome(
            &mut a,
            WelcomeEvent::Edit(FormField::Name, "ignored".into()),
        );
        welcome(
            &mut a,
            WelcomeEvent::Edit(
                FormField::Path,
                d.path().join("missing").display().to_string(),
            ),
        );
        welcome(&mut a, WelcomeEvent::Submit);
        let w = a.welcome.as_ref().unwrap();
        assert!(w.error.as_ref().unwrap().contains("not a folder"), "{w:?}");
        welcome(&mut a, WelcomeEvent::Dismiss);
        assert!(a.welcome.as_ref().unwrap().form.is_none(), "dismissed");

        welcome(&mut a, WelcomeEvent::ShowNew);
        welcome(&mut a, WelcomeEvent::Edit(FormField::Name, "demo".into()));
        welcome(
            &mut a,
            WelcomeEvent::Edit(FormField::Location, d.path().display().to_string()),
        );
        welcome(&mut a, WelcomeEvent::Submit);
        // Run the creation the returned task would.
        let created = create_project(d.path(), "demo");
        welcome(&mut a, WelcomeEvent::Created(created));
        assert!(a.welcome.is_none(), "project open");
        assert_eq!(
            a.explorer.root.as_deref(),
            Some(d.path().join("demo").as_path()),
            "explorer shows it"
        );
        assert_eq!(
            a.recent.projects.first(),
            Some(&d.path().join("demo")),
            "remembered"
        );
        a.recent.save(&config).unwrap();

        let _task = a.update(Message::Command(Command::CloseProject));
        assert!(a.welcome.is_some(), "closed: welcome again");
        assert_eq!(a.recent_projects().len(), 1, "listed");
        welcome(&mut a, WelcomeEvent::Search("nothing".into()));
        assert!(a.recent_projects().is_empty(), "filtered");
        welcome(&mut a, WelcomeEvent::Search("DEMO".into()));
        assert_eq!(a.recent_projects().len(), 1, "case-insensitive");
        welcome(&mut a, WelcomeEvent::Created(Err("disk full".into())));
        assert_eq!(
            a.welcome.as_ref().unwrap().error.as_deref(),
            Some("disk full"),
            "error"
        );
        welcome(&mut a, WelcomeEvent::Forget(d.path().join("demo")));
        assert!(a.recent.projects.is_empty(), "forgotten");
        welcome(&mut a, WelcomeEvent::Submit);
        welcome(&mut a, WelcomeEvent::Open(d.path().to_path_buf()));
        assert!(a.welcome.is_none(), "opened from the list");
        welcome(&mut a, WelcomeEvent::ShowOpen);
        assert!(a.welcome.is_none(), "events need the welcome screen");
        welcome(&mut a, WelcomeEvent::Saved(Err("read-only".into())));
        assert!(
            a.log.iter().any(|l| l.text.contains("read-only")),
            "save errors are logged"
        );
        welcome(&mut a, WelcomeEvent::Saved(Ok(())));
    }

    #[test]
    fn folders_come_from_the_system_picker() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            config: Some(d.path().join("cfg")),
            ..Args::default()
        });
        welcome(&mut a, WelcomeEvent::Browse(FormField::Path));
        welcome(&mut a, WelcomeEvent::ShowNew);
        welcome(&mut a, WelcomeEvent::Browse(FormField::Path));
        welcome(&mut a, WelcomeEvent::Browse(FormField::Location));
        welcome(
            &mut a,
            WelcomeEvent::Browsed(FormField::Location, Some(d.path().into())),
        );
        let w = a.welcome.as_ref().unwrap();
        assert_eq!(
            w.form,
            Some(Form::New {
                name: "untitled".into(),
                location: d.path().display().to_string()
            }),
            "location chosen"
        );
        welcome(
            &mut a,
            WelcomeEvent::Browsed(FormField::Path, Some(d.path().into())),
        );
        welcome(&mut a, WelcomeEvent::Browsed(FormField::Location, None));
        assert!(a.welcome.is_some(), "cancelled or not this form: nothing");

        welcome(&mut a, WelcomeEvent::ShowOpen);
        welcome(&mut a, WelcomeEvent::Browse(FormField::Path));
        welcome(
            &mut a,
            WelcomeEvent::Browsed(FormField::Path, Some(d.path().into())),
        );
        assert_eq!(
            a.explorer.root.as_deref(),
            Some(d.path()),
            "a chosen folder opens at once"
        );
    }
}
