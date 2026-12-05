// SPDX-License-Identifier: Apache-2.0
//! Crash reports.
//!
//! A panic hook writes a report (version, OS, the panic message, where it
//! happened and a backtrace) to `<config>/crashes/` before the process
//! ends. Nothing leaves the machine on its own: the next launch says a
//! report is waiting, and Help › Report a Problem opens a GitHub issue
//! prefilled with it, for the user to read and send.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// This build's version.
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The commit release builds are made from (set by CI).
pub(crate) const COMMIT: Option<&str> = option_env!("DATAWORKS_COMMIT");
/// Where issues are filed.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Longest issue link to open: browsers and GitHub cut longer ones.
const MAX_URL: usize = 7_000;
/// Name of the file holding the newest report already announced.
const SEEN: &str = "seen";

/// One line saying which build runs where, e.g.
/// `DataWorks 0.1.0 (1a2b3c4) on linux x86_64`.
pub(crate) fn build_line() -> String {
    let commit = COMMIT.map(|c| format!(" ({})", &c[..c.len().min(7)]));
    format!(
        "DataWorks {VERSION}{} on {} {}",
        commit.unwrap_or_default(),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// The version for people, e.g. `Version 0.1.0 (1a2b3c4), Linux x86_64`.
pub(crate) fn version_line() -> String {
    let commit = COMMIT.map(|c| format!(" ({})", &c[..c.len().min(7)]));
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    format!(
        "Version {VERSION}{}, {os} {}",
        commit.unwrap_or_default(),
        std::env::consts::ARCH
    )
}

/// Makes panics write a report into `dir`, after the default hook prints
/// the panic as usual.
pub(crate) fn install(dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let message = info.payload_as_str().unwrap_or("(no message)");
        let place = info
            .location()
            .map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        let thread = std::thread::current();
        let text = report(
            message,
            &place,
            thread.name().unwrap_or("unnamed"),
            &std::backtrace::Backtrace::force_capture().to_string(),
        );
        // Nothing more can be done if the disk refuses it.
        let _ignored = save(&dir, &text);
    }));
}

/// The text of a report.
fn report(message: &str, place: &str, thread: &str, backtrace: &str) -> String {
    let mut out = format!("{}\n\nThread '{thread}' panicked", build_line());
    if !place.is_empty() {
        let _ = write!(out, " at {place}");
    }
    let _ = write!(out, ":\n{message}\n\nBacktrace:\n{backtrace}");
    out
}

/// Writes `text` as a new report in `dir`, named by the time so names sort
/// oldest first.
fn save(dir: &Path, text: &str) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let path = dir.join(format!(
        "crash-{:012}-{:09}.txt",
        now.as_secs(),
        now.subsec_nanos()
    ));
    fs::write(&path, text)?;
    Ok(path)
}

/// The reports in `dir`, newest first.
pub(crate) fn reports(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "txt")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("crash-"))
        })
        .collect();
    found.sort_unstable_by(|a, b| b.cmp(a));
    found
}

/// When the report at `path` was written, as `2026-12-05 17:58 UTC`.
pub(crate) fn written(path: &Path) -> Option<String> {
    let name = path.file_stem()?.to_str()?;
    let secs: i64 = name
        .strip_prefix("crash-")?
        .split('-')
        .next()?
        .parse()
        .ok()?;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Some(format!(
        "{year}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3_600,
        rest % 3_600 / 60
    ))
}

/// The newest report not announced yet, if any; it and every older one
/// count as announced from now on.
pub(crate) fn take_unseen(dir: &Path) -> Option<PathBuf> {
    let newest = reports(dir).into_iter().next()?;
    let name = newest.file_name()?.to_string_lossy().into_owned();
    let seen = fs::read_to_string(dir.join(SEEN)).unwrap_or_default();
    if name.as_str() <= seen.trim() {
        return None;
    }
    let _ignored = fs::write(dir.join(SEEN), &name);
    Some(newest)
}

/// A link to a new GitHub issue, prefilled with this build and, for a
/// crash, its report (cut to fit a link).
pub(crate) fn issue_url(crash: Option<&str>) -> String {
    let title = crash.map_or_else(String::new, |text| {
        let message = text
            .split_once("panicked")
            .and_then(|(_, rest)| rest.lines().nth(1))
            .unwrap_or("a crash");
        format!("Crash: {}", message.chars().take(80).collect::<String>())
    });
    let mut body = format!(
        "### What happened?\n\n<!-- What were you doing? What did you expect? -->\n\n\
         ### Environment\n\n{}\n",
        build_line()
    );
    let base = format!(
        "{REPOSITORY}/issues/new?labels={}&title={}&body=",
        if crash.is_some() { "crash" } else { "bug" },
        encode(&title)
    );
    let mut url = base.clone() + &encode(&body);
    if let Some(text) = crash {
        body.push_str("\n### Crash report\n\n```text\n");
        // Room for the closing fence and the mark of a cut.
        let tail = encode("…\n```\n").len();
        for line in text.lines() {
            let next = format!("{line}\n");
            if base.len() + encode(&body).len() + encode(&next).len() + tail > MAX_URL {
                body.push_str("…\n");
                break;
            }
            body.push_str(&next);
        }
        body.push_str("```\n");
        url = base + &encode(&body);
    }
    url
}

/// Percent-encodes `text` for a query value.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_version_and_system() {
        let v = version_line();
        assert!(v.starts_with(&format!("Version {VERSION}")), "{v}");
        assert!(v.ends_with(std::env::consts::ARCH), "{v}");
        assert!(!v.contains("DataWorks"), "the name is shown above it");
    }

    #[test]
    fn writes_a_report_when_a_thread_panics() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("crashes");
        install(dir.clone());
        let joined = std::thread::Builder::new()
            .name("worker".into())
            .spawn(|| std::panic::panic_any("disk on fire"))
            .unwrap()
            .join();
        drop(std::panic::take_hook());
        assert!(joined.is_err(), "it panicked");
        let found = reports(&dir);
        assert_eq!(found.len(), 1, "one report");
        let text = fs::read_to_string(&found[0]).unwrap();
        assert!(text.starts_with("DataWorks "), "the build: {text}");
        assert!(
            text.contains("Thread 'worker' panicked at crates") && text.contains("crash.rs:"),
            "where: {text}"
        );
        assert!(text.contains("disk on fire\n\nBacktrace:\n"), "what");
    }

    #[test]
    fn announces_each_crash_once() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(take_unseen(d.path()), None, "no folder yet");
        let first = save(d.path(), "one").unwrap();
        fs::write(d.path().join("notes.md"), "not a report").unwrap();
        assert_eq!(take_unseen(d.path()), Some(first.clone()), "new");
        assert_eq!(take_unseen(d.path()), None, "already announced");
        let second = save(d.path(), "two").unwrap();
        assert_eq!(reports(d.path()), [second.clone(), first], "newest first");
        assert_eq!(take_unseen(d.path()), Some(second), "the next one");
    }

    #[test]
    fn prefills_issues() {
        let bug = issue_url(None);
        assert!(
            bug.starts_with(
                "https://github.com/collide2954/dataworks/issues/new?labels=bug&title=&body="
            ),
            "{bug}"
        );
        assert!(bug.contains(&encode(&build_line())), "the build");
        let text = report(
            "index out of bounds & more",
            "src/a.rs:3",
            "main",
            "0: f\n1: g",
        );
        let crash = issue_url(Some(&text));
        assert!(
            crash.contains("labels=crash&title=Crash%3A%20index%20out%20of%20bounds%20%26%20more&"),
            "{crash}"
        );
        assert!(crash.contains(&encode("```text\n")), "the report");
        assert!(
            crash.ends_with(&encode("1: g\n```\n")),
            "all of it: {crash}"
        );
        let huge = report("boom", "", "main", &"frame\n".repeat(5_000));
        let cut = issue_url(Some(&huge));
        assert!(cut.len() <= MAX_URL, "fits: {}", cut.len());
        assert!(cut.ends_with(&encode("…\n```\n")), "cut short");
        assert!(
            issue_url(Some("no panic here")).contains("Crash%3A%20a%20crash"),
            "fallback title"
        );
    }

    #[test]
    fn dates_reports() {
        let at = |name: &str| written(Path::new(name));
        assert_eq!(
            at("crash-000000000000-000000000.txt").as_deref(),
            Some("1970-01-01 00:00 UTC"),
            "epoch"
        );
        assert_eq!(
            at("crash-001796493480-000000001.txt").as_deref(),
            Some("2026-12-05 17:58 UTC"),
            "today"
        );
        assert_eq!(
            at("crash-000951782400-0.txt").as_deref(),
            Some("2000-02-29 00:00 UTC"),
            "leap day"
        );
        assert_eq!(at("notes.txt"), None, "not a report");
    }

    #[test]
    fn encodes_query_values() {
        assert_eq!(
            encode("a b&c=d/é~"),
            "a%20b%26c%3Dd%2F%C3%A9~",
            "reserved and UTF-8"
        );
    }
}
