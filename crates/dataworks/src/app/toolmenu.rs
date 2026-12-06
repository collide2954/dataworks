// SPDX-License-Identifier: Apache-2.0
//! A tool window's Options menu (the ⋮ in its header), as in JetBrains
//! IDEs: what the window can do, then Hide; and the More Actions menu of
//! the main toolbar's run, project and interpreter widgets; and the menu of a table in
//! the Database tool window.

use dataworks_ui::Icon;
use dataworks_ui::menu::{Entry, Item};
use iced::Task;

use super::menu::{MenuEvent, TableRef};
use super::sql::SqlEvent;
use super::{App, ConsoleEvent, Language, Message, RunEvent, RunStatus, TabContent, WelcomeEvent};
use crate::keymap::Command;
use crate::tools::Tool;

/// How many recent projects the project widget lists.
const RECENT_PROJECTS: usize = 10;

/// What a tool window's Options menu does beyond the app's commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolAction {
    /// Closes every folder of the Project tree but the root.
    CollapseAll,
    /// Empties the Console.
    ClearLog,
    /// Dismisses every notification.
    ClearNotifications,
}

impl App {
    /// The Options menu of `tool`.
    pub(super) fn tool_entries(&self, tool: Tool) -> Vec<Entry<Message>> {
        let action =
            |label: &str, a: ToolAction| Item::new(label, Message::Menu(MenuEvent::Tool(a)));
        let mut e: Vec<Entry<Message>> = match tool {
            Tool::Project => {
                let opened = self.active_tab().filter(|t| {
                    !matches!(t.content, TabContent::Console(_))
                        && self
                            .explorer
                            .root
                            .as_ref()
                            .is_some_and(|r| t.path.starts_with(r))
                });
                vec![
                    Item::new(
                        "Select Opened File",
                        Message::Menu(MenuEvent::SelectInProject(
                            opened.map_or_default(|t| t.path.clone()),
                        )),
                    )
                    .enabled(opened.is_some())
                    .into(),
                    action("Collapse All", ToolAction::CollapseAll).into(),
                ]
            }
            Tool::Console => vec![
                action("Clear All", ToolAction::ClearLog)
                    .icon(Icon::Trash)
                    .enabled(!self.log.is_empty())
                    .into(),
            ],
            Tool::Notifications => vec![
                action("Clear All", ToolAction::ClearNotifications)
                    .icon(Icon::Trash)
                    .enabled(!self.notifications.is_empty())
                    .into(),
            ],
            Tool::Python | Tool::R => {
                let lang = if tool == Tool::R {
                    super::Lang::R
                } else {
                    super::Lang::Python
                };
                vec![
                    Item::new("Restart", Message::Console(lang, ConsoleEvent::Restart))
                        .icon(Icon::RotateCcw)
                        .into(),
                    Item::new("Clear", Message::Console(lang, ConsoleEvent::Clear))
                        .icon(Icon::Trash)
                        .enabled(self.consoles.get(lang).is_some())
                        .into(),
                ]
            }
            Tool::Run => vec![
                Item::new("Stop", Message::Command(Command::Stop))
                    .shortcut(self.keymap.shortcut(Command::Stop))
                    .enabled(
                        self.run
                            .as_ref()
                            .is_some_and(|r| r.status == RunStatus::Running),
                    )
                    .into(),
            ],
            _ => Vec::new(),
        };
        e.extend([
            Entry::Separator,
            Item::new("Hide", Message::Command(Command::Tool(tool))).into(),
        ]);
        e
    }

    /// The run widget's More Actions: run or stop the file, lock or
    /// install the environment, the Python Console.
    pub(super) fn run_widget_entries(&self) -> Vec<Entry<Message>> {
        let running = self
            .run
            .as_ref()
            .is_some_and(|r| r.status == RunStatus::Running);
        let file = self.active_tab().filter(
            |t| matches!(&t.content, TabContent::Document(d) if d.language != Language::Plain),
        );
        vec![
            Item::new(
                file.map_or_else(|| "Run".to_owned(), |t| format!("Run '{}'", t.title)),
                Message::Run(RunEvent::Start),
            )
            .icon(Icon::Play)
            .shortcut(self.keymap.shortcut(Command::Run))
            .enabled(file.is_some() && !running)
            .into(),
            Item::new("Stop", Message::Command(Command::Stop))
                .shortcut(self.keymap.shortcut(Command::Stop))
                .enabled(running)
                .into(),
            Entry::Separator,
            self.lock_entry(),
            self.install_entry(),
            Entry::Separator,
            Item::new(
                "Python Console",
                Message::Command(Command::Tool(Tool::Python)),
            )
            .shortcut(self.keymap.shortcut(Command::Tool(Tool::Python)))
            .into(),
        ]
    }

    /// Update Lock File, while no environment job runs.
    fn lock_entry(&self) -> Entry<Message> {
        Item::new(
            "Update Lock File",
            Message::Command(Command::UpdateLockFile),
        )
        .enabled(self.env_idle())
        .into()
    }

    /// Install Environment, while no environment job runs.
    fn install_entry(&self) -> Entry<Message> {
        Item::new(
            "Install Environment",
            Message::Command(Command::InstallEnvironment),
        )
        .icon(Icon::Download)
        .enabled(self.env_idle())
        .into()
    }

    fn env_idle(&self) -> bool {
        self.env_job.is_none() && matches!(self.pixi, Some(Ok(_)))
    }

    /// The interpreter widget, as in JetBrains IDEs: the environment in use,
    /// then managing its packages.
    pub(super) fn interpreter_entries(&self) -> Vec<Entry<Message>> {
        let packages = Command::Tool(Tool::Packages);
        let mut e: Vec<Entry<Message>> = Vec::new();
        if matches!(self.pixi, Some(Ok(_))) {
            e.extend([
                Item::new("pixi: default", Message::Menu(MenuEvent::Close))
                    .icon(Icon::Check)
                    .into(),
                Entry::Separator,
            ]);
        }
        e.extend([
            Item::new("Manage Packages", Message::Command(packages))
                .icon(Icon::Package)
                .shortcut(self.keymap.shortcut(packages))
                .into(),
            self.lock_entry(),
            self.install_entry(),
        ]);
        e
    }

    /// The project widget, as in JetBrains IDEs: the other recent
    /// projects, newest first, then Close Project.
    pub(super) fn project_entries(&self) -> Vec<Entry<Message>> {
        let current = self.explorer.root.as_deref();
        let mut e: Vec<Entry<Message>> = self
            .recent
            .projects
            .iter()
            .filter(|p| Some(p.as_path()) != current)
            .take(RECENT_PROJECTS)
            .map(|p| {
                let name = p
                    .file_name()
                    .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into());
                Item::new(name, Message::Welcome(WelcomeEvent::Open(p.clone()))).into()
            })
            .collect();
        e.extend([
            Entry::Separator,
            Item::new("Close Project", Message::Command(Command::CloseProject)).into(),
        ]);
        e
    }

    /// Show Hidden Tabs: the tabs `ids` that did not fit, by title.
    pub(super) fn hidden_tab_entries(&self, ids: &[super::TabId]) -> Vec<Entry<Message>> {
        ids.iter()
            .filter_map(|id| self.tab(*id))
            .map(|tab| Item::new(&tab.title, Message::Tab(super::TabEvent::Show(tab.id))).into())
            .collect()
    }

    /// A table's menu, as in DataGrip: open its file, query it in a new
    /// console, copy the name SQL knows it by.
    pub(super) fn table_entries(table: &TableRef) -> Vec<Entry<Message>> {
        let name = table.sql_name();
        let mut e: Vec<Entry<Message>> = table
            .file
            .iter()
            .map(|f| Item::new("Open", Message::Open(f.clone())).into())
            .collect();
        e.extend([
            Item::new(
                "New Query Console",
                Message::Sql(SqlEvent::Console(table.name.clone(), name.clone())),
            )
            .icon(Icon::SquareTerminal)
            .into(),
            Entry::Separator,
            Item::new("Copy Name", Message::Menu(MenuEvent::CopyText(name)))
                .icon(Icon::Copy)
                .into(),
        ]);
        e
    }

    pub(super) fn tool_action(&mut self, action: ToolAction) -> Task<Message> {
        match action {
            ToolAction::CollapseAll => self.explorer.collapse_all(),
            ToolAction::ClearLog => self.log.clear(),
            ToolAction::ClearNotifications => self.notifications.clear(),
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::MenuTarget;
    use crate::app::filter::tests::ready;

    fn labels(a: &App) -> Vec<String> {
        a.menu_entries()
            .into_iter()
            .filter_map(|e| match e {
                Entry::Item(i) => Some(i.label),
                Entry::Separator => None,
            })
            .collect()
    }

    fn open(a: &mut App, tool: Tool) {
        let at = iced::Point::new(10.0, 20.0);
        let _task = a.update(Message::Menu(MenuEvent::Pointer(at)));
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::ToolWindow(tool))));
        let m = a.menus.open.as_ref().unwrap();
        assert_eq!((m.at, m.under), (at, None), "where the pointer was");
    }

    #[test]
    fn each_tool_window_has_its_options() {
        let (_d, mut a, id) = ready();
        open(&mut a, Tool::Project);
        assert_eq!(labels(&a), ["Select Opened File", "Collapse All", "Hide"]);
        open(&mut a, Tool::Console);
        assert_eq!(labels(&a), ["Clear All", "Hide"]);
        let _task = a.update(Message::Menu(MenuEvent::Tool(ToolAction::ClearLog)));
        assert_eq!(a.log.len(), 0, "cleared");
        a.log(super::super::Level::Warning, "note".into());
        let _task = a.update(Message::Menu(MenuEvent::Tool(
            ToolAction::ClearNotifications,
        )));
        assert_eq!(a.notifications.len(), 0, "cleared");
        for tool in [Tool::Python, Tool::Run, Tool::Notifications, Tool::Problems] {
            open(&mut a, tool);
            assert_eq!(
                labels(&a).last().map(String::as_str),
                Some("Hide"),
                "{tool:?}"
            );
        }
        let root = a.explorer.root.clone().unwrap();
        let sub = root.join("sub");
        std::fs::create_dir(&sub).unwrap();
        a.explorer = crate::explorer::Explorer::scan(&root);
        assert!(a.explorer.is_expanded(&sub), "top-level folders start open");
        let _task = a.update(Message::Menu(MenuEvent::Tool(ToolAction::CollapseAll)));
        assert!(!a.explorer.is_expanded(&sub), "collapsed");
        assert!(a.explorer.is_expanded(&root), "the root stays open");
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::HiddenTabs(
            vec![id, 999],
        ))));
        assert_eq!(labels(&a), ["t.csv"], "closed tabs are left out");
        a.active = None;
        let _task = a.update(Message::Menu(MenuEvent::Chose(Box::new(Message::Tab(
            super::super::TabEvent::Show(id),
        )))));
        assert_eq!(a.active, Some(id), "picked");
        assert!(a.menus.open.is_none(), "and the menu closes");
        let button =
            iced::Rectangle::new(iced::Point::new(900.0, 4.0), iced::Size::new(30.0, 30.0));
        let _task = a.update(Message::Menu(MenuEvent::Below(button)));
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::RunWidget)));
        let m = a.menus.open.as_ref().unwrap();
        assert_eq!(
            (m.at, m.under),
            (iced::Point::new(900.0, 34.0), Some(button)),
            "under it"
        );
        assert_eq!(
            labels(&a),
            [
                "Run",
                "Stop",
                "Update Lock File",
                "Install Environment",
                "Python Console"
            ]
        );
    }

    #[test]
    fn project_widget_lists_other_projects() {
        let (_d, mut a, _id) = ready();
        let other = tempfile::tempdir().unwrap();
        let here = a.explorer.root.clone().unwrap();
        a.recent.projects = vec![here, other.path().to_path_buf()];
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::ProjectWidget)));
        let name = other.path().file_name().unwrap().to_string_lossy();
        assert_eq!(labels(&a), [&*name, "Close Project"], "not this one");
        let _task = a.update(Message::Welcome(WelcomeEvent::Open(
            other.path().to_path_buf(),
        )));
        assert_eq!(
            a.explorer.root.as_deref(),
            Some(other.path()),
            "opens from a project"
        );
    }

    #[test]
    fn interpreter_widget_menu() {
        let (d, mut a, _id) = ready();
        let open = |a: &mut App| {
            let _task = a.update(Message::Menu(MenuEvent::Open(
                MenuTarget::InterpreterWidget,
            )));
            labels(a)
        };
        assert_eq!(
            open(&mut a),
            ["Manage Packages", "Update Lock File", "Install Environment"],
            "no manifest, no environment"
        );
        std::fs::write(d.path().join("pixi.toml"), "[workspace]\nname = \"w\"\n").unwrap();
        a.pixi = crate::workspace::PixiManifest::load(d.path());
        assert_eq!(open(&mut a)[0], "pixi: default", "the one in use first");
        // The menu's items are commands, so Find Action finds them too.
        for c in [Command::UpdateLockFile, Command::InstallEnvironment] {
            assert!(Command::ALL.contains(&c), "{c:?} listed");
            let _task = a.update(Message::Command(c));
        }
    }

    #[test]
    fn tables_have_a_menu() {
        let (_d, mut a, _id) = ready();
        let file = TableRef {
            database: None,
            name: "trips".into(),
            file: Some("/w/trips.parquet".into()),
        };
        let attached = TableRef {
            database: Some("ware house".into()),
            name: "drivers".into(),
            file: None,
        };
        assert_eq!(file.sql_name(), "trips", "bare where it can be");
        assert_eq!(
            attached.sql_name(),
            "\"ware house\".drivers",
            "quoted where not"
        );
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Table(file))));
        assert_eq!(labels(&a), ["Open", "New Query Console", "Copy Name"]);
        let _task = a.update(Message::Menu(MenuEvent::Open(MenuTarget::Table(attached))));
        assert_eq!(labels(&a), ["New Query Console", "Copy Name"], "no file");
        let _task = a.update(Message::Sql(SqlEvent::Console(
            "drivers".into(),
            "w.drivers".into(),
        )));
        let tab = a.active_tab().unwrap();
        assert_eq!(tab.title, "drivers", "named after the table");
        let TabContent::Console(c) = &tab.content else {
            panic!("a console");
        };
        assert_eq!(
            c.editor.text(),
            "SELECT *\nFROM w.drivers\nLIMIT 100;\n",
            "querying it"
        );
    }
}
