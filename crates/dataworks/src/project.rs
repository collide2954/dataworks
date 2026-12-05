// SPDX-License-Identifier: Apache-2.0
//! Per-project state in `.dataworks/workspace.toml`: island sizes, which
//! tool windows are open, and the open editor tabs. The folder is
//! git-ignored, like `.idea`, and safe to delete.

use std::fs;
use std::path::{Path, PathBuf};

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
}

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
            out.tabs = tabs
                .get("open")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(PathBuf::from)
                .collect();
            out.active = tabs
                .get("active")
                .and_then(toml::Value::as_integer)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < out.tabs.len());
        }
        Ok(out)
    }

    /// The state as TOML.
    pub(crate) fn to_toml(&self) -> String {
        let tool = |t: Option<Tool>| t.map_or("none", Tool::id);
        let mut tabs = String::new();
        for p in &self.tabs {
            tabs.push_str("    ");
            tabs.push_str(&crate::settings::quoted(
                &p.to_string_lossy().replace('\\', "/"),
            ));
            tabs.push_str(",\n");
        }
        let active = self
            .active
            .map_or_else(String::new, |i| format!("active = {i}\n"));
        format!(
            "# DataWorks project state: window layout. Safe to delete.\n\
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
             {active}",
            self.layout.left,
            self.layout.right,
            self.layout.bottom,
            tool(self.tools.left),
            tool(self.tools.bottom),
            tool(self.tools.right),
        )
    }

    /// Writes the state into `dir` (a `.dataworks` folder), creating it.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        ensure_dir(dir)?;
        let path = dir.join(FILE);
        fs::write(&path, self.to_toml()).map_err(|e| format!("{}: {e}", path.display()))
    }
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
