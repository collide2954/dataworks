// SPDX-License-Identifier: Apache-2.0
//! User settings in `settings.toml`, and color themes: four built in plus
//! any `themes/*.toml` the user adds. Both live in the user config folder
//! (see [`dataworks_platform::config_dir`]).
//!
//! A user theme starts from a built-in one and overrides colors by token
//! name:
//!
//! ```toml
//! name = "Midnight"
//! base = "dark"            # dark | light | high-contrast-dark | high-contrast-light
//!
//! [colors]
//! accent = "#C678DD"
//! bg_base = "#16161E"
//! ```

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use dataworks_ui::{Tokens, contrast};
use iced::Color;

/// The settings file inside the config folder.
pub(crate) const FILE: &str = "settings.toml";
/// The folder of user themes inside the config folder.
pub(crate) const THEMES: &str = "themes";

/// Whether interface animations play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Motion {
    /// Follow the operating system's reduce-motion preference.
    #[default]
    System,
    /// Always reduce motion: changes happen instantly.
    Reduced,
    /// Always animate.
    Full,
}

impl Motion {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Reduced, Self::Full];

    const fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Reduced => "on",
            Self::Full => "off",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// The choice as the settings dialog names it.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::System => "Follow system",
            Self::Reduced => "On",
            Self::Full => "Off",
        }
    }

    /// Whether motion is reduced, given what the OS asked for (if known).
    pub(crate) fn is_reduced(self, os: Option<bool>) -> bool {
        match self {
            Self::System => os.unwrap_or(false),
            Self::Reduced => true,
            Self::Full => false,
        }
    }
}

/// Everything in `settings.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    /// The id of the color theme.
    pub theme: String,
    /// Reduced motion.
    pub motion: Motion,
    /// Cards that show what a file or tab holds when the pointer rests on
    /// it.
    pub previews: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: DARK.to_owned(),
            motion: Motion::default(),
            previews: true,
        }
    }
}

impl Settings {
    /// Reads the settings in `dir`. A missing file gives the defaults;
    /// values that are missing or invalid keep theirs.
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
        let appearance = table.get("appearance").and_then(toml::Value::as_table);
        let get = |key: &str| appearance?.get(key)?.as_str();
        if let Some(theme) = get("theme").filter(|t| !t.trim().is_empty()) {
            theme.clone_into(&mut out.theme);
        }
        if let Some(motion) = get("reduced_motion").and_then(Motion::from_id) {
            out.motion = motion;
        }
        if let Some(previews) = appearance
            .and_then(|a| a.get("hover_previews"))
            .and_then(toml::Value::as_bool)
        {
            out.previews = previews;
        }
        Ok(out)
    }

    /// The settings as TOML.
    pub(crate) fn to_toml(&self) -> String {
        format!(
            "# DataWorks settings. Edit here or in Settings (Ctrl+Alt+S).\n\
             \n\
             [appearance]\n\
             theme = {}\n\
             # system | on | off\n\
             reduced_motion = \"{}\"\n\
             # Cards that show what a file or tab holds when the pointer rests on it\n\
             hover_previews = {}\n",
            quoted(&self.theme),
            self.motion.id(),
            self.previews,
        )
    }

    /// Writes the settings into `dir`, creating it.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(FILE);
        fs::write(&path, self.to_toml()).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// `s` as a TOML basic string.
pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _infallible = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const DARK: &str = "dark";
const LIGHT: &str = "light";

/// A color theme.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Theme {
    /// Stable id: `settings.toml` stores it. A user theme's id is its file
    /// name without `.toml`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// The colors.
    pub tokens: Tokens,
    /// Whether the theme came from the user's themes folder.
    pub user: bool,
}

/// The built-in themes, dark first.
pub(crate) fn built_in() -> Vec<Theme> {
    [
        (DARK, "Dark", Tokens::DARK),
        (LIGHT, "Light", Tokens::LIGHT),
        (
            "high-contrast-dark",
            "High Contrast Dark",
            Tokens::HIGH_CONTRAST_DARK,
        ),
        (
            "high-contrast-light",
            "High Contrast Light",
            Tokens::HIGH_CONTRAST_LIGHT,
        ),
    ]
    .into_iter()
    .map(|(id, name, tokens)| Theme {
        id: id.to_owned(),
        name: name.to_owned(),
        tokens,
        user: false,
    })
    .collect()
}

/// The built-in themes followed by the user's, sorted by name, and a
/// message for each user theme that could not be read.
pub(crate) fn themes(config: Option<&Path>) -> (Vec<Theme>, Vec<String>) {
    let mut all = built_in();
    let mut errors = Vec::new();
    let Some(entries) = config.and_then(|c| fs::read_dir(c.join(THEMES)).ok()) else {
        return (all, errors);
    };
    let mut user: Vec<Theme> = Vec::new();
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let id = path
            .file_stem()
            .map_or_default(|s| s.to_string_lossy().into_owned());
        let read = fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|text| parse_theme(&id, &text, &all)) {
            Ok(theme) => {
                errors.extend(
                    hard_to_read(&theme.tokens)
                        .into_iter()
                        .map(|p| format!("Theme {}: {p}", path.display())),
                );
                user.push(theme);
            }
            Err(e) => errors.push(format!("Theme {} not loaded: {e}", path.display())),
        }
    }
    user.sort_by_cached_key(|t| t.name.to_lowercase());
    all.extend(user);
    (all, errors)
}

/// Reads a user theme with id `id` from TOML, starting from one of `bases`.
fn parse_theme(id: &str, text: &str, bases: &[Theme]) -> Result<Theme, String> {
    if bases.iter().any(|b| b.id == id) {
        return Err(format!(
            "\"{id}\" is the name of a built-in theme. Rename the file."
        ));
    }
    let table: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    let base_id = table
        .get("base")
        .and_then(toml::Value::as_str)
        .unwrap_or(DARK);
    let base = bases
        .iter()
        .find(|b| b.id == base_id && !b.user)
        .ok_or_else(|| format!("unknown base theme \"{base_id}\""))?;
    let mut tokens = base.tokens;
    let colors = table.get("colors").and_then(toml::Value::as_table);
    let mut soft_given = false;
    for (key, value) in colors.into_iter().flatten() {
        let hex = value.as_str().unwrap_or_default();
        let color =
            parse_color(hex).ok_or_else(|| format!("{key}: \"{hex}\" is not a #RRGGBB color"))?;
        let slot = token(&mut tokens, key).ok_or_else(|| format!("unknown color \"{key}\""))?;
        *slot = color;
        soft_given |= key == "accent_soft";
    }
    if !soft_given {
        tokens.accent_soft = Color {
            a: base.tokens.accent_soft.a,
            ..tokens.accent
        };
    }
    let name = table
        .get("name")
        .and_then(toml::Value::as_str)
        .unwrap_or(id)
        .to_owned();
    Ok(Theme {
        id: id.to_owned(),
        name,
        tokens,
        user: true,
    })
}

/// Text colors that fall short of WCAG AA contrast on the surfaces they
/// sit on: 4.5:1 for text, 3:1 for secondary text and the accent.
fn hard_to_read(t: &Tokens) -> Vec<String> {
    let surfaces = [
        ("bg_base", t.bg_base),
        ("bg_panel", t.bg_panel),
        ("bg_raised", t.bg_raised),
    ];
    let checks = [
        ("text", t.text, 4.5),
        ("text_dim", t.text_dim, 3.0),
        ("accent", t.accent, 3.0),
    ];
    let mut out = Vec::new();
    for (name, color, needed) in checks {
        for (surface, bg) in surfaces {
            let ratio = contrast(color, bg);
            if ratio < needed {
                out.push(format!(
                    "{name} on {surface} has contrast {ratio:.1}:1, below the {needed}:1 WCAG AA needs"
                ));
            }
        }
    }
    out
}

/// The color token named `key`.
fn token<'a>(t: &'a mut Tokens, key: &str) -> Option<&'a mut Color> {
    Some(match key {
        "bg_canvas" => &mut t.bg_canvas,
        "bg_base" => &mut t.bg_base,
        "bg_panel" => &mut t.bg_panel,
        "bg_raised" => &mut t.bg_raised,
        "bg_hover" => &mut t.bg_hover,
        "bg_stripe" => &mut t.bg_stripe,
        "border" => &mut t.border,
        "text" => &mut t.text,
        "text_dim" => &mut t.text_dim,
        "text_faint" => &mut t.text_faint,
        "accent" => &mut t.accent,
        "accent_soft" => &mut t.accent_soft,
        "success" => &mut t.success,
        "warning" => &mut t.warning,
        "danger" => &mut t.danger,
        _ => return None,
    })
}

/// Parses `#RRGGBB` or `#RRGGBBAA`.
fn parse_color(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    let alpha = if hex.len() == 8 { byte(6)? } else { 255 };
    Some(Color::from_rgba8(
        byte(0)?,
        byte(2)?,
        byte(4)?,
        f32::from(alpha) / 255.0,
    ))
}

/// The theme with `id`, or the first (built-in dark) if there is none.
pub(crate) fn find<'a>(themes: &'a [Theme], id: &str) -> Option<&'a Theme> {
    themes
        .iter()
        .find(|t| t.id == id)
        .or_else(|| themes.first())
}

/// The id of the other appearance's plain built-in theme, for the quick
/// light/dark switch.
pub(crate) fn toggled(tokens: &Tokens) -> &'static str {
    match tokens.appearance {
        dataworks_ui::Appearance::Dark => LIGHT,
        dataworks_ui::Appearance::Light => DARK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_ui::Appearance;

    #[test]
    fn settings_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("cfg");
        assert_eq!(Settings::load(&dir), Ok(Settings::default()), "defaults");
        let s = Settings {
            theme: "my \"theme\" \\ \u{1}".into(),
            motion: Motion::Reduced,
            previews: false,
        };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), Ok(s.clone()), "saved and loaded");
        assert!(s.to_toml().contains("reduced_motion = \"on\""), "ids");
        let parsed =
            Settings::parse("[appearance]\ntheme = \"\"\nreduced_motion = \"sometimes\"\n")
                .unwrap();
        assert_eq!(parsed, Settings::default(), "invalid values keep defaults");
        assert!(Settings::parse("[appearance").is_err(), "invalid TOML");
        fs::write(dir.join(FILE), "[[").unwrap();
        assert!(
            Settings::load(&dir).unwrap_err().contains(FILE),
            "names the file"
        );
        // A folder where the file should be cannot be read on any OS.
        let unreadable = d.path().join("unreadable");
        fs::create_dir_all(unreadable.join(FILE)).unwrap();
        assert!(Settings::load(&unreadable).is_err(), "unreadable");
        let blocked = d.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(s.save(&blocked).is_err(), "folder is a file");
    }

    #[test]
    fn motion_choices() {
        assert!(
            !Motion::System.is_reduced(None),
            "animate when the OS is silent"
        );
        assert!(Motion::System.is_reduced(Some(true)), "follow the OS");
        assert!(Motion::Reduced.is_reduced(Some(false)), "forced on");
        assert!(!Motion::Full.is_reduced(Some(true)), "forced off");
        for m in Motion::ALL {
            assert_eq!(Motion::from_id(m.id()), Some(m), "{m:?} round trips");
            assert!(!m.label().is_empty(), "labelled");
        }
    }

    #[test]
    fn user_themes_override_a_base() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join(THEMES);
        fs::create_dir_all(&dir).unwrap();
        let theme = "name = \"Midnight\"\nbase = \"light\"\n[colors]\naccent = \"#B35F00\"\nbg_base = \"#F0F0F080\"\n";
        fs::write(dir.join("midnight.toml"), theme).unwrap();
        fs::write(dir.join("bare.toml"), "").unwrap();
        fs::write(dir.join("broken.toml"), "[colors]\naccent = \"orange\"\n").unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let (all, errors) = themes(Some(d.path()));
        let ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "dark",
                "light",
                "high-contrast-dark",
                "high-contrast-light",
                "bare",
                "midnight"
            ],
            "built-ins, then user themes by name"
        );
        let m = find(&all, "midnight").unwrap();
        assert!(m.user && m.name == "Midnight", "named user theme");
        assert_eq!(m.tokens.appearance, Appearance::Light, "from its base");
        assert_eq!(
            m.tokens.accent,
            Color::from_rgb8(0xB3, 0x5F, 0x00),
            "accent"
        );
        assert!((m.tokens.bg_base.a - 128.0 / 255.0).abs() < 1e-6, "alpha");
        assert_eq!(
            m.tokens.accent_soft,
            Color {
                a: Tokens::LIGHT.accent_soft.a,
                ..m.tokens.accent
            },
            "soft accent follows the accent"
        );
        assert_eq!(
            find(&all, "bare").unwrap().tokens,
            Tokens::DARK,
            "dark by default"
        );
        assert_eq!(errors.len(), 1, "one broken theme: {errors:?}");
        assert!(
            errors[0].contains("broken.toml") && errors[0].contains("orange"),
            "{errors:?}"
        );
        assert_eq!(find(&all, "gone").unwrap().id, "dark", "missing falls back");
        assert_eq!(themes(None).0.len(), 4, "no config folder");
    }

    #[test]
    fn rejects_bad_themes() {
        let bases = built_in();
        let err = |id: &str, text: &str| parse_theme(id, text, &bases).unwrap_err();
        assert!(err("dark", "").contains("built-in"), "shadowing a built-in");
        assert!(err("x", "base = \"neon\"").contains("neon"), "unknown base");
        assert!(
            err("x", "[colors]\nglow = \"#000000\"").contains("glow"),
            "unknown token"
        );
        assert!(
            err("x", "[colors]\ntext = 3").contains("text"),
            "not a string"
        );
        assert!(
            err("x", "[[").contains("expected"),
            "invalid TOML: {}",
            err("x", "[[")
        );
        let soft = parse_theme("x", "[colors]\naccent_soft = \"#00000000\"", &bases).unwrap();
        assert_eq!(
            soft.tokens.accent_soft,
            Color::TRANSPARENT,
            "explicit soft accent"
        );
        for bad in ["000000", "#00000", "#GGGGGG", "#0000000"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
        let mut t = Tokens::DARK;
        for key in [
            "bg_canvas",
            "bg_base",
            "bg_panel",
            "bg_raised",
            "bg_hover",
            "bg_stripe",
            "border",
            "text",
            "text_dim",
            "text_faint",
            "accent",
            "accent_soft",
            "success",
            "warning",
            "danger",
        ] {
            assert!(token(&mut t, key).is_some(), "{key}");
        }
        assert_eq!(toggled(&Tokens::DARK), "light", "dark to light");
        for theme in built_in() {
            assert_eq!(
                hard_to_read(&theme.tokens),
                Vec::<String>::new(),
                "{}",
                theme.id
            );
        }
        let mut grey = Tokens::DARK;
        grey.text = grey.bg_panel;
        let problems = hard_to_read(&grey);
        assert_eq!(problems.len(), 3, "text on every surface: {problems:?}");
        assert!(problems[0].contains("text on bg_base"), "{problems:?}");
        assert_eq!(
            toggled(&Tokens::HIGH_CONTRAST_LIGHT),
            "dark",
            "light to dark"
        );
    }
}
