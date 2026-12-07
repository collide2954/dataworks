// SPDX-License-Identifier: Apache-2.0
//! Right-click menus: what each one holds, the keys that move through it,
//! and the actions only a menu offers (copying paths, closing other tabs,
//! filtering by a cell's value, making, renaming and deleting files).
//!
//! Every item that has a command elsewhere sends that command, so a menu
//! shows the same shortcut the keymap uses and does exactly what the key
//! does.

use std::path::{Path, PathBuf};

use dataworks_data::ColumnKind;
use dataworks_platform::Platform;
use dataworks_sql::names::{identifier, quote_identifier};
use dataworks_ui::Icon;
use dataworks_ui::grid::SortOrder;
use dataworks_ui::menu::{self, Entry, Item};
use iced::{Point, Task};

use super::ColumnsEvent;
use super::{App, FilterEvent, Level, Message, SqlEvent, TabContent, TabId};
use crate::keymap::{Command, TreeKey};

/// The id of the name field of the prompt.
pub(crate) const PROMPT_INPUT: &str = "prompt-input";

/// The menu state of the window.
#[derive(Debug, Clone, Default)]
pub(crate) struct Menus {
    /// The open menu.
    pub open: Option<Menu>,
    /// Where the last right press landed: where a menu opens.
    pub pointer: Point,
    /// The button the next menu opens under, if a button opens it.
    pub button: Option<iced::Rectangle>,
    /// A menu item's question: a name, or whether to delete.
    pub prompt: Option<Asking>,
    /// `--menu`: the menu to open once the first file opens.
    asked: Option<String>,
}

impl Menus {
    /// No menu open; `asked` opens once the first file does.
    pub(crate) fn asked(asked: Option<String>) -> Self {
        Self {
            asked,
            ..Self::default()
        }
    }
}

/// What a menu is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// A file or folder of the Project tree.
    Tree(PathBuf),
    /// A tab of the editor.
    Tab(TabId),
    /// The text of a document or console.
    Editor(TabId),
    /// A grid's column header.
    Header(TabId, usize),
    /// A grid's cell: row and column.
    Cell(TabId, u64, usize),
    /// A plot in the Python Console.
    Plot(iced::advanced::image::Id),
    /// A tool window's Options button.
    ToolWindow(crate::tools::Tool),
    /// The run widget's More Actions button.
    RunWidget,
    /// The tab bar's Show Hidden Tabs button: the tabs that did not fit.
    HiddenTabs(Vec<TabId>),
    /// A table of the Database tool window.
    Table(TableRef),
    /// The main toolbar's project widget.
    ProjectWidget,
    /// The main toolbar's interpreter widget.
    InterpreterWidget,
}

/// A table of the Database tool window: the database it is in when that
/// is an attached file, its name, and the workspace file it reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableRef {
    pub database: Option<String>,
    pub name: String,
    pub file: Option<PathBuf>,
}

impl TableRef {
    /// The name SQL reaches it by: `database.table` for an attached file,
    /// quoted only where a bare name would not parse.
    pub(crate) fn sql_name(&self) -> String {
        let part = |s: &str| {
            if identifier(s) == s {
                s.to_owned()
            } else {
                quote_identifier(s)
            }
        };
        match &self.database {
            Some(db) => format!("{}.{}", part(db), part(&self.name)),
            None => part(&self.name),
        }
    }
}

/// An open menu.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Menu {
    pub target: Target,
    /// Where it was asked for, in window coordinates.
    pub at: Point,
    /// The button it opens under, if a button opened it.
    pub under: Option<iced::Rectangle>,
    /// The entry the arrow keys rest on.
    pub selected: Option<usize>,
}

/// Opening, working and choosing from menus.
#[derive(Debug, Clone)]
pub(crate) enum MenuEvent {
    /// A right press landed here: where the next menu opens.
    Pointer(Point),
    /// A button that opens a menu was pressed: the menu goes under it.
    Below(iced::Rectangle),
    Open(Target),
    Close,
    CopyText(String),
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    Reveal(PathBuf),
    SelectInProject(PathBuf),
    CloseOthers(TabId),
    CloseAll,
    CloseRight(TabId),
    Cut(TabId),
    Copy(TabId),
    Paste(TabId),
    Pasted(TabId, Option<String>),
    /// Sorts a grid by a column, or stops sorting.
    Sort(TabId, usize, Option<SortOrder>),
    /// Keeps the rows whose column equals the cell's value, or (`true`)
    /// leaves them out.
    FilterBy(TabId, u64, usize, bool),
    CopyRow(TabId, u64),
    Ask(Prompt),
    /// An item of a tool window's Options menu.
    Tool(super::toolmenu::ToolAction),
    /// An item that does something other than a menu action was chosen:
    /// the menu closes, then the item does its work.
    Chose(Box<Message>),
}

/// A question a menu item asks before acting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Prompt {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
    /// Move a file or folder into another folder.
    Move(PathBuf, PathBuf),
}

/// An open prompt: the question, the name typed and what went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asking {
    pub prompt: Prompt,
    pub text: String,
    pub error: Option<String>,
}

/// Working the prompt.
#[derive(Debug, Clone)]
pub(crate) enum PromptEvent {
    Input(String),
    Submit,
    Cancel,
}

impl Prompt {
    /// The prompt's title.
    pub(crate) fn title(&self) -> String {
        match self {
            Self::NewFile(_) => "New File".to_owned(),
            Self::NewFolder(_) => "New Folder".to_owned(),
            Self::Rename(p) => format!("Rename {}", file_name(p)),
            Self::Delete(p) => format!("Delete {}?", file_name(p)),
            Self::Move(from, to) => format!("Move {} to {}?", file_name(from), file_name(to)),
        }
    }

    /// What a yes-or-no prompt says beneath its title.
    pub(crate) const fn detail(&self) -> &'static str {
        match self {
            Self::Move(..) => "Open tabs on it follow it.",
            _ => "This cannot be undone.",
        }
    }

    /// The yes button's name, and whether it destroys.
    pub(crate) const fn yes(&self) -> (&'static str, bool) {
        match self {
            Self::Move(..) => ("Move", false),
            Self::Delete(_) => ("Delete", true),
            _ => ("OK", false),
        }
    }

    /// Whether it asks for a name, rather than a yes.
    pub(crate) const fn wants_name(&self) -> bool {
        !matches!(self, Self::Delete(_) | Self::Move(..))
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// What the file manager is called here.
const fn file_manager(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => "Reveal in Finder",
        Platform::Windows => "Show in Explorer",
        Platform::Linux => "Open in File Manager",
    }
}

impl App {
    /// The entries of the open menu.
    pub(crate) fn menu_entries(&self) -> Vec<Entry<Message>> {
        let Some(m) = &self.menus.open else {
            return Vec::new();
        };
        let entries = match &m.target {
            Target::Tree(path) => self.tree_entries(path),
            Target::Tab(id) => self.tab_entries(*id),
            Target::Editor(id) => self.editor_entries(*id),
            Target::Header(id, col) => self.header_entries(*id, *col),
            Target::Cell(id, row, col) => self.cell_entries(*id, *row, *col),
            Target::Plot(id) => self.plot_entries(*id),
            Target::ToolWindow(tool) => self.tool_entries(*tool),
            Target::RunWidget => self.run_widget_entries(),
            Target::HiddenTabs(ids) => self.hidden_tab_entries(ids),
            Target::Table(table) => Self::table_entries(table),
            Target::ProjectWidget => self.project_entries(),
            Target::InterpreterWidget => self.interpreter_entries(),
        };
        menu::tidy(entries)
    }

    fn command_item(&self, label: &str, icon: Option<Icon>, command: Command) -> Item<Message> {
        let item =
            Item::new(label, Message::Command(command)).shortcut(self.keymap.shortcut(command));
        match icon {
            Some(i) => item.icon(i),
            None => item,
        }
    }

    fn menu_item(label: &str, event: MenuEvent) -> Item<Message> {
        Item::new(label, Message::Menu(event))
    }

    fn tree_entries(&self, path: &Path) -> Vec<Entry<Message>> {
        let is_dir = path.is_dir();
        let is_root = self.explorer.root.as_deref() == Some(path);
        let os = self.platform();
        let folder = if is_dir {
            path.to_path_buf()
        } else {
            path.parent()
                .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
        };
        let ask = |p: Prompt| Message::Menu(MenuEvent::Ask(p));
        let mut e: Vec<Entry<Message>> = vec![
            Item::new("New File…", ask(Prompt::NewFile(folder.clone())))
                .icon(Icon::FilePlus)
                .into(),
            Item::new("New Folder…", ask(Prompt::NewFolder(folder)))
                .icon(Icon::FolderPlus)
                .into(),
            Entry::Separator,
        ];
        if !is_dir {
            e.push(Self::menu_item("Open", MenuEvent::SelectInProject(path.into())).into());
        }
        e.extend([
            Self::menu_item("Copy Path", MenuEvent::CopyPath(path.into()))
                .icon(Icon::Copy)
                .shortcut(Some(TreeKey::CopyPath.label(os)))
                .into(),
            Self::menu_item(
                "Copy Relative Path",
                MenuEvent::CopyRelativePath(path.into()),
            )
            .shortcut(Some(TreeKey::CopyRelativePath.label(os)))
            .enabled(!is_root)
            .into(),
            Entry::Separator,
            Self::menu_item(
                file_manager(self.platform()),
                MenuEvent::Reveal(path.into()),
            )
            .icon(Icon::FolderOpen)
            .into(),
            Entry::Separator,
            Item::new("Rename…", ask(Prompt::Rename(path.into())))
                .shortcut(Some(TreeKey::Rename.label(os)))
                .enabled(!is_root)
                .into(),
            Item::new("Delete…", ask(Prompt::Delete(path.into())))
                .shortcut(Some(TreeKey::Delete.label(os)))
                .icon(Icon::Trash)
                .danger()
                .enabled(!is_root)
                .into(),
        ]);
        e
    }

    fn plot_entries(&self, id: iced::advanced::image::Id) -> Vec<Entry<Message>> {
        vec![
            Item::new("Save Image As…", Message::Plot(super::PlotEvent::Save(id)))
                .icon(Icon::Download)
                .enabled(self.plot(id).is_some())
                .into(),
            Entry::Separator,
            Item::new(
                "Clear Console",
                Message::Console(
                    self.plot_lang(id).unwrap_or(super::Lang::Python),
                    super::ConsoleEvent::Clear,
                ),
            )
            .icon(Icon::Trash)
            .into(),
        ]
    }

    fn tab_entries(&self, id: TabId) -> Vec<Entry<Message>> {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return Vec::new();
        };
        let tab = &self.tabs[i];
        let close = Item::new("Close", Message::CloseTab(id))
            .shortcut(self.keymap.shortcut(Command::CloseTab));
        let unpinned = |t: &&super::Tab| !t.pinned && t.id != id;
        let mut e: Vec<Entry<Message>> = vec![
            close.into(),
            Self::menu_item("Close Other Tabs", MenuEvent::CloseOthers(id))
                .enabled(self.tabs.iter().any(|t| unpinned(&t)))
                .into(),
            Self::menu_item("Close Tabs to the Right", MenuEvent::CloseRight(id))
                .enabled(self.tabs.iter().skip(i + 1).any(|t| unpinned(&t)))
                .into(),
            Self::menu_item("Close All Tabs", MenuEvent::CloseAll).into(),
        ];
        if self.tabs.iter().any(|t| t.pinned) {
            e.push(
                Item::new(
                    "Close All but Pinned",
                    Message::Tab(super::TabEvent::CloseUnpinned),
                )
                .into(),
            );
        }
        let pin = if tab.pinned {
            Item::new("Unpin Tab", Message::Tab(super::TabEvent::Unpin(id))).icon(Icon::PinOff)
        } else {
            Item::new("Pin Tab", Message::Tab(super::TabEvent::Pin(id))).icon(Icon::Pin)
        };
        e.extend([Entry::Separator, pin.into(), Entry::Separator]);
        e.extend(self.split_entries(tab));
        e.push(Entry::Separator);
        let on_disk = tab.path.is_file();
        e.extend([
            Self::menu_item("Copy Path", MenuEvent::CopyPath(tab.path.clone()))
                .icon(Icon::Copy)
                .enabled(on_disk)
                .into(),
            Self::menu_item(
                "Select in Project",
                MenuEvent::SelectInProject(tab.path.clone()),
            )
            .enabled(
                on_disk
                    && self
                        .explorer
                        .root
                        .as_ref()
                        .is_some_and(|r| tab.path.starts_with(r)),
            )
            .into(),
        ]);
        if matches!(&tab.content, TabContent::Document(d) if super::Lang::of(d.language).is_some())
        {
            e.push(Entry::Separator);
            e.push(
                Item::new(
                    format!("Run '{}'", tab.title),
                    Message::Command(Command::Run),
                )
                .icon(Icon::Play)
                .shortcut(self.keymap.shortcut(Command::Run))
                .into(),
            );
        }
        e
    }

    /// Split and Move Right and Down; with the editor split, Move to
    /// Opposite Group and Unsplit All.
    fn split_entries(&self, tab: &super::Tab) -> Vec<Entry<Message>> {
        use super::{SplitAxis, TabEvent};
        let to = |axis| Message::Tab(TabEvent::ToGroup(tab.id, axis));
        let alone = self.tabs.iter().filter(|t| t.group == tab.group).count() < 2;
        let split = self.editors.split.is_some();
        let mut e: Vec<Entry<Message>> = vec![
            Item::new("Split and Move Right", to(Some(SplitAxis::Right)))
                .icon(Icon::Columns)
                .enabled(split || !alone)
                .into(),
            Item::new("Split and Move Down", to(Some(SplitAxis::Down)))
                .icon(Icon::Rows)
                .enabled(split || !alone)
                .into(),
        ];
        if split {
            e.push(
                Item::new("Move to Opposite Group", to(None))
                    .icon(Icon::ArrowLeftRight)
                    .into(),
            );
            e.push(Item::new("Unsplit All", Message::Command(Command::Unsplit)).into());
        }
        e
    }

    fn editor_entries(&self, id: TabId) -> Vec<Entry<Message>> {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        let (editor, sql) = match &tab.content {
            TabContent::Document(d) => (&d.editor, false),
            TabContent::Console(c) => (&c.editor, true),
            _ => return Vec::new(),
        };
        let selected = editor
            .selections()
            .all()
            .iter()
            .any(|s| !s.range().is_empty());
        let mut e: Vec<Entry<Message>> = vec![
            Self::menu_item("Cut", MenuEvent::Cut(id))
                .icon(Icon::Scissors)
                .shortcut(Some(self.platform_key("X")))
                .enabled(selected)
                .into(),
            Self::menu_item("Copy", MenuEvent::Copy(id))
                .icon(Icon::Copy)
                .shortcut(Some(self.platform_key("C")))
                .enabled(selected)
                .into(),
            Self::menu_item("Paste", MenuEvent::Paste(id))
                .icon(Icon::ClipboardPaste)
                .shortcut(Some(self.platform_key("V")))
                .into(),
            Entry::Separator,
        ];
        e.extend(self.run_entries(tab, selected));
        e.extend([
            self.command_item("Comment with Line Comment", None, Command::CommentLine)
                .into(),
            self.command_item("Reformat Code", None, Command::ReformatCode)
                .into(),
            Entry::Separator,
            self.command_item("Find…", Some(Icon::Search), Command::Find)
                .into(),
            self.command_item("Go to Line…", None, Command::GoToLine)
                .into(),
        ]);
        if !sql {
            e.push(Entry::Separator);
            e.push(Self::menu_item("Copy Path", MenuEvent::CopyPath(tab.path.clone())).into());
        }
        e
    }

    /// The run items of the editor menu: cells, the selection and the file
    /// for Python and R, the statement for SQL consoles.
    fn run_entries(&self, tab: &super::Tab, selected: bool) -> Vec<Entry<Message>> {
        let id = tab.id;
        let (python, sql) = match &tab.content {
            TabContent::Document(d) => (super::Lang::of(d.language).is_some(), false),
            TabContent::Console(_) => (false, true),
            _ => (false, false),
        };
        let mut e: Vec<Entry<Message>> = Vec::new();
        if python {
            let has_cells = matches!(&tab.content, TabContent::Document(d) if !d.cells.is_empty());
            if has_cells {
                e.push(
                    self.command_item("Run Cell", Some(Icon::Play), Command::RunCell)
                        .into(),
                );
                e.push(
                    self.command_item("Run Cell and Advance", None, Command::RunCellAndAdvance)
                        .into(),
                );
            }
            e.push(
                self.command_item("Run Selection in Console", None, Command::RunSelection)
                    .into(),
            );
            e.push(
                Item::new(
                    format!("Run '{}'", tab.title),
                    Message::Command(Command::Run),
                )
                .icon(if has_cells {
                    Icon::SquareCode
                } else {
                    Icon::Play
                })
                .shortcut(self.keymap.shortcut(Command::Run))
                .into(),
            );
            e.push(Entry::Separator);
        }
        if sql {
            e.push(
                Item::new(
                    if selected {
                        "Run Selection"
                    } else {
                        "Run Statement"
                    },
                    Message::Sql(SqlEvent::Run(id)),
                )
                .icon(Icon::Play)
                .shortcut(Some(self.platform_key("Enter")))
                .into(),
            );
            e.push(Entry::Separator);
        }
        e
    }

    /// `letter` with the platform's command key: `Ctrl+C`, or `⌘C`.
    fn platform_key(&self, letter: &str) -> String {
        if self.platform() == Platform::MacOs {
            let key = if letter == "Enter" { "⏎" } else { letter };
            format!("⌘{key}")
        } else {
            format!("Ctrl+{letter}")
        }
    }

    fn header_entries(&self, id: TabId, col: usize) -> Vec<Entry<Message>> {
        let Some(table) = self.table(id) else {
            return Vec::new();
        };
        let Some(name) = table.dataset.columns().get(col).map(|c| c.name.clone()) else {
            return Vec::new();
        };
        let can_filter = table.filter.is_available();
        let sorted = table.filter.sort.filter(|(c, _)| *c == col).map(|(_, o)| o);
        let sort = |label: &str, order: Option<SortOrder>, icon: Icon| -> Entry<Message> {
            Self::menu_item(label, MenuEvent::Sort(id, col, order))
                .icon(icon)
                .enabled(can_filter && sorted != order)
                .into()
        };
        vec![
            sort("Sort Ascending", Some(SortOrder::Ascending), Icon::ArrowUp),
            sort(
                "Sort Descending",
                Some(SortOrder::Descending),
                Icon::ArrowDown,
            ),
            Self::menu_item("Clear Sort", MenuEvent::Sort(id, col, None))
                .enabled(can_filter && sorted.is_some())
                .into(),
            Entry::Separator,
            Item::new("Profile Column", Message::SelectColumn(id, col))
                .icon(Icon::ChartColumn)
                .into(),
            Self::menu_item("Copy Column Name", MenuEvent::CopyText(name))
                .icon(Icon::Copy)
                .into(),
            Entry::Separator,
            Item::new("Hide Column", Message::Columns(id, ColumnsEvent::Hide(col)))
                .enabled(table.order.len() > 1)
                .into(),
            Item::new(
                "Show All Columns",
                Message::Columns(id, ColumnsEvent::ShowAll),
            )
            .enabled(super::columns::hidden(table) > 0)
            .into(),
            if super::columns::place(table, col).is_some_and(|at| at < table.frozen) {
                Item::new(
                    "Unfreeze Columns",
                    Message::Columns(id, ColumnsEvent::Unfreeze),
                )
            } else {
                Item::new(
                    "Freeze Up to This Column",
                    Message::Columns(id, ColumnsEvent::Freeze(col)),
                )
            }
            .into(),
        ]
    }

    fn cell_entries(&self, id: TabId, row: u64, col: usize) -> Vec<Entry<Message>> {
        let Some(table) = self.table(id) else {
            return Vec::new();
        };
        let cells = table.page.row(row);
        let value = cells.and_then(|r| r.get(col)).cloned().flatten();
        let loaded = cells.is_some();
        let can_filter = table.filter.is_available() && loaded;
        let shown = value.as_deref().map_or_else(|| "null".to_owned(), short);
        vec![
            Self::menu_item(
                "Copy Value",
                MenuEvent::CopyText(value.as_deref().unwrap_or("").to_owned()),
            )
            .icon(Icon::Copy)
            .shortcut(Some(self.platform_key("C")))
            .enabled(loaded)
            .into(),
            Self::menu_item("Copy Row as CSV", MenuEvent::CopyRow(id, row))
                .enabled(loaded)
                .into(),
            Entry::Separator,
            Self::menu_item(
                &format!("Filter by {shown}"),
                MenuEvent::FilterBy(id, row, col, false),
            )
            .icon(Icon::Filter)
            .enabled(can_filter)
            .into(),
            Self::menu_item(
                &format!("Exclude {shown}"),
                MenuEvent::FilterBy(id, row, col, true),
            )
            .enabled(can_filter)
            .into(),
            Entry::Separator,
            Item::new("Profile Column", Message::SelectColumn(id, col))
                .icon(Icon::ChartColumn)
                .into(),
        ]
    }

    /// Handles a menu event; choosing an item closes the menu.
    pub(super) fn menu_event(&mut self, event: MenuEvent) -> Task<Message> {
        match event {
            MenuEvent::Pointer(at) => {
                self.menus.pointer = at;
                self.menus.button = None;
                // A right press anywhere else closes the open menu; a press
                // that opens one comes next.
                self.menus.open = None;
                Task::none()
            }
            MenuEvent::Below(button) => {
                self.menus.pointer = Point::new(button.x, button.y + button.height);
                self.menus.button = Some(button);
                self.menus.open = None;
                Task::none()
            }
            MenuEvent::Open(target) => self.open_menu(target),
            MenuEvent::Close => {
                self.menus.open = None;
                Task::none()
            }
            event => {
                self.menus.open = None;
                self.menu_action(event)
            }
        }
    }

    /// Opens the menu `--menu` asked for on tab `id`, where a right click
    /// would have opened it in the default layout.
    pub(super) fn open_asked_menu(&mut self, id: TabId) -> Task<Message> {
        let Some(asked) = self.menus.asked.take() else {
            return Task::none();
        };
        let path = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.path.clone());
        if let Some(task) = self.open_asked_navigator(&asked) {
            return task;
        }
        let (target, at) = match (asked.as_str(), path) {
            ("tree", Some(p)) => (Target::Tree(p), Point::new(150.0, 172.0)),
            ("tab", _) => (Target::Tab(id), Point::new(390.0, 60.0)),
            ("editor", _) => (Target::Editor(id), Point::new(560.0, 240.0)),
            ("header", _) => (Target::Header(id, 1), Point::new(470.0, 128.0)),
            ("cell", _) => (Target::Cell(id, 2, 1), Point::new(470.0, 200.0)),
            ("project", _) => (Target::ProjectWidget, Point::new(46.0, 34.0)),
            ("interpreter", _) => (Target::InterpreterWidget, Point::new(1076.0, 34.0)),
            _ => return Task::none(),
        };
        self.menus.pointer = at;
        self.open_menu(target)
    }

    fn open_menu(&mut self, target: Target) -> Task<Message> {
        match &target {
            Target::Editor(id) | Target::Tab(id) => {
                if matches!(target, Target::Editor(_)) {
                    self.active = Some(*id);
                }
            }
            Target::Header(id, col) | Target::Cell(id, _, col) => {
                let (id, col) = (*id, *col);
                self.menus.open = None;
                let task = self.update(match target {
                    Target::Cell(_, row, _) => Message::SelectCell(id, row, col),
                    _ => Message::SelectColumn(id, col),
                });
                self.menus.open = Some(Menu {
                    target,
                    at: self.menus.pointer,
                    under: self.menus.button.take(),
                    selected: None,
                });
                return task;
            }
            Target::Tree(_)
            | Target::Table(_)
            | Target::ProjectWidget
            | Target::InterpreterWidget
            | Target::Plot(_)
            | Target::ToolWindow(_)
            | Target::RunWidget
            | Target::HiddenTabs(_) => {}
        }
        self.menus.open = Some(Menu {
            target,
            at: self.menus.pointer,
            under: self.menus.button.take(),
            selected: None,
        });
        Task::none()
    }

    fn menu_action(&mut self, event: MenuEvent) -> Task<Message> {
        match event {
            MenuEvent::CopyText(text) => iced::clipboard::write(text),
            MenuEvent::CopyPath(path) => iced::clipboard::write(path.display().to_string()),
            MenuEvent::CopyRelativePath(path) => {
                iced::clipboard::write(self.explorer.relative(&path))
            }
            MenuEvent::Reveal(path) => {
                reveal(&path, self.platform());
                Task::none()
            }
            MenuEvent::SelectInProject(path) => self.select_in_project(path),
            MenuEvent::Tool(action) => self.tool_action(action),
            MenuEvent::Chose(message) => self.update(*message),
            MenuEvent::CloseOthers(id) => self.close_where(|_, t| t.id != id && !t.pinned),
            MenuEvent::CloseAll => self.close_where(|_, _| true),
            MenuEvent::CloseRight(id) => {
                let at = self
                    .tabs
                    .iter()
                    .position(|t| t.id == id)
                    .unwrap_or(usize::MAX);
                self.close_where(|i, t| i > at && !t.pinned)
            }
            MenuEvent::Cut(id) => {
                let text = self.selected_text(id);
                let edit = self.editor_action(id, dataworks_editor::Action::Insert(String::new()));
                Task::batch([iced::clipboard::write(text), edit])
            }
            MenuEvent::Copy(id) => iced::clipboard::write(self.selected_text(id)),
            MenuEvent::Paste(id) => {
                iced::clipboard::read().map(move |text| Message::Menu(MenuEvent::Pasted(id, text)))
            }
            MenuEvent::Pasted(id, text) => match text {
                Some(text) => self.editor_action(id, dataworks_editor::Action::Paste(text)),
                None => Task::none(),
            },
            MenuEvent::Sort(id, col, order) => self.sort_by(id, col, order),
            MenuEvent::FilterBy(id, row, col, exclude) => self.filter_by(id, row, col, exclude),
            MenuEvent::CopyRow(id, row) => {
                let Some(cells) = self.table(id).and_then(|t| t.page.row(row)) else {
                    return Task::none();
                };
                let line: Vec<String> = cells.iter().map(|c| csv_field(c.as_deref())).collect();
                iced::clipboard::write(line.join(","))
            }
            MenuEvent::Ask(prompt) => self.ask(prompt),
            MenuEvent::Pointer(_) | MenuEvent::Below(_) | MenuEvent::Open(_) | MenuEvent::Close => {
                Task::none()
            }
        }
    }

    /// Closes the tabs `close` picks out, by index and tab.
    fn close_where(&mut self, close: impl Fn(usize, &super::Tab) -> bool) -> Task<Message> {
        let ids: Vec<TabId> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| close(*i, t))
            .map(|(_, t)| t.id)
            .collect();
        for id in ids {
            self.close_tab(id);
        }
        Task::none()
    }

    /// Shows `path` in the Project tree, opening its folders, and opens it.
    fn select_in_project(&mut self, path: PathBuf) -> Task<Message> {
        let Some(root) = self.explorer.root.clone() else {
            return Task::none();
        };
        let mut dir = path.parent();
        while let Some(d) = dir {
            if !d.starts_with(&root) {
                break;
            }
            if !self.explorer.is_expanded(d) {
                self.explorer.toggle(d);
            }
            dir = d.parent();
        }
        self.tools.show(crate::tools::Tool::Project);
        if path.is_file() {
            self.update(Message::Open(path))
        } else {
            Task::none()
        }
    }

    fn selected_text(&self, id: TabId) -> String {
        match self.tabs.iter().find(|t| t.id == id).map(|t| &t.content) {
            Some(TabContent::Document(d)) => d.editor.selected_text(),
            Some(TabContent::Console(c)) => c.editor.selected_text(),
            _ => String::new(),
        }
    }

    /// Applies `action` to the editor of tab `id`, as typing would.
    fn editor_action(&mut self, id: TabId, action: dataworks_editor::Action) -> Task<Message> {
        match self.tabs.iter().find(|t| t.id == id).map(|t| &t.content) {
            Some(TabContent::Document(_)) => self.update(Message::Edit(id, action)),
            Some(TabContent::Console(_)) => self.update(Message::Sql(SqlEvent::Edit(id, action))),
            _ => Task::none(),
        }
    }

    fn sort_by(&mut self, id: TabId, col: usize, order: Option<SortOrder>) -> Task<Message> {
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        let Some(name) = t
            .dataset
            .columns()
            .get(col)
            .map(|c| quote_identifier(&c.name))
        else {
            return Task::none();
        };
        t.filter.sort = order.map(|o| (col, o));
        t.filter.order = match order {
            Some(SortOrder::Ascending) => name,
            Some(SortOrder::Descending) => format!("{name} DESC"),
            None => String::new(),
        };
        self.update(Message::Filter(FilterEvent::Apply(id)))
    }

    /// Adds `column = value` (or `<>`) for a cell to the table's WHERE
    /// clause, and applies it.
    fn filter_by(&mut self, id: TabId, row: u64, col: usize, exclude: bool) -> Task<Message> {
        let Some(t) = self.table_mut(id) else {
            return Task::none();
        };
        let Some(column) = t.dataset.columns().get(col).cloned() else {
            return Task::none();
        };
        let Some(cells) = t.page.row(row) else {
            return Task::none();
        };
        let value = cells.get(col).cloned().flatten();
        let clause = condition(&column.name, column.kind, value.as_deref(), exclude);
        let old = t.filter.condition.trim();
        t.filter.condition = if old.is_empty() {
            clause
        } else {
            format!("({old}) AND {clause}")
        };
        self.update(Message::Filter(FilterEvent::Apply(id)))
    }

    fn ask(&mut self, prompt: Prompt) -> Task<Message> {
        let text = match &prompt {
            Prompt::Rename(p) => file_name(p),
            _ => String::new(),
        };
        let wants_name = prompt.wants_name();
        self.menus.prompt = Some(Asking {
            prompt,
            text,
            error: None,
        });
        if wants_name {
            let id = iced::widget::Id::new(PROMPT_INPUT);
            Task::batch([
                iced::widget::operation::focus(id.clone()),
                iced::widget::operation::select_all(id),
            ])
        } else {
            Task::none()
        }
    }

    pub(super) fn prompt_event(&mut self, event: PromptEvent) -> Task<Message> {
        match event {
            PromptEvent::Input(text) => {
                if let Some(a) = self.menus.prompt.as_mut() {
                    a.text = text;
                    a.error = None;
                }
                Task::none()
            }
            PromptEvent::Cancel => {
                self.menus.prompt = None;
                Task::none()
            }
            PromptEvent::Submit => {
                let Some(a) = self.menus.prompt.clone() else {
                    return Task::none();
                };
                match self.carry_out(&a) {
                    Ok(task) => {
                        self.menus.prompt = None;
                        task
                    }
                    Err(e) => {
                        if let Some(p) = self.menus.prompt.as_mut() {
                            p.error = Some(e);
                        }
                        Task::none()
                    }
                }
            }
        }
    }

    /// Does what the prompt asked; a message for the prompt on failure.
    fn carry_out(&mut self, a: &Asking) -> Result<Task<Message>, String> {
        let name = a.text.trim();
        if a.prompt.wants_name() {
            check_name(name)?;
        }
        match &a.prompt {
            Prompt::NewFile(dir) => {
                let path = dir.join(name);
                if path.exists() {
                    return Err(format!("{name} already exists"));
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
                self.log(
                    Level::Info,
                    format!("Created {}", self.explorer.relative(&path)),
                );
                Ok(Task::batch([
                    self.after_disk_change(),
                    self.select_in_project(path),
                ]))
            }
            Prompt::NewFolder(dir) => {
                let path = dir.join(name);
                if path.exists() {
                    return Err(format!("{name} already exists"));
                }
                std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
                if !self.explorer.is_expanded(dir) {
                    self.explorer.toggle(dir);
                }
                self.log(
                    Level::Info,
                    format!("Created {}", self.explorer.relative(&path)),
                );
                Ok(self.after_disk_change())
            }
            Prompt::Rename(from) => self.rename(from, name),
            Prompt::Delete(path) => self.delete(path),
            Prompt::Move(from, to) => {
                let name = file_name(from);
                self.relocate(from, &to.join(&name))?;
                self.log(
                    Level::Info,
                    format!("Moved {name} to {}", self.explorer.relative(to)),
                );
                Ok(self.after_disk_change())
            }
        }
    }

    /// Renames `from` to `name` in its folder, keeping open tabs on it.
    fn rename(&mut self, from: &Path, name: &str) -> Result<Task<Message>, String> {
        let to = from.with_file_name(name);
        if to == from {
            return Ok(Task::none());
        }
        self.relocate(from, &to)?;
        self.log(
            Level::Info,
            format!("Renamed {} to {name}", file_name(from)),
        );
        Ok(self.after_disk_change())
    }

    /// Moves `from` to `to`, keeping open tabs on it (or inside it).
    fn relocate(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if to.exists() {
            return Err(format!("{} already exists", file_name(to)));
        }
        std::fs::rename(from, to).map_err(|e| e.to_string())?;
        for tab in &mut self.tabs {
            if let Ok(rest) = tab.path.strip_prefix(from).map(Path::to_path_buf) {
                tab.path = to.join(&rest);
                if rest.as_os_str().is_empty() {
                    tab.title = file_name(to);
                }
            }
        }
        Ok(())
    }

    /// Deletes `path`, closing its tabs.
    fn delete(&mut self, path: &Path) -> Result<Task<Message>, String> {
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        removed.map_err(|e| e.to_string())?;
        let gone: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| t.path.starts_with(path))
            .map(|t| t.id)
            .collect();
        for id in gone {
            // Nothing to keep: the file is gone.
            self.tabs.retain(|t| t.id != id);
            if self.active == Some(id) {
                self.active = self.tabs.last().map(|t| t.id);
            }
        }
        self.log(Level::Info, format!("Deleted {}", file_name(path)));
        Ok(self.after_disk_change())
    }

    /// Rescans the folder now rather than at the next poll.
    fn after_disk_change(&mut self) -> Task<Message> {
        self.poll()
    }
}

/// Why `name` cannot name a file, if it cannot.
fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Type a name".to_owned());
    }
    if name == "." || name == ".." || name.split(['/', '\\']).any(|p| p == "..") {
        return Err("Choose another name".to_owned());
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err("Type a name, not a full path".to_owned());
    }
    Ok(())
}

/// A cell value cut short for a menu item, in quotes.
fn short(value: &str) -> String {
    const MAX: usize = 24;
    let one_line: String = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > MAX {
        let cut: String = one_line.chars().take(MAX - 1).collect();
        format!("\u{201c}{cut}…\u{201d}")
    } else {
        format!("\u{201c}{one_line}\u{201d}")
    }
}

/// A SQL condition matching (or, with `exclude`, not matching) `value` in
/// `column`; numbers stay bare, other values are quoted and cast by DuckDB.
fn condition(column: &str, kind: ColumnKind, value: Option<&str>, exclude: bool) -> String {
    let name = quote_identifier(column);
    let Some(v) = value else {
        return format!("{name} IS {}NULL", if exclude { "NOT " } else { "" });
    };
    let numeric = matches!(kind, ColumnKind::Integer | ColumnKind::Float)
        && v.parse::<f64>().is_ok_and(f64::is_finite);
    let literal = if numeric {
        v.to_owned()
    } else {
        format!("'{}'", v.replace('\'', "''"))
    };
    // `IS DISTINCT FROM` keeps the nulls an exclusion would drop.
    if exclude {
        format!("{name} IS DISTINCT FROM {literal}")
    } else {
        format!("{name} = {literal}")
    }
}

/// A value as a CSV field: quoted when it holds a comma, quote or newline.
fn csv_field(value: Option<&str>) -> String {
    let v = value.unwrap_or("");
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_owned()
    }
}

/// Shows `path` in the system's file manager.
fn reveal(path: &Path, platform: Platform) {
    let mut cmd = match platform {
        Platform::MacOs => {
            let mut c = std::process::Command::new("open");
            c.arg("-R").arg(path);
            c
        }
        Platform::Windows => {
            let mut c = std::process::Command::new("explorer");
            c.arg(format!("/select,{}", path.display()));
            c
        }
        Platform::Linux => {
            let dir = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            let mut c = std::process::Command::new("xdg-open");
            c.arg(dir);
            c
        }
    };
    // Best effort: a missing file manager only means nothing opens.
    let _child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// Arrow keys, Enter and Escape in an open menu; `None` lets others have
/// the key.
pub(super) fn menu_key(app: &mut App, key: crate::keymap::KeyCode) -> Option<Task<Message>> {
    use crate::keymap::KeyCode;
    app.menus.open.as_ref()?;
    let entries = app.menu_entries();
    let choosable = menu::choosable(&entries);
    let m = app.menus.open.as_mut()?;
    let at = m
        .selected
        .and_then(|s| choosable.iter().position(|c| *c == s));
    match key {
        KeyCode::Escape => {
            app.menus.open = None;
            Some(Task::none())
        }
        KeyCode::Down | KeyCode::Up if !choosable.is_empty() => {
            let n = choosable.len();
            let next = match (at, key) {
                (None, KeyCode::Down) => 0,
                (None, _) => n - 1,
                (Some(i), KeyCode::Down) => (i + 1) % n,
                (Some(i), _) => (i + n - 1) % n,
            };
            m.selected = Some(choosable[next]);
            Some(Task::none())
        }
        KeyCode::Enter => {
            let chosen = m.selected.and_then(|s| entries.into_iter().nth(s));
            app.menus.open = None;
            match chosen {
                Some(Entry::Item(Item {
                    on_press: Some(message),
                    ..
                })) => Some(app.update(message)),
                _ => Some(Task::none()),
            }
        }
        // Any other key closes the menu and goes on to do its work.
        _ => {
            app.menus.open = None;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::filter::tests::ready;
    use crate::app::tests::{app, open_now, workspace};
    use crate::args::Args;
    use crate::keymap::KeyCode;

    fn labels(a: &App) -> Vec<String> {
        a.menu_entries()
            .into_iter()
            .map(|e| match e {
                Entry::Item(i) => i.label,
                Entry::Separator => "-".to_owned(),
            })
            .collect()
    }

    fn open(a: &mut App, at: Point, target: Target) {
        let _task = a.update(Message::Menu(MenuEvent::Pointer(at)));
        let _task = a.update(Message::Menu(MenuEvent::Open(target)));
    }

    fn submit(a: &mut App, name: &str) {
        let _task = a.update(Message::Prompt(PromptEvent::Input(name.into())));
        let _task = a.update(Message::Prompt(PromptEvent::Submit));
    }

    /// `--menu` opens its menu once the file loads; the arrows wrap from
    /// nothing chosen, Enter on nothing does nothing, another key closes.
    #[test]
    fn asked_menus_open_and_keys_wrap() {
        for asked in ["tree", "tab", "editor", "header", "cell", "bogus"] {
            let d = workspace();
            let mut a = app(Args {
                workspace: Some(d.path().into()),
                menu: Some(asked.to_owned()),
                ..Args::default()
            });
            open_now(&mut a, d.path().join("t.csv"));
            assert_eq!(a.menus.open.is_some(), asked != "bogus", "{asked}");
            let id = a.active.unwrap();
            assert!(a.open_asked_menu(id).units() == 0, "asked once");
        }
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let id = open_now(&mut a, d.path().join("t.csv"));
        open(&mut a, Point::ORIGIN, Target::Tab(id));
        let _task = menu_key(&mut a, KeyCode::Up);
        let last = a.menus.open.as_ref().unwrap().selected;
        let _task = menu_key(&mut a, KeyCode::Down);
        assert_ne!(a.menus.open.as_ref().unwrap().selected, last, "wraps");
        a.menus.open.as_mut().unwrap().selected = None;
        assert!(menu_key(&mut a, KeyCode::Enter).is_some());
        assert!(a.menus.open.is_none(), "Enter on nothing closes");
        open(&mut a, Point::ORIGIN, Target::Tab(id));
        assert!(menu_key(&mut a, KeyCode::Char('x')).is_none());
        assert!(a.menus.open.is_none(), "another key closes");
        assert!(menu_key(&mut a, KeyCode::Down).is_none(), "no menu");
    }

    #[test]
    fn opens_where_the_pointer_was_and_works_with_keys() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let file = d.path().join("notes.md");
        open(&mut a, Point::new(40.0, 120.0), Target::Tree(file.clone()));
        let m = a.menus.open.as_ref().unwrap();
        assert_eq!(m.at, Point::new(40.0, 120.0));
        let l = labels(&a);
        assert_eq!(l[0], "New File…");
        assert!(l.contains(&"Copy Relative Path".to_owned()), "{l:?}");
        assert!(
            !l.first().unwrap().is_empty() && l.last().unwrap() != "-",
            "tidy"
        );

        // Down twice skips nothing dimmed, Enter chooses: New Folder…
        menu_key(&mut a, KeyCode::Down);
        menu_key(&mut a, KeyCode::Down);
        let _task = menu_key(&mut a, KeyCode::Enter);
        assert!(a.menus.open.is_none(), "closed");
        assert_eq!(
            a.menus.prompt.as_ref().map(|p| p.prompt.clone()),
            Some(Prompt::NewFolder(d.path().into()))
        );
        submit(&mut a, "out");
        assert!(d.path().join("out").is_dir(), "made");
        assert!(a.menus.prompt.is_none());

        // Escape closes; a right press elsewhere closes too.
        open(&mut a, Point::ORIGIN, Target::Tree(file));
        assert!(menu_key(&mut a, KeyCode::Escape).is_some());
        assert!(a.menus.open.is_none());
        let root = d.path().to_path_buf();
        open(&mut a, Point::ORIGIN, Target::Tree(root));
        let _task = a.update(Message::Menu(MenuEvent::Pointer(Point::ORIGIN)));
        assert!(a.menus.open.is_none());
    }

    #[test]
    fn makes_renames_and_deletes_files() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let dir = d.path().to_path_buf();
        let _task = a.update(Message::Menu(MenuEvent::Ask(Prompt::NewFile(dir.clone()))));
        submit(&mut a, "");
        assert_eq!(
            a.menus.prompt.as_ref().and_then(|p| p.error.clone()),
            Some("Type a name".into()),
            "stays open"
        );
        submit(&mut a, "notes.md");
        assert!(a.menus.prompt.as_ref().unwrap().error.is_some(), "taken");
        submit(&mut a, "a.py");
        assert!(dir.join("a.py").is_file());

        let id = open_now(&mut a, dir.join("a.py"));
        let _task = a.update(Message::Menu(MenuEvent::Ask(Prompt::Rename(
            dir.join("a.py"),
        ))));
        assert_eq!(
            a.menus.prompt.as_ref().unwrap().text,
            "a.py",
            "the old name"
        );
        submit(&mut a, "b.py");
        assert!(dir.join("b.py").is_file() && !dir.join("a.py").exists());
        let tab = a.tabs.iter().find(|t| t.id == id).unwrap();
        assert_eq!(
            (tab.title.as_str(), tab.path.clone()),
            ("b.py", dir.join("b.py"))
        );

        let _task = a.update(Message::Menu(MenuEvent::Ask(Prompt::Delete(
            dir.join("b.py"),
        ))));
        let _task = a.update(Message::Prompt(PromptEvent::Submit));
        assert!(!dir.join("b.py").exists(), "deleted");
        assert!(a.tabs.iter().all(|t| t.id != id), "its tab closed");
    }

    #[test]
    fn closes_other_tabs() {
        let d = workspace();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let t = open_now(&mut a, d.path().join("t.csv"));
        let n = open_now(&mut a, d.path().join("notes.md"));
        open(&mut a, Point::ORIGIN, Target::Tab(t));
        assert!(labels(&a).contains(&"Close Tabs to the Right".to_owned()));
        let _task = a.update(Message::Menu(MenuEvent::CloseRight(t)));
        assert_eq!(a.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [t]);
        let n2 = open_now(&mut a, d.path().join("notes.md"));
        assert_ne!(n2, n);
        let _task = a.update(Message::Menu(MenuEvent::CloseOthers(n2)));
        assert_eq!(a.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [n2]);
        let _task = a.update(Message::Menu(MenuEvent::CloseAll));
        assert!(a.tabs.is_empty());
    }

    #[test]
    fn sorts_and_filters_from_the_grid() {
        let (_d, mut a, id) = ready();
        open(&mut a, Point::ORIGIN, Target::Header(id, 1));
        assert_eq!(
            a.table(id).unwrap().selected,
            Some(1),
            "the column selected"
        );
        assert_eq!(labels(&a)[0], "Sort Ascending");
        let _task = a.update(Message::Menu(MenuEvent::Sort(
            id,
            1,
            Some(SortOrder::Descending),
        )));
        let f = &a.table(id).unwrap().filter;
        assert_eq!(
            (f.order.as_str(), f.sort),
            ("\"g\" DESC", Some((1, SortOrder::Descending)))
        );

        open(&mut a, Point::ORIGIN, Target::Cell(id, 0, 1));
        assert!(
            labels(&a).contains(&"Filter by \u{201c}0\u{201d}".to_owned()),
            "{:?}",
            labels(&a)
        );
        let _task = a.update(Message::Menu(MenuEvent::FilterBy(id, 0, 1, false)));
        assert_eq!(a.table(id).unwrap().filter.condition, "\"g\" = 0");
    }

    #[test]
    fn writes_conditions_for_a_cell() {
        assert_eq!(
            condition("n", ColumnKind::Integer, Some("42"), false),
            "\"n\" = 42"
        );
        assert_eq!(
            condition("name", ColumnKind::Text, Some("O'Hara"), false),
            "\"name\" = 'O''Hara'"
        );
        assert_eq!(
            condition("n", ColumnKind::Integer, Some("nope"), true),
            "\"n\" IS DISTINCT FROM 'nope'",
            "not a number: quoted"
        );
        assert_eq!(
            condition("d", ColumnKind::Temporal, None, false),
            "\"d\" IS NULL"
        );
        assert_eq!(
            condition("d", ColumnKind::Temporal, None, true),
            "\"d\" IS NOT NULL"
        );
    }

    #[test]
    fn checks_names_and_quotes_fields() {
        assert!(check_name("a.py").is_ok());
        assert!(check_name("sub/a.py").is_ok(), "folders are made");
        assert!(check_name("").is_err());
        assert!(check_name("../x").is_err());
        assert!(check_name("/etc/x").is_err());
        assert_eq!(csv_field(Some("a,b")), "\"a,b\"");
        assert_eq!(csv_field(Some("say \"hi\"")), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field(None), "");
        assert_eq!(short("a\n  b"), "\u{201c}a b\u{201d}");
        assert_eq!(short(&"x".repeat(40)).chars().count(), 26, "cut");
    }
}
