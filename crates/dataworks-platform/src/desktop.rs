// SPDX-License-Identifier: Apache-2.0
//! Desktop preferences: where settings live and whether the user asked the
//! OS to reduce motion.
//!
//! Each OS keeps these in a different place, so every lookup is split into a
//! pure part (paths from environment variables, parsing command output) that
//! is unit-tested on every host, and a thin part that reads the real
//! environment or runs the real command.

use std::path::PathBuf;
use std::process::Command;

use crate::Platform;

/// The folder DataWorks keeps user settings and themes in:
///
/// * macOS: `~/Library/Application Support/DataWorks`
/// * Windows: `%APPDATA%\DataWorks`
/// * Linux: `$XDG_CONFIG_HOME/dataworks`, else `~/.config/dataworks`
///
/// `env` reads an environment variable. Returns `None` when the variables
/// it needs are missing or empty.
pub fn config_dir(os: Platform, env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        Platform::MacOs => Some(var("HOME")?.join("Library/Application Support/DataWorks")),
        Platform::Windows => Some(var("APPDATA")?.join("DataWorks")),
        Platform::Linux => var("XDG_CONFIG_HOME")
            .or_else(|| Some(var("HOME")?.join(".config")))
            .map(|d| d.join("dataworks")),
    }
}

/// [`config_dir`] for this process's environment.
#[must_use]
pub fn user_config_dir() -> Option<PathBuf> {
    config_dir(Platform::current(), |name| std::env::var(name).ok())
}

/// The command that reads `os`'s reduce-motion preference.
#[must_use]
pub const fn reduced_motion_query(os: Platform) -> (&'static str, &'static [&'static str]) {
    match os {
        Platform::MacOs => (
            "defaults",
            &["read", "com.apple.universalaccess", "reduceMotion"],
        ),
        Platform::Windows => (
            "reg",
            &[
                "query",
                r"HKCU\Control Panel\Desktop\WindowMetrics",
                "/v",
                "MinAnimate",
            ],
        ),
        Platform::Linux => (
            "gsettings",
            &["get", "org.gnome.desktop.interface", "enable-animations"],
        ),
    }
}

/// Whether the output of [`reduced_motion_query`] asks for reduced motion.
/// `None` when the output is not understood.
#[must_use]
pub fn parse_reduced_motion(os: Platform, output: &str) -> Option<bool> {
    let last = output.split_whitespace().last()?;
    match (os, last) {
        // reduceMotion = 1; MinAnimate = "0" turns animations off.
        (Platform::MacOs, "1") | (Platform::Windows, "0") | (Platform::Linux, "false") => {
            Some(true)
        }
        (Platform::MacOs, "0") | (Platform::Windows, "1") | (Platform::Linux, "true") => {
            Some(false)
        }
        _ => None,
    }
}

/// Asks the OS whether the user wants reduced motion. Runs a short command,
/// so call it off the UI thread. `None` when the OS does not say.
#[must_use]
pub fn reduced_motion() -> Option<bool> {
    let os = Platform::current();
    let (program, args) = reduced_motion_query(os);
    let out = Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse_reduced_motion(os, &String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn config_dirs_follow_each_os() {
        let home = [
            ("HOME", "/home/ada"),
            ("APPDATA", r"C:\Users\ada\AppData\Roaming"),
        ];
        assert_eq!(
            config_dir(Platform::MacOs, env(&home)),
            Some("/home/ada/Library/Application Support/DataWorks".into()),
            "macOS"
        );
        assert_eq!(
            config_dir(Platform::Windows, env(&home)),
            Some(PathBuf::from(r"C:\Users\ada\AppData\Roaming").join("DataWorks")),
            "Windows"
        );
        assert_eq!(
            config_dir(Platform::Linux, env(&home)),
            Some("/home/ada/.config/dataworks".into()),
            "Linux default"
        );
        let xdg = [("HOME", "/home/ada"), ("XDG_CONFIG_HOME", "/cfg")];
        assert_eq!(
            config_dir(Platform::Linux, env(&xdg)),
            Some("/cfg/dataworks".into()),
            "XDG override"
        );
        let empty = [("HOME", ""), ("XDG_CONFIG_HOME", "")];
        for os in Platform::ALL {
            assert_eq!(config_dir(os, env(&empty)), None, "{os}: nothing to go on");
        }
        drop(user_config_dir());
    }

    #[test]
    fn reads_reduced_motion() {
        let cases = [
            (Platform::MacOs, "1\n", Some(true)),
            (Platform::MacOs, "0\n", Some(false)),
            (
                Platform::Windows,
                "\r\nHKEY_CURRENT_USER\\Control Panel\\Desktop\\WindowMetrics\r\n    MinAnimate    REG_SZ    0\r\n",
                Some(true),
            ),
            (
                Platform::Windows,
                "    MinAnimate    REG_SZ    1",
                Some(false),
            ),
            (Platform::Linux, "false\n", Some(true)),
            (Platform::Linux, "true\n", Some(false)),
            (Platform::Linux, "", None),
            (Platform::MacOs, "maybe", None),
        ];
        for (os, out, want) in cases {
            assert_eq!(parse_reduced_motion(os, out), want, "{os}: {out:?}");
        }
        for os in Platform::ALL {
            assert!(!reduced_motion_query(os).1.is_empty(), "{os} has a query");
        }
        // Whatever this host says, asking must not fail.
        let _ = reduced_motion();
    }
}
