// SPDX-License-Identifier: Apache-2.0
//! Command-line arguments.

use std::path::PathBuf;

use dataworks_platform::Platform;

use crate::app::HelpPage;
use crate::tools::Tool;

/// Text to type once the first file's cells have run (`--type`), and
/// whether Quick Documentation follows (`--quick-doc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Typing {
    pub text: String,
    pub then_document: bool,
}

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Args {
    /// Workspace folder shown in the explorer.
    pub workspace: Option<PathBuf>,
    /// Files to open at startup.
    pub open: Vec<PathBuf>,
    /// Column to select in the first opened table.
    pub select_column: Option<usize>,
    /// Columns to hide in the first opened table, by name.
    pub hide: Vec<String>,
    /// Freeze the first opened table's columns up to this one, by name.
    pub freeze: Option<String>,
    /// Render another platform's window chrome (design review, screenshots).
    pub chrome: Option<Platform>,
    /// Color theme for this run, overriding settings (not saved).
    pub theme: Option<String>,
    /// Folder holding `settings.toml` and `themes/` (default: the OS's
    /// user config folder).
    pub config: Option<PathBuf>,
    /// A dialog to open at startup.
    pub dialog: Option<StartDialog>,
    /// Open Search Everywhere with this query at startup.
    pub search: Option<String>,
    /// Open a SQL console with this query and run it once DuckDB is ready.
    pub sql: Option<String>,
    /// Filter the first table with this `WHERE` clause once DuckDB is ready.
    pub filter: Option<String>,
    /// Run the first file (Python) once it opens.
    pub run: bool,
    /// Run every cell of the first file in the Python Console once it opens.
    pub run_cells: bool,
    /// Select this line (1-based) of the first file once it opens.
    pub line: Option<usize>,
    /// Type this at the end of the first file once its cells have run,
    /// for screenshots of completion and Quick Documentation.
    pub typing: Option<Typing>,
    /// Run this pixi task at startup.
    pub task: Option<String>,
    /// Open this tool window at startup.
    pub tool: Option<Tool>,
    /// Open a right-click menu once the first file opens, for screenshots:
    /// `tree`, `tab`, `editor`, `header` or `cell`; or a navigation popup:
    /// `recent`, `structure` or `find=TEXT`.
    pub menu: Option<String>,
    /// Initial window size in logical pixels.
    pub size: Option<(f32, f32)>,
    /// Save a PNG screenshot here once loaded, then exit.
    pub screenshot: Option<PathBuf>,
    /// Print usage and exit.
    pub help: bool,
}

/// A dialog to open at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartDialog {
    Settings,
    Help(HelpPage),
}

pub(crate) const USAGE: &str = "\
DataWorks, an IDE for data science

USAGE:
    dataworks [OPTIONS] [FILE]...

OPTIONS:
    -w, --workspace <DIR>    Folder to show in the explorer (default: parent of FILE or cwd)
        --select <N>         Select column N of the first table
        --chrome <OS>        Preview window chrome: macos | windows | linux
        --theme <ID>         Color theme for this run: dark | light | high-contrast-dark |
                             high-contrast-light | a user theme
        --light              Same as --theme light
        --config <DIR>       Folder with settings.toml and themes/ (default: user config)
        --settings           Open Settings
        --help-page <PAGE>   Open Help: getting-started | shortcuts | report | about
        --search <QUERY>     Open Search Everywhere with QUERY
        --sql <QUERY>        Open a SQL console with QUERY and run it
        --where <CONDITION>  Filter the first table with CONDITION
        --hide <COLUMNS>     Hide these columns (comma-separated) of the first table
        --freeze <COLUMN>    Freeze the first table's columns up to COLUMN
        --run                Run the first FILE (Python) once it opens
        --run-cells          Run every cell of the first FILE in its console
        --type <TEXT>        Type TEXT at the end of the first FILE once its cells ran
        --quick-doc <TEXT>   Type TEXT as --type does, then show its Quick Documentation
        --line <N>           Select line N of the first FILE
        --task <NAME>        Run the pixi task NAME
        --tool <NAME>        Open a tool window: project | database | packages | console |
                             results | run | python | r | problems | terminal | inspector |
                             clean | notifications
        --menu <WHERE>       Open a right-click menu on the first FILE: tree | tab |
                             editor | header | cell; a toolbar widget's: project |
                             interpreter;
                             or a popup: recent | structure | find=TEXT
        --size <WxH>         Start with a window of W by H pixels, e.g. 900x560
        --screenshot <PNG>   Save a screenshot when loaded, then exit
    -h, --help               Print this help
";

/// Parses `WxH`, e.g. `900x560`.
fn parse_size(v: &str) -> Result<(f32, f32), String> {
    let bad = || format!("--size expects WxH, e.g. 900x560, got {v:?}");
    let (w, h) = v.split_once(['x', 'X']).ok_or_else(bad)?;
    let w: u16 = w.parse().map_err(|_| bad())?;
    let h: u16 = h.parse().map_err(|_| bad())?;
    Ok((f32::from(w), f32::from(h)))
}

impl Args {
    /// The columns to hide and the one to freeze up to, if asked.
    pub(crate) fn column_layout(&self) -> Option<(Vec<String>, Option<String>)> {
        (!self.hide.is_empty() || self.freeze.is_some())
            .then(|| (self.hide.clone(), self.freeze.clone()))
    }

    /// Parses arguments (excluding the program name).
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut out = Self::default();
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
            match arg.as_str() {
                "-h" | "--help" => out.help = true,
                "-w" | "--workspace" => out.workspace = Some(value(&arg)?.into()),
                "--search" => out.search = Some(value(&arg)?),
                "--sql" => out.sql = Some(value(&arg)?),
                "--where" => out.filter = Some(value(&arg)?),
                "--hide" => out
                    .hide
                    .extend(value(&arg)?.split(',').map(|s| s.trim().to_owned())),
                "--freeze" => out.freeze = Some(value(&arg)?),
                "--select" => {
                    let v = value(&arg)?;
                    out.select_column = Some(
                        v.parse()
                            .map_err(|_| format!("--select expects a number, got {v:?}"))?,
                    );
                }
                "--chrome" => out.chrome = Some(value(&arg)?.parse().map_err(|e| format!("{e}"))?),
                "--light" => out.theme = Some("light".into()),
                "--theme" => out.theme = Some(value(&arg)?),
                "--config" => out.config = Some(value(&arg)?.into()),
                "--settings" => out.dialog = Some(StartDialog::Settings),
                "--help-page" => {
                    let v = value(&arg)?;
                    let page = HelpPage::ALL
                        .into_iter()
                        .find(|p| p.id() == v)
                        .ok_or_else(|| format!("no help page {v:?}"))?;
                    out.dialog = Some(StartDialog::Help(page));
                }
                "--run" => out.run = true,
                "--run-cells" => out.run_cells = true,
                "--task" => out.task = Some(value(&arg)?),
                "--type" | "--quick-doc" => {
                    out.typing = Some(Typing {
                        then_document: arg == "--quick-doc",
                        text: value(&arg)?,
                    });
                }
                "--line" => {
                    let v = value(&arg)?;
                    out.line = Some(v.parse().map_err(|_| format!("bad line number {v:?}"))?);
                }
                "--menu" => {
                    let v = value(&arg)?;
                    let menus = [
                        "tree",
                        "tab",
                        "editor",
                        "header",
                        "cell",
                        "recent",
                        "structure",
                        "project",
                        "interpreter",
                    ];
                    if !menus.contains(&v.as_str()) && !v.starts_with("find=") {
                        return Err(format!("no menu {v:?}"));
                    }
                    out.menu = Some(v);
                }
                "--tool" => {
                    let v = value(&arg)?;
                    out.tool =
                        Some(Tool::from_id(&v).ok_or_else(|| format!("no tool window {v:?}"))?);
                }
                "--size" => out.size = Some(parse_size(&value(&arg)?)?),
                "--screenshot" => out.screenshot = Some(value(&arg)?.into()),
                flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
                file => out.open.push(file.into()),
            }
        }
        Ok(out)
    }

    /// The same arguments with the project folder and files as absolute
    /// paths, so that every path the app keeps has one form: saved state
    /// is stored relative to the project and found by stripping its folder.
    pub(crate) fn absolute(mut self) -> Self {
        let full = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
        self.workspace = self.workspace.map(full);
        self.open = self.open.into_iter().map(full).collect();
        self
    }

    /// The project folder: `--workspace`, else the first FILE that is a
    /// folder, else the first FILE's folder. `None` shows the Welcome
    /// screen.
    pub(crate) fn workspace_root(&self) -> Option<PathBuf> {
        self.workspace.clone().or_else(|| {
            let first = self.open.first()?;
            if first.is_dir() {
                Some(first.clone())
            } else {
                first.parent().map(PathBuf::from)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(v: &[&str]) -> Result<Args, String> {
        Args::parse(v.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_help_pages() {
        assert_eq!(
            parse(&["--help-page", "about"]).unwrap().dialog,
            Some(StartDialog::Help(HelpPage::About)),
            "help"
        );
        assert!(
            parse(&["--help-page", "x"])
                .unwrap_err()
                .contains("no help page"),
            "unknown help page"
        );
    }

    #[test]
    fn parses_column_layout() {
        let a = parse(&["--hide", "a, b", "--hide", "c", "--freeze", "d"]).unwrap();
        assert_eq!(a.hide, ["a", "b", "c"], "hidden, in order");
        assert_eq!(a.freeze.as_deref(), Some("d"), "frozen");
    }

    #[test]
    fn parses_all_options() {
        let a = parse(&[
            "-w",
            "/ws",
            "--select",
            "3",
            "--chrome",
            "windows",
            "--light",
            "--config",
            "/cfg",
            "--settings",
            "--search",
            "fare",
            "--sql",
            "SELECT 1",
            "--where",
            "x > 1",
            "--tool",
            "packages",
            "--run",
            "--run-cells",
            "--task",
            "fares",
            "--type",
            "trips$",
            "--line",
            "12",
            "--screenshot",
            "out.png",
            "a.csv",
            "b.parquet",
        ])
        .unwrap();
        assert_eq!(a.workspace, Some("/ws".into()), "workspace");
        assert_eq!(a.select_column, Some(3), "select");
        assert!(a.run && a.run_cells, "run");
        let typing = a.typing.clone().expect("type");
        assert_eq!(
            (typing.text.as_str(), typing.then_document),
            ("trips$", false)
        );
        assert_eq!(a.chrome, Some(Platform::Windows), "chrome");
        assert_eq!(a.theme.as_deref(), Some("light"), "light");
        assert_eq!(a.config, Some("/cfg".into()), "config");
        assert_eq!(a.dialog, Some(StartDialog::Settings), "settings");
        assert_eq!(
            parse(&["--theme", "midnight"]).unwrap().theme.as_deref(),
            Some("midnight"),
            "theme"
        );
        assert_eq!(a.screenshot, Some("out.png".into()), "screenshot");
        assert_eq!(a.search.as_deref(), Some("fare"), "search");
        assert_eq!(a.sql.as_deref(), Some("SELECT 1"), "sql");
        assert_eq!(a.filter.as_deref(), Some("x > 1"), "where");
        assert_eq!(a.tool, Some(Tool::Packages), "tool");
        assert!(a.run, "run");
        assert_eq!(a.task.as_deref(), Some("fares"), "task");
        assert_eq!(a.line, Some(12), "line");
        assert!(
            parse(&["--line", "x"]).unwrap_err().contains("bad line"),
            "line number"
        );
        assert!(
            parse(&["--tool", "nope"])
                .unwrap_err()
                .contains("no tool window"),
            "unknown tool"
        );
        assert_eq!(
            a.open,
            vec![PathBuf::from("a.csv"), "b.parquet".into()],
            "files"
        );
        assert_eq!(
            a.workspace_root(),
            Some("/ws".into()),
            "explicit workspace wins"
        );
        assert!(parse(&["--help"]).unwrap().help, "help");
    }

    #[test]
    fn quick_doc_types_then_documents() {
        let typing = parse(&["--quick-doc", "mean"]).unwrap().typing.unwrap();
        assert_eq!((typing.text.as_str(), typing.then_document), ("mean", true));
    }

    #[test]
    fn parses_window_size() {
        assert_eq!(
            parse(&["--size", "900x560"]).unwrap().size,
            Some((900.0, 560.0)),
            "size"
        );
        for bad in ["900", "ax5", "900x", "-1x5"] {
            assert!(
                parse(&["--size", bad]).unwrap_err().contains("WxH"),
                "{bad} rejected"
            );
        }
    }

    #[test]
    fn reports_errors() {
        assert!(
            parse(&["--select"]).unwrap_err().contains("needs a value"),
            "missing value"
        );
        assert!(
            parse(&["--select", "x"]).unwrap_err().contains("number"),
            "bad number"
        );
        assert!(
            parse(&["--chrome", "beos"]).unwrap_err().contains("beos"),
            "bad os"
        );
        assert!(
            parse(&["--frobnicate"]).unwrap_err().contains("unknown"),
            "unknown flag"
        );
    }

    #[test]
    fn paths_become_absolute() {
        let a = parse(&["-w", "proj", "proj/a.csv"]).unwrap().absolute();
        let here = std::env::current_dir().unwrap();
        assert_eq!(a.workspace, Some(here.join("proj")), "the project");
        assert_eq!(a.open, [here.join("proj/a.csv")], "and the files");
        assert!(
            a.open[0].strip_prefix(a.workspace.unwrap()).is_ok(),
            "inside it"
        );
    }

    #[test]
    fn workspace_defaults() {
        let a = parse(&["/data/x.csv"]).unwrap();
        assert_eq!(
            a.workspace_root(),
            Some("/data".into()),
            "parent of first file"
        );
        assert_eq!(
            parse(&[]).unwrap().workspace_root(),
            None,
            "nothing given: Welcome screen"
        );
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().to_str().unwrap();
        assert_eq!(
            parse(&[dir]).unwrap().workspace_root(),
            Some(d.path().into()),
            "a folder argument is the project"
        );
        assert!(USAGE.contains("--screenshot"), "usage documents flags");
    }
}
