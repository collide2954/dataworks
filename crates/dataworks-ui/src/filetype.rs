// SPDX-License-Identifier: Apache-2.0
//! File-type icons, drawn for DataWorks in the manner of the JetBrains New
//! UI: a 16-unit page outline or mark with colored accents, one for each
//! kind of file a data project holds besides its data.
//!
//! Each icon is a small SVG with the colors of the appearance filled in,
//! parsed once and shared.

use std::path::Path;
use std::sync::LazyLock;

use iced::widget::{Svg, svg};

use crate::theme::Appearance;

/// A kind of file with its own icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileType {
    /// Python source.
    Python,
    /// R source.
    R,
    /// A SQL script.
    Sql,
    /// A SQL console.
    Console,
    /// Markdown.
    Markdown,
    /// Settings: TOML, YAML, INI and JSON.
    Config,
    /// A lock file.
    Lock,
    /// Plain text and logs.
    Text,
    /// Anything else.
    Other,
}

/// Every type, in the order of [`SHAPES`].
const ALL: [FileType; 9] = [
    FileType::Python,
    FileType::R,
    FileType::Sql,
    FileType::Console,
    FileType::Markdown,
    FileType::Config,
    FileType::Lock,
    FileType::Text,
    FileType::Other,
];

/// The page outline most icons start from: a sheet with a folded corner.
const PAGE: &str = r#"<path d="M3.5 1.5h6l3 3v9.5a.5.5 0 0 1-.5.5h-8.5a.5.5 0 0 1-.5-.5v-12a.5.5 0 0 1 .5-.5z" fill="none" stroke="{line}"/><path d="M9.5 1.5v3h3" fill="none" stroke="{line}"/>"#;

/// The shapes of each type, in the order of [`ALL`]. `{line}` is the
/// outline color; the rest are accents.
const SHAPES: [&str; 9] = [
    // Python: two rounded squares, blue and yellow, meeting at a corner.
    r#"<rect x="1.5" y="1.5" width="8" height="8" rx="2" fill="{blue}"/><rect x="6.5" y="6.5" width="8" height="8" rx="2" fill="{yellow}" stroke="{bg}"/><circle cx="4.25" cy="4.25" r="1" fill="{bg}"/><circle cx="11.75" cy="11.75" r="1" fill="{bg}"/>"#,
    // R: a page with a blue letter R.
    r#"{page}<rect x="0" y="6" width="10.5" height="10" fill="{bg}"/><path d="M2.5 15V8h3a2 2 0 0 1 0 4h-3M5.5 12l2.5 3" fill="none" stroke="{blue}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    // SQL: a page with a database cylinder.
    r#"{page}<rect x="0" y="6" width="10.5" height="10" fill="{bg}"/><path d="M1.5 8.25c0-.97 1.57-1.75 3.5-1.75s3.5.78 3.5 1.75v5.5c0 .97-1.57 1.75-3.5 1.75s-3.5-.78-3.5-1.75z" fill="{blue_soft}" stroke="{blue}"/><path d="M1.5 8.25c0 .97 1.57 1.75 3.5 1.75s3.5-.78 3.5-1.75M1.5 11c0 .97 1.57 1.75 3.5 1.75s3.5-.78 3.5-1.75" fill="none" stroke="{blue}"/>"#,
    // Console: a window with a prompt.
    r#"<rect x="1.5" y="2.5" width="13" height="11" rx="1.5" fill="none" stroke="{line}"/><path d="M4.5 6l2 2-2 2" fill="none" stroke="{green}" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 10.5h3.5" stroke="{line}" stroke-linecap="round"/>"#,
    // Markdown: the M and down arrow in a box.
    r#"<rect x="1.5" y="3.5" width="13" height="9" rx="1.5" fill="none" stroke="{blue}"/><path d="M4 10V6l2 2 2-2v4" fill="none" stroke="{blue}" stroke-linejoin="round"/><path d="M11 6v4M9.5 8.5l1.5 1.5 1.5-1.5" fill="none" stroke="{blue}" stroke-linecap="round" stroke-linejoin="round"/>"#,
    // Settings: a page with two sliders.
    r#"{page}<path d="M5 8.5h5M5 11.5h5" stroke="{line}" stroke-linecap="round"/><circle cx="8.5" cy="8.5" r="1.25" fill="{amber}"/><circle cx="6.5" cy="11.5" r="1.25" fill="{amber}"/>"#,
    // Lock: a page with a padlock.
    r#"{page}<rect x="0" y="7" width="9.5" height="9" fill="{bg}"/><rect x="1.5" y="10.5" width="7" height="5" rx="1" fill="{amber}"/><path d="M3 10.5v-1a2 2 0 0 1 4 0v1" fill="none" stroke="{amber}"/>"#,
    // Text: a page with lines.
    r#"{page}<path d="M5 7.5h5M5 9.5h5M5 11.5h3" stroke="{line}" stroke-linecap="round"/>"#,
    // Anything else: the page alone.
    "{page}",
];

/// The colors an appearance fills in.
struct Palette {
    line: &'static str,
    bg: &'static str,
    blue: &'static str,
    blue_soft: &'static str,
    yellow: &'static str,
    green: &'static str,
    amber: &'static str,
}

const DARK: Palette = Palette {
    line: "#CED0D6",
    bg: "#2B2D30",
    blue: "#548AF7",
    blue_soft: "#25324D",
    yellow: "#F2C55C",
    green: "#5FB865",
    amber: "#E5A84B",
};

const LIGHT: Palette = Palette {
    line: "#6C707E",
    bg: "#FFFFFF",
    blue: "#3574F0",
    blue_soft: "#E7EFFD",
    yellow: "#FFAF0F",
    green: "#208A3C",
    amber: "#D88A12",
};

/// The SVG document of `shape` in `p`'s colors.
fn document(shape: &str, p: &Palette) -> String {
    let body = shape
        .replace("{page}", PAGE)
        .replace("{line}", p.line)
        .replace("{bg}", p.bg)
        .replace("{blue_soft}", p.blue_soft)
        .replace("{blue}", p.blue)
        .replace("{yellow}", p.yellow)
        .replace("{green}", p.green)
        .replace("{amber}", p.amber);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{body}</svg>"#
    )
}

/// Every icon, parsed once per appearance.
static HANDLES: LazyLock<[[svg::Handle; 9]; 2]> = LazyLock::new(|| {
    [&DARK, &LIGHT]
        .map(|p| SHAPES.map(|shape| svg::Handle::from_memory(document(shape, p).into_bytes())))
});

impl FileType {
    /// The type of the file at `path`, from its name.
    #[must_use]
    pub fn of(path: &Path) -> Self {
        let lower =
            |s: Option<&std::ffi::OsStr>| s.map_or_default(|s| s.to_string_lossy().to_lowercase());
        let name = lower(path.file_name());
        let extension = lower(path.extension());
        if extension == "lock" || name == "package-lock.json" {
            return Self::Lock;
        }
        match extension.as_str() {
            "py" | "pyi" | "pyw" => Self::Python,
            "r" => Self::R,
            "sql" => Self::Sql,
            "md" | "markdown" => Self::Markdown,
            "toml" | "yaml" | "yml" | "ini" | "cfg" | "json" | "conf" => Self::Config,
            "txt" | "log" | "rst" => Self::Text,
            _ => Self::Other,
        }
    }

    /// The icon, `size` units square, for `appearance`.
    #[must_use]
    pub fn view<'a>(self, size: f32, appearance: Appearance) -> Svg<'a> {
        let set = match appearance {
            Appearance::Dark => 0,
            Appearance::Light => 1,
        };
        let index = ALL.iter().position(|t| *t == self).unwrap_or(ALL.len() - 1);
        svg(HANDLES[set][index].clone()).width(size).height(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_files_by_name() {
        let of = |p: &str| FileType::of(Path::new(p));
        assert_eq!(of("analysis/fares.py"), FileType::Python);
        assert_eq!(of("analysis/zones.R"), FileType::R);
        assert_eq!(of("q.SQL"), FileType::Sql);
        assert_eq!(of("README.md"), FileType::Markdown);
        assert_eq!(of("pixi.toml"), FileType::Config);
        assert_eq!(of("pixi.lock"), FileType::Lock);
        assert_eq!(of("package-lock.json"), FileType::Lock);
        assert_eq!(of("notes.txt"), FileType::Text);
        assert_eq!(of("Makefile"), FileType::Other);
    }

    #[test]
    fn every_icon_is_valid_svg() {
        for p in [&DARK, &LIGHT] {
            for shape in SHAPES {
                let doc = document(shape, p);
                assert!(!doc.contains('{'), "every color filled in: {doc}");
                assert!(doc.starts_with("<svg") && doc.ends_with("</svg>"));
            }
        }
        for t in ALL {
            let _icon = t.view(16.0, Appearance::Dark);
            let _icon = t.view(16.0, Appearance::Light);
        }
        assert_eq!(ALL.len(), SHAPES.len());
    }
}
