// SPDX-License-Identifier: Apache-2.0
//! Tool windows: the JetBrains-style panels docked around the editor.
//!
//! Each side shows at most one tool window at a time; activating the open one
//! hides it, exactly like the stripe buttons in JetBrains IDEs.

use dataworks_ui::Icon;

/// Where a tool window docks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Bottom,
    Right,
}

/// Every tool window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tool {
    Project,
    Database,
    Packages,
    Console,
    Results,
    Run,
    Python,
    R,
    Problems,
    Terminal,
    Inspector,
    Clean,
    Notifications,
}

impl Tool {
    /// Every tool window, in stripe order.
    pub(crate) const ALL: [Self; 13] = [
        Self::Project,
        Self::Database,
        Self::Packages,
        Self::Console,
        Self::Results,
        Self::Run,
        Self::Python,
        Self::R,
        Self::Problems,
        Self::Terminal,
        Self::Inspector,
        Self::Clean,
        Self::Notifications,
    ];

    /// The side the tool window docks to.
    pub(crate) const fn side(self) -> Side {
        match self {
            Self::Project | Self::Database | Self::Packages => Side::Left,
            Self::Console
            | Self::Results
            | Self::Run
            | Self::Python
            | Self::R
            | Self::Problems
            | Self::Terminal => Side::Bottom,
            Self::Inspector | Self::Clean | Self::Notifications => Side::Right,
        }
    }

    /// A stable name for saved state.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Database => "database",
            Self::Packages => "packages",
            Self::Console => "console",
            Self::Results => "results",
            Self::Run => "run",
            Self::Python => "python",
            Self::R => "r",
            Self::Problems => "problems",
            Self::Terminal => "terminal",
            Self::Inspector => "inspector",
            Self::Clean => "clean",
            Self::Notifications => "notifications",
        }
    }

    /// The tool named `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Title shown in the tool window header and tooltips.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Database => "Database",
            Self::Packages => "Packages",
            Self::Console => "Console",
            Self::Results => "Results",
            Self::Run => "Run",
            Self::Python => "Python Console",
            Self::R => "R Console",
            Self::Problems => "Problems",
            Self::Terminal => "Terminal",
            Self::Inspector => "Column Inspector",
            Self::Clean => "Clean",
            Self::Notifications => "Notifications",
        }
    }

    /// Stripe icon.
    pub(crate) const fn icon(self) -> Icon {
        match self {
            Self::Project => Icon::FolderTree,
            Self::Database => Icon::Database,
            Self::Packages => Icon::Package,
            Self::Console => Icon::SquareTerminal,
            Self::Results => Icon::Table,
            Self::Run => Icon::Play,
            Self::Python | Self::R => Icon::SquareCode,
            Self::Problems => Icon::AlertTriangle,
            Self::Terminal => Icon::Terminal,
            Self::Inspector => Icon::ChartColumn,
            Self::Clean => Icon::BrushCleaning,
            Self::Notifications => Icon::Bell,
        }
    }
}

/// Which tool window is open on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ToolWindows {
    pub left: Option<Tool>,
    pub bottom: Option<Tool>,
    pub right: Option<Tool>,
}

impl Default for ToolWindows {
    fn default() -> Self {
        Self {
            left: Some(Tool::Project),
            bottom: Some(Tool::Console),
            right: Some(Tool::Inspector),
        }
    }
}

impl ToolWindows {
    pub(crate) const fn slot(&mut self, side: Side) -> &mut Option<Tool> {
        match side {
            Side::Left => &mut self.left,
            Side::Bottom => &mut self.bottom,
            Side::Right => &mut self.right,
        }
    }

    /// Shows `tool`, or hides it if it is already showing.
    pub(crate) fn toggle(&mut self, tool: Tool) {
        let slot = self.slot(tool.side());
        *slot = if *slot == Some(tool) {
            None
        } else {
            Some(tool)
        };
    }

    /// Shows `tool` (replacing whatever shares its side).
    pub(crate) fn show(&mut self, tool: Tool) {
        *self.slot(tool.side()) = Some(tool);
    }

    /// Whether `tool` is showing.
    pub(crate) fn is_open(self, tool: Tool) -> bool {
        match tool.side() {
            Side::Left => self.left == Some(tool),
            Side::Bottom => self.bottom == Some(tool),
            Side::Right => self.right == Some(tool),
        }
    }

    /// Hides every tool window, or restores the previous set if none is showing
    /// (JetBrains' "Hide All Tool Windows").
    pub(crate) fn toggle_all(&mut self, saved: &mut Option<Self>) {
        if self.left.is_none() && self.bottom.is_none() && self.right.is_none() {
            *self = saved.take().unwrap_or_default();
        } else {
            *saved = Some(*self);
            *self = Self {
                left: None,
                bottom: None,
                right: None,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_complete() {
        let mut titles = std::collections::HashSet::new();
        for tool in Tool::ALL {
            assert!(titles.insert(tool.title()), "{tool:?} title unique");
            assert_eq!(
                Tool::from_id(tool.id()),
                Some(tool),
                "{tool:?} id round-trips"
            );
            let _icon = tool.icon();
        }
        let on = |side| Tool::ALL.iter().filter(|t| t.side() == side).count();
        assert_eq!(on(Side::Left), 3, "left stripe");
        assert_eq!(on(Side::Bottom), 7, "bottom group");
        assert_eq!(on(Side::Right), 3, "right stripe");
    }

    #[test]
    fn one_window_per_side() {
        let mut w = ToolWindows::default();
        assert!(w.is_open(Tool::Project), "project open by default");
        assert!(w.is_open(Tool::Console), "console open by default");
        assert!(w.is_open(Tool::Inspector), "inspector open by default");
        w.toggle(Tool::Database);
        assert_eq!(w.left, Some(Tool::Database), "replaces the left window");
        assert!(!w.is_open(Tool::Project), "project hidden");
        w.toggle(Tool::Database);
        assert_eq!(w.left, None, "toggling the open window hides it");
        w.toggle(Tool::Problems);
        assert_eq!(w.bottom, Some(Tool::Problems), "bottom switched");
        w.toggle(Tool::Notifications);
        assert_eq!(w.right, Some(Tool::Notifications), "right switched");
        w.show(Tool::Notifications);
        assert_eq!(w.right, Some(Tool::Notifications), "show is idempotent");
    }

    #[test]
    fn hide_all_restores() {
        let mut w = ToolWindows::default();
        w.toggle(Tool::Terminal);
        let before = w;
        let mut saved = None;
        w.toggle_all(&mut saved);
        assert_eq!(
            (w.left, w.bottom, w.right),
            (None, None, None),
            "all hidden"
        );
        w.toggle_all(&mut saved);
        assert_eq!(w, before, "restored");
        assert!(saved.is_none(), "consumed");
        let mut empty = ToolWindows {
            left: None,
            bottom: None,
            right: None,
        };
        empty.toggle_all(&mut saved);
        assert_eq!(empty, ToolWindows::default(), "nothing saved: defaults");
    }
}
