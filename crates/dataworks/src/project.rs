// SPDX-License-Identifier: Apache-2.0
//! Per-project state in `.dataworks/workspace.toml`: island sizes, which
//! tool windows are open, the open editor tabs and each file's cleaning
//! steps. The folder is git-ignored, like `.idea`, and safe to delete.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use dataworks_sql::recipe::{Step, Type};

use crate::settings::quoted;
use crate::tools::{Side, Tool, ToolWindows};

/// The state file inside `.dataworks/`.
pub(crate) const FILE: &str = "workspace.toml";

/// Sizes of the docked islands, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Layout {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            left: 264.0,
            right: 300.0,
            bottom: 240.0,
        }
    }
}

impl Layout {
    /// The size of the island on `side`.
    pub(crate) const fn size(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
            Side::Bottom => self.bottom,
        }
    }

    /// Resizes the island on `side`, within limits that keep every island
    /// usable.
    pub(crate) fn resize(&mut self, side: Side, to: f32) {
        let (smallest, largest) = limits(side);
        let clamped = if to.is_finite() {
            to.clamp(smallest, largest)
        } else {
            smallest
        };
        match side {
            Side::Left => self.left = clamped,
            Side::Right => self.right = clamped,
            Side::Bottom => self.bottom = clamped,
        }
    }
}

/// Room the editor island keeps when the window is small, in logical pixels.
const EDITOR_MIN: (f32, f32) = (360.0, 160.0);
/// Width taken by the two stripes and the gaps beside them.
const SIDE_CHROME: f32 = 2.0 * (40.0 + 6.0);
/// Height taken by the main toolbar and the status bar.
const TOP_BOTTOM_CHROME: f32 = 38.0 + 29.0;
/// A splitter between two islands.
const SPLIT: f32 = 6.0;

impl Layout {
    /// The sizes to draw in a `window`-sized window with `open` islands
    /// (left, right, bottom): the saved sizes, shrunk in proportion when
    /// they would leave the editor less than [`EDITOR_MIN`]. The saved
    /// sizes are kept, so a larger window gets them back.
    pub(crate) fn fit(self, window: (f32, f32), open: (bool, bool, bool)) -> Self {
        let (left_open, right_open, bottom_open) = open;
        let mut out = self;
        let left = if left_open { self.left } else { 0.0 };
        let right = if right_open { self.right } else { 0.0 };
        let splits = SPLIT * f32::from(u8::from(left_open) + u8::from(right_open));
        let room = window.0 - SIDE_CHROME - splits - EDITOR_MIN.0;
        if left + right > room && left + right > 0.0 {
            let scale = (room / (left + right)).max(0.0);
            if left_open {
                out.left = (left * scale).floor();
            }
            if right_open {
                out.right = (right * scale).floor();
            }
        }
        let room = window.1 - TOP_BOTTOM_CHROME - SPLIT - EDITOR_MIN.1;
        if bottom_open && self.bottom > room {
            out.bottom = room.max(0.0).floor();
        }
        out
    }
}

/// The smallest and largest size of an island.
const fn limits(side: Side) -> (f32, f32) {
    match side {
        Side::Left | Side::Right => (180.0, 720.0),
        Side::Bottom => (120.0, 720.0),
    }
}

/// Everything remembered about a project.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ProjectState {
    pub layout: Layout,
    pub tools: ToolWindows,
    /// Open editor tabs, relative to the project folder where possible.
    pub tabs: Vec<PathBuf>,
    /// Which of `tabs` is active.
    pub active: Option<usize>,
    /// Which of `tabs` are pinned.
    pub pinned: Vec<usize>,
    /// The editor's split, if it is split.
    pub split: Option<SavedSplit>,
    /// Recent Files, the latest first, relative to the project folder
    /// where possible.
    pub recent: Vec<PathBuf>,
    /// Cleaning steps by file (relative to the project folder where
    /// possible), each on or off, sorted by file.
    pub cleaning: Cleaning,
}

/// A split editor as saved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SavedSplit {
    /// The second group is below the first, not beside it.
    pub down: bool,
    /// The first group's share of the editor.
    pub ratio: f32,
    /// Which of the tabs are in the second group.
    pub second: Vec<usize>,
}

/// Cleaning steps by file, each on or off.
pub(crate) type Cleaning = Vec<(PathBuf, Vec<(Step, bool)>)>;

impl ProjectState {
    /// Reads the state saved in `dir` (a `.dataworks` folder). A missing file
    /// gives the defaults; values that are missing or invalid keep theirs.
    pub(crate) fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    fn parse(text: &str) -> Result<Self, String> {
        let table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| e.message().to_owned())?;
        let mut out = Self::default();
        if let Some(layout) = table.get("layout").and_then(toml::Value::as_table) {
            for side in [Side::Left, Side::Right, Side::Bottom] {
                let size = layout.get(side_key(side)).and_then(|v| {
                    v.as_float().or_else(|| {
                        v.as_integer()
                            .and_then(|i| i32::try_from(i).ok())
                            .map(f64::from)
                    })
                });
                if let Some(size) = size {
                    #[expect(clippy::cast_possible_truncation, reason = "island sizes are small")]
                    out.layout.resize(side, size as f32);
                }
            }
        }
        if let Some(tools) = table.get("tools").and_then(toml::Value::as_table) {
            for side in [Side::Left, Side::Right, Side::Bottom] {
                let Some(id) = tools.get(side_key(side)).and_then(toml::Value::as_str) else {
                    continue;
                };
                let tool = Tool::from_id(id).filter(|t| t.side() == side);
                if id == "none" || tool.is_some() {
                    *out.tools.slot(side) = tool;
                }
            }
        }
        if let Some(tabs) = table.get("tabs").and_then(toml::Value::as_table) {
            out.read_tabs(tabs);
        }
        out.split = table
            .get("split")
            .and_then(toml::Value::as_table)
            .and_then(|s| parse_split(s, out.tabs.len()));
        out.cleaning = table
            .get("cleaning")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .filter_map(|t| {
                let file = t.get("file")?.as_str()?;
                let steps: Vec<(Step, bool)> = t
                    .get("steps")?
                    .as_array()?
                    .iter()
                    .filter_map(|s| parse_step(s.as_table()?))
                    .collect();
                (!steps.is_empty()).then(|| (PathBuf::from(file), steps))
            })
            .collect();
        Ok(out)
    }

    /// Reads the `[tabs]` table: open tabs, Recent Files, the active and
    /// pinned tabs.
    fn read_tabs(&mut self, tabs: &toml::Table) {
        self.tabs = tabs
            .get("open")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(PathBuf::from)
            .collect();
        self.recent = tabs
            .get("recent")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(PathBuf::from)
            .collect();
        self.active = tabs
            .get("active")
            .and_then(toml::Value::as_integer)
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < self.tabs.len());
        self.pinned = tabs
            .get("pinned")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_integer)
            .filter_map(|i| usize::try_from(i).ok())
            .filter(|i| *i < self.tabs.len())
            .collect();
    }

    /// The state as TOML.
    pub(crate) fn to_toml(&self) -> String {
        let tool = |t: Option<Tool>| t.map_or("none", Tool::id);
        let mut tabs = String::new();
        for p in &self.tabs {
            tabs.push_str("    ");
            tabs.push_str(&quoted(&p.to_string_lossy().replace('\\', "/")));
            tabs.push_str(",\n");
        }
        let mut active = self
            .active
            .map_or_else(String::new, |i| format!("active = {i}\n"));
        if !self.pinned.is_empty() {
            let pinned: Vec<String> = self.pinned.iter().map(ToString::to_string).collect();
            let _ok = writeln!(active, "pinned = [{}]", pinned.join(", "));
        }
        let mut recent = String::new();
        if !self.recent.is_empty() {
            recent.push_str("recent = [\n");
            for p in &self.recent {
                recent.push_str("    ");
                recent.push_str(&quoted(&p.to_string_lossy().replace('\\', "/")));
                recent.push_str(",\n");
            }
            recent.push_str("]\n");
        }
        let mut cleaning = String::new();
        for (file, steps) in &self.cleaning {
            cleaning.push_str("\n[[cleaning]]\nfile = ");
            cleaning.push_str(&quoted(&file.to_string_lossy().replace('\\', "/")));
            cleaning.push_str("\nsteps = [\n");
            for (step, on) in steps {
                cleaning.push_str("    ");
                cleaning.push_str(&step_toml(step, *on));
                cleaning.push_str(",\n");
            }
            cleaning.push_str("]\n");
        }
        let text = format!(
            "# DataWorks project state: window layout and cleaning steps. Safe to delete.\n\
             \n\
             [layout]\n\
             left = {:.0}\n\
             right = {:.0}\n\
             bottom = {:.0}\n\
             \n\
             [tools]\n\
             left = \"{}\"\n\
             bottom = \"{}\"\n\
             right = \"{}\"\n\
             \n\
             [tabs]\n\
             open = [\n{tabs}]\n\
             {active}\
             {recent}",
            self.layout.left,
            self.layout.right,
            self.layout.bottom,
            tool(self.tools.left),
            tool(self.tools.bottom),
            tool(self.tools.right),
        );
        let split = self.split.as_ref().map_or_else(String::new, |s| {
            let second: Vec<String> = s.second.iter().map(ToString::to_string).collect();
            format!(
                "\n[split]\ndirection = \"{}\"\nratio = {:.3}\nsecond = [{}]\n",
                if s.down { "down" } else { "right" },
                s.ratio,
                second.join(", ")
            )
        });
        text + &split + &cleaning
    }

    /// Writes the state into `dir` (a `.dataworks` folder), creating it.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        ensure_dir(dir)?;
        let path = dir.join(FILE);
        fs::write(&path, self.to_toml()).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A `[split]` table, if it names a direction and second-group tabs among
/// the `tabs` open.
fn parse_split(table: &toml::Table, tabs: usize) -> Option<SavedSplit> {
    let down = match table.get("direction")?.as_str()? {
        "down" => true,
        "right" => false,
        _ => return None,
    };
    #[expect(clippy::cast_possible_truncation, reason = "a ratio")]
    let ratio = table
        .get("ratio")
        .and_then(toml::Value::as_float)
        .map_or(0.5, |r| r as f32)
        .clamp(0.15, 0.85);
    let second: Vec<usize> = table
        .get("second")?
        .as_array()?
        .iter()
        .filter_map(toml::Value::as_integer)
        .filter_map(|i| usize::try_from(i).ok())
        .filter(|i| *i < tabs)
        .collect();
    (!second.is_empty() && second.len() < tabs).then_some(SavedSplit {
        down,
        ratio,
        second,
    })
}

/// Creates the `.dataworks` folder, keeping it out of version control.
pub(crate) fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "*\n").map_err(|e| format!("{}: {e}", ignore.display()))?;
    }
    Ok(())
}

/// `step` as an inline TOML table, e.g.
/// `{ do = "rename", column = "a", to = "b" }`; `on = false` if it is off.
fn step_toml(step: &Step, on: bool) -> String {
    let mut fields: Vec<(&str, String)> = Vec::new();
    let kind = match step {
        Step::Rename { column, to } => {
            fields.extend([("column", quoted(column)), ("to", quoted(to))]);
            "rename"
        }
        Step::Remove { column } => {
            fields.push(("column", quoted(column)));
            "remove"
        }
        Step::Convert { column, to } => {
            fields.extend([("column", quoted(column)), ("to", quoted(to.sql()))]);
            "convert"
        }
        Step::Fill { column, value } => {
            fields.extend([("column", quoted(column)), ("value", quoted(value))]);
            "fill"
        }
        Step::Trim { column } => {
            fields.push(("column", quoted(column)));
            "trim"
        }
        Step::Replace { column, find, with } => {
            fields.extend([
                ("column", quoted(column)),
                ("find", quoted(find)),
                ("with", quoted(with)),
            ]);
            "replace"
        }
        Step::Split {
            column,
            separator,
            parts,
        } => {
            fields.extend([
                ("column", quoted(column)),
                ("separator", quoted(separator)),
                ("parts", parts.to_string()),
            ]);
            "split"
        }
        Step::RemoveEmpty { column } => {
            fields.push(("column", quoted(column)));
            "remove_empty"
        }
        Step::RemoveDuplicates => "remove_duplicates",
    };
    let mut out = format!("{{ do = \"{kind}\"");
    for (k, v) in fields {
        let _infallible = write!(out, ", {k} = {v}");
    }
    if !on {
        out.push_str(", on = false");
    }
    out.push_str(" }");
    out
}

/// A step written by [`step_toml`], and whether it is on.
fn parse_step(t: &toml::Table) -> Option<(Step, bool)> {
    let text = |k: &str| t.get(k).and_then(toml::Value::as_str).map(str::to_owned);
    let column = text("column");
    let step = match t.get("do")?.as_str()? {
        "rename" => Step::Rename {
            column: column?,
            to: text("to")?,
        },
        "remove" => Step::Remove { column: column? },
        "convert" => {
            let to = text("to")?;
            Step::Convert {
                column: column?,
                to: Type::ALL.into_iter().find(|ty| ty.sql() == to)?,
            }
        }
        "fill" => Step::Fill {
            column: column?,
            value: text("value")?,
        },
        "trim" => Step::Trim { column: column? },
        "replace" => Step::Replace {
            column: column?,
            find: text("find")?,
            with: text("with")?,
        },
        "split" => Step::Split {
            column: column?,
            separator: text("separator")?,
            parts: t
                .get("parts")?
                .as_integer()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n >= 1)?,
        },
        "remove_empty" => Step::RemoveEmpty { column: column? },
        "remove_duplicates" => Step::RemoveDuplicates,
        _ => return None,
    };
    let on = t.get("on").and_then(toml::Value::as_bool).unwrap_or(true);
    Some((step, on))
}

const fn side_key(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Bottom => "bottom",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_small_windows() {
        let saved = Layout::default();
        let all = (true, true, true);
        assert_eq!(saved.fit((1440.0, 900.0), all), saved, "room to spare");
        let small = saved.fit((900.0, 560.0), all);
        let editor = 900.0 - SIDE_CHROME - 2.0 * SPLIT - small.left - small.right;
        assert!(editor >= EDITOR_MIN.0, "editor keeps {editor}");
        assert!(
            (small.left / small.right - saved.left / saved.right).abs() < 0.01,
            "sides shrink in proportion"
        );
        assert_eq!(small.bottom, saved.bottom, "560 high still fits the bottom");
        let short = saved.fit((900.0, 400.0), all);
        assert_eq!(
            short.bottom,
            400.0 - TOP_BOTTOM_CHROME - SPLIT - EDITOR_MIN.1,
            "bottom"
        );
        let left_only = saved.fit((700.0, 900.0), (true, false, false));
        assert_eq!(left_only.right, saved.right, "a closed side is left alone");
        assert!(left_only.left < saved.left, "the open side shrinks");
        assert_eq!(saved.fit((10.0, 10.0), all).left, 0.0, "never negative");
    }

    /// Every kind of step, for round trips.
    fn sample_cleaning() -> Cleaning {
        let c = |s: &str| s.to_owned();
        vec![(
            "data/trips.parquet".into(),
            vec![
                (
                    Step::Rename {
                        column: c("a \"b\""),
                        to: c("b"),
                    },
                    true,
                ),
                (Step::Remove { column: c("x") }, false),
                (
                    Step::Convert {
                        column: c("d"),
                        to: Type::Date,
                    },
                    true,
                ),
                (
                    Step::Fill {
                        column: c("f"),
                        value: c("0"),
                    },
                    true,
                ),
                (Step::Trim { column: c("t") }, true),
                (
                    Step::Replace {
                        column: c("t"),
                        find: c("\\"),
                        with: c("/"),
                    },
                    true,
                ),
                (
                    Step::Split {
                        column: c("s"),
                        separator: c(";"),
                        parts: 3,
                    },
                    true,
                ),
                (Step::RemoveEmpty { column: c("e") }, true),
                (Step::RemoveDuplicates, true),
            ],
        )]
    }

    #[test]
    fn round_trips() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join(".dataworks");
        assert_eq!(
            ProjectState::load(&dir),
            Ok(ProjectState::default()),
            "defaults without a file"
        );
        let mut state = ProjectState::default();
        state.layout.resize(Side::Left, 333.0);
        state.layout.resize(Side::Bottom, 401.0);
        state.tools.left = None;
        state.tools.bottom = Some(Tool::Results);
        state.tabs = vec![
            "data/a \"b\".csv".into(),
            ".dataworks/consoles/console.sql".into(),
        ];
        state.active = Some(1);
        state.pinned = vec![0];
        state.split = Some(SavedSplit {
            down: true,
            ratio: 0.625,
            second: vec![1],
        });
        state.recent = vec!["analysis/fares.py".into(), "data/a \"b\".csv".into()];
        state.cleaning = sample_cleaning();
        state.save(&dir).unwrap();
        assert_eq!(
            ProjectState::load(&dir),
            Ok(state.clone()),
            "saved and loaded"
        );
        let mut far = state.clone();
        far.active = None;
        assert_eq!(
            ProjectState::parse(&state.to_toml().replace("active = 1", "active = 9")),
            Ok(far),
            "an active index past the tabs is dropped"
        );
        assert_eq!(
            fs::read_to_string(dir.join(".gitignore")).unwrap(),
            "*\n",
            "ignored by git"
        );
        let text = state.to_toml();
        assert!(text.contains("left = 333\n"), "whole pixels: {text}");
        assert!(text.contains("bottom = \"results\""), "tool ids");
        assert!(text.contains("left = \"none\""), "hidden tools");
        assert!(
            text.contains("    { do = \"remove\", column = \"x\", on = false },\n"),
            "one step per line: {text}"
        );
    }

    #[test]
    fn skips_steps_it_cannot_read() {
        let s = ProjectState::parse(
            "[[cleaning]]\nfile = \"a.csv\"\nsteps = [\n\
             { do = \"explode\" },\n\
             { do = \"convert\", column = \"c\", to = \"BLOB\" },\n\
             { do = \"split\", column = \"c\", separator = \",\", parts = 0 },\n\
             { do = \"trim\" },\n\
             { do = \"trim\", column = \"c\" },\n]\n\
             [[cleaning]]\nfile = \"b.csv\"\nsteps = [{ do = \"nope\" }]\n\
             [[cleaning]]\nsteps = []\n",
        )
        .unwrap();
        assert_eq!(
            s.cleaning,
            vec![(
                "a.csv".into(),
                vec![(Step::Trim { column: "c".into() }, true)]
            )],
            "only the readable step, and no empty files"
        );
    }

    #[test]
    fn tolerates_bad_values() {
        let s = ProjectState::parse(
            "[layout]\nleft = 9999\nright = \"wide\"\nbottom = 50.5\n\
             [tools]\nleft = \"inspector\"\nright = \"nonsense\"\nbottom = \"none\"\n",
        )
        .unwrap();
        assert_eq!(s.layout.left, 720.0, "clamped to the maximum");
        assert_eq!(
            s.layout.right,
            Layout::default().right,
            "wrong type ignored"
        );
        assert_eq!(s.layout.bottom, 120.0, "clamped to the minimum");
        assert_eq!(
            s.tools.left,
            Some(Tool::Project),
            "a tool on the wrong side is ignored"
        );
        assert_eq!(s.tools.right, Some(Tool::Inspector), "unknown tool ignored");
        assert_eq!(s.tools.bottom, None, "explicitly hidden");
        assert_eq!(
            ProjectState::parse("").unwrap(),
            ProjectState::default(),
            "empty file"
        );
        assert!(ProjectState::parse("[layout").is_err(), "invalid TOML");
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(FILE), "[[").unwrap();
        assert!(
            ProjectState::load(d.path()).unwrap_err().contains(FILE),
            "error names the file"
        );
        let blocked = d.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(
            ProjectState::default().save(&blocked).is_err(),
            "folder is a file"
        );
        // A folder where the file should be cannot be read on any OS.
        let unreadable = d.path().join("unreadable");
        fs::create_dir_all(unreadable.join(FILE)).unwrap();
        assert!(ProjectState::load(&unreadable).is_err(), "unreadable path");
        let mut l = Layout::default();
        l.resize(Side::Right, f32::NAN);
        assert_eq!(l.size(Side::Right), 180.0, "not a number");
    }
}
