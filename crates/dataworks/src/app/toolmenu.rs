// SPDX-License-Identifier: Apache-2.0
//! A tool window's Options menu (the ⋮ in its header), as in JetBrains
//! IDEs: what the window can do, then Hide; and the More Actions menu of
//! the main toolbar's run widget.

use dataworks_ui::Icon;
use dataworks_ui::menu::{Entry, Item};
use iced::Task;

use super::menu::MenuEvent;
use super::{App, EnvEvent, Language, Message, PythonEvent, RunEvent, RunStatus, TabContent};
use crate::keymap::Command;
use crate::tools::Tool;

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
            Tool::Python => vec![
                Item::new("Restart", Message::Python(PythonEvent::Restart))
                    .icon(Icon::RotateCcw)
                    .into(),
                Item::new("Clear", Message::Python(PythonEvent::Clear))
                    .icon(Icon::Trash)
                    .enabled(self.python.is_some())
                    .into(),
            ],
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
        let idle = self.env_job.is_none() && matches!(self.pixi, Some(Ok(_)));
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
            Item::new("Update Lock File", Message::Env(EnvEvent::Lock))
                .enabled(idle)
                .into(),
            Item::new("Install Environment", Message::Env(EnvEvent::Install))
                .icon(Icon::Download)
                .enabled(idle)
                .into(),
            Entry::Separator,
            Item::new(
                "Python Console",
                Message::Command(Command::Tool(Tool::Python)),
            )
            .shortcut(self.keymap.shortcut(Command::Tool(Tool::Python)))
            .into(),
        ]
    }

    /// Show Hidden Tabs: the tabs `ids` that did not fit, by title.
    pub(super) fn hidden_tab_entries(&self, ids: &[super::TabId]) -> Vec<Entry<Message>> {
        ids.iter()
            .filter_map(|id| self.tab(*id))
            .map(|tab| Item::new(&tab.title, Message::Tab(super::TabEvent::Show(tab.id))).into())
            .collect()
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
}
