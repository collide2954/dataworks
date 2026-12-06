// SPDX-License-Identifier: Apache-2.0
//! Icon glyphs from the embedded Lucide font.

use dataworks_data::{ColumnKind, Format};
use iced::widget::{Text, text};

use crate::fonts;

/// An icon in the Lucide font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "variant names are the icon names")]
pub enum Icon {
    Folder,
    FolderOpen,
    File,
    FileText,
    FileSpreadsheet,
    FileCode,
    FileBraces,
    Table,
    Database,
    Search,
    Settings,
    Play,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Close,
    Minimize,
    Maximize,
    Restore,
    PanelLeft,
    PanelBottom,
    GraduationCap,
    CircleHelp,
    ChartColumn,
    Terminal,
    Code,
    Filter,
    Sort,
    Hash,
    Type,
    Calendar,
    Toggle,
    Sun,
    Moon,
    GitBranch,
    Package,
    Cpu,
    Layers,
    CircleCheck,
    CircleAlert,
    Sigma,
    Binary,
    Command,
    Box,
    Menu,
    Bell,
    More,
    Bug,
    PanelRight,
    SquareTerminal,
    SquareCode,
    RotateCcw,
    Variable,
    Info,
    AlertTriangle,
    Check,
    ArrowUpDown,
    ArrowUp,
    ArrowDown,
    CornerDownLeft,
    FolderTree,
    CircleX,
    BrushCleaning,
    Pencil,
    Trash,
    PaintBucket,
    Scissors,
    Replace,
    Split,
    FilterX,
    CopyX,
    Copy,
    Eye,
    EyeOff,
    FilePlus,
    FolderPlus,
    ClipboardPaste,
    ArrowLeft,
    ArrowRight,
    History,
    ListTree,
    TextSearch,
    Heading,
    CaseSensitive,
    ZoomIn,
    ZoomOut,
    Pin,
    PinOff,
    Columns,
    Rows,
    ArrowLeftRight,
    Download,
}

impl Icon {
    /// The glyph's code point in the Lucide font.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "a table, one line per icon")]
    pub const fn codepoint(self) -> char {
        match self {
            Self::Folder => '\u{e0d7}',
            Self::FolderOpen => '\u{e247}',
            Self::File => '\u{e0c0}',
            Self::FileText => '\u{e0cc}',
            Self::FileSpreadsheet => '\u{e326}',
            Self::FileCode => '\u{e0c3}',
            Self::FileBraces => '\u{e36b}',
            Self::Table => '\u{e2f9}',
            Self::Database => '\u{e0ad}',
            Self::Search => '\u{e151}',
            Self::Settings => '\u{e154}',
            Self::Play => '\u{e13c}',
            Self::ChevronRight => '\u{e06f}',
            Self::ChevronDown => '\u{e06d}',
            Self::ChevronUp => '\u{e070}',
            Self::Close => '\u{e1b2}',
            Self::Minimize => '\u{e11c}',
            Self::Maximize => '\u{e167}',
            // Two overlapping squares: a window's Restore button, and Copy.
            Self::Restore | Self::Copy => '\u{e09e}',
            Self::PanelLeft => '\u{e12a}',
            Self::PanelBottom => '\u{e42c}',
            Self::GraduationCap => '\u{e234}',
            Self::CircleHelp => '\u{e082}',
            Self::ChartColumn => '\u{e2a3}',
            Self::Terminal => '\u{e181}',
            Self::Code => '\u{e093}',
            Self::Filter => '\u{e0dc}',
            Self::Sort => '\u{e37d}',
            Self::Hash => '\u{e0ef}',
            Self::Type => '\u{e198}',
            Self::Calendar => '\u{e063}',
            Self::Toggle => '\u{e18b}',
            Self::Sun => '\u{e178}',
            Self::Moon => '\u{e11e}',
            Self::GitBranch => '\u{e0e2}',
            Self::Package => '\u{e129}',
            Self::Cpu => '\u{e0a9}',
            Self::Layers => '\u{e529}',
            Self::CircleCheck => '\u{e226}',
            Self::CircleAlert => '\u{e077}',
            Self::Sigma => '\u{e201}',
            Self::Binary => '\u{e1f2}',
            Self::Command => '\u{e09a}',
            Self::Box => '\u{e061}',
            Self::Menu => '\u{e115}',
            Self::Bell => '\u{e059}',
            Self::More => '\u{e0b7}',
            Self::Bug => '\u{e20c}',
            Self::PanelRight => '\u{e431}',
            Self::SquareTerminal => '\u{e20a}',
            Self::SquareCode => '\u{e16b}',
            Self::RotateCcw => '\u{e148}',
            Self::Variable => '\u{e473}',
            Self::Info => '\u{e0f9}',
            Self::AlertTriangle => '\u{e193}',
            Self::Check => '\u{e06c}',
            Self::ArrowUpDown => '\u{e211}',
            Self::ArrowUp => '\u{e04a}',
            Self::ArrowDown => '\u{e042}',
            Self::CornerDownLeft => '\u{e0a1}',
            Self::FolderTree => '\u{e33c}',
            Self::CircleX => '\u{e084}',
            Self::BrushCleaning => '\u{e666}',
            Self::Pencil => '\u{e1f9}',
            Self::Trash => '\u{e18e}',
            Self::PaintBucket => '\u{e2e6}',
            Self::Scissors => '\u{e14e}',
            Self::Replace => '\u{e3db}',
            Self::Split => '\u{e440}',
            Self::FilterX => '\u{e3b5}',
            Self::CopyX => '\u{e3ff}',
            Self::Eye => '\u{e0ba}',
            Self::EyeOff => '\u{e0bb}',
            Self::FilePlus => '\u{e0c9}',
            Self::FolderPlus => '\u{e0d9}',
            Self::ClipboardPaste => '\u{e3e8}',
            Self::ArrowLeft => '\u{e048}',
            Self::ArrowRight => '\u{e049}',
            Self::History => '\u{e1f5}',
            Self::ListTree => '\u{e408}',
            Self::TextSearch => '\u{e5ad}',
            Self::Heading => '\u{e384}',
            Self::CaseSensitive => '\u{e3d9}',
            Self::ZoomIn => '\u{e1b6}',
            Self::ZoomOut => '\u{e1b7}',
            Self::Pin => '\u{e259}',
            Self::PinOff => '\u{e2b6}',
            Self::Columns => '\u{e098}',
            Self::Rows => '\u{e439}',
            Self::ArrowLeftRight => '\u{e24a}',
            Self::Download => '\u{e0b2}',
        }
    }

    /// The icon representing a column kind.
    #[must_use]
    pub const fn for_kind(kind: ColumnKind) -> Self {
        match kind {
            ColumnKind::Integer => Self::Hash,
            ColumnKind::Float => Self::Sigma,
            ColumnKind::Text => Self::Type,
            ColumnKind::Boolean => Self::Toggle,
            ColumnKind::Temporal => Self::Calendar,
            ColumnKind::Other => Self::Binary,
        }
    }

    /// The icon representing a file in the explorer.
    #[must_use]
    pub const fn for_file(format: Option<Format>) -> Self {
        match format {
            Some(Format::Parquet | Format::ArrowIpc) => Self::Database,
            Some(Format::Csv | Format::Tsv | Format::Spreadsheet) => Self::FileSpreadsheet,
            Some(Format::Json | Format::NdJson) => Self::FileBraces,
            None => Self::File,
        }
    }

    /// A text widget rendering this icon at `size` logical pixels.
    #[must_use]
    pub fn view<'a>(self, size: f32) -> Text<'a> {
        text(self.codepoint().to_string())
            .font(fonts::ICONS)
            .size(size)
            .line_height(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines, reason = "a list, one line per icon")]
    fn codepoints_are_private_use_and_unique() {
        let all = [
            Icon::Folder,
            Icon::FolderOpen,
            Icon::File,
            Icon::FileText,
            Icon::FileSpreadsheet,
            Icon::FileCode,
            Icon::FileBraces,
            Icon::Table,
            Icon::Database,
            Icon::Search,
            Icon::Settings,
            Icon::Play,
            Icon::ChevronRight,
            Icon::ChevronDown,
            Icon::ChevronUp,
            Icon::Close,
            Icon::Minimize,
            Icon::Maximize,
            Icon::Restore,
            Icon::PanelLeft,
            Icon::PanelBottom,
            Icon::GraduationCap,
            Icon::CircleHelp,
            Icon::ChartColumn,
            Icon::Terminal,
            Icon::Code,
            Icon::Filter,
            Icon::Sort,
            Icon::Hash,
            Icon::Type,
            Icon::Calendar,
            Icon::Toggle,
            Icon::Sun,
            Icon::Moon,
            Icon::GitBranch,
            Icon::Package,
            Icon::Cpu,
            Icon::Layers,
            Icon::CircleCheck,
            Icon::CircleAlert,
            Icon::Sigma,
            Icon::Binary,
            Icon::Command,
            Icon::Box,
            Icon::Menu,
            Icon::Bell,
            Icon::More,
            Icon::Bug,
            Icon::PanelRight,
            Icon::SquareTerminal,
            Icon::SquareCode,
            Icon::RotateCcw,
            Icon::Variable,
            Icon::Info,
            Icon::AlertTriangle,
            Icon::Check,
            Icon::ArrowUpDown,
            Icon::ArrowUp,
            Icon::ArrowDown,
            Icon::CornerDownLeft,
            Icon::FolderTree,
            Icon::CircleX,
            Icon::ArrowLeft,
            Icon::ArrowRight,
            Icon::History,
            Icon::ListTree,
            Icon::TextSearch,
            Icon::Heading,
            Icon::CaseSensitive,
            Icon::ZoomIn,
            Icon::ZoomOut,
            Icon::Pin,
            Icon::PinOff,
            Icon::Columns,
            Icon::Rows,
            Icon::ArrowLeftRight,
            Icon::Download,
        ];
        let mut seen = std::collections::HashSet::new();
        for icon in all {
            let c = icon.codepoint();
            assert!(('\u{e000}'..='\u{f8ff}').contains(&c), "{icon:?} in PUA");
            assert!(seen.insert(c), "{icon:?} codepoint unique");
            let _widget = icon.view(14.0);
        }
    }

    #[test]
    fn semantic_icons() {
        assert_eq!(Icon::for_kind(ColumnKind::Integer), Icon::Hash, "ints");
        assert_eq!(Icon::for_kind(ColumnKind::Float), Icon::Sigma, "floats");
        assert_eq!(Icon::for_kind(ColumnKind::Text), Icon::Type, "text");
        assert_eq!(Icon::for_kind(ColumnKind::Boolean), Icon::Toggle, "bool");
        assert_eq!(Icon::for_kind(ColumnKind::Temporal), Icon::Calendar, "time");
        assert_eq!(Icon::for_kind(ColumnKind::Other), Icon::Binary, "other");
        assert_eq!(
            Icon::for_file(Some(Format::Parquet)),
            Icon::Database,
            "parquet"
        );
        assert_eq!(
            Icon::for_file(Some(Format::Csv)),
            Icon::FileSpreadsheet,
            "csv"
        );
        assert_eq!(Icon::for_file(Some(Format::Json)), Icon::FileBraces, "json");
        assert_eq!(Icon::for_file(None), Icon::File, "unknown");
    }
}
