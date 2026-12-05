// SPDX-License-Identifier: Apache-2.0
//! Repository automation. Run `cargo xtask help`.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context as _, Result, bail};

mod icons;
mod package;

const HELP: &str = "\
cargo xtask <COMMAND>

COMMANDS:
    lint-policy    Check SPDX headers, the unsafe-code policy and UI typography rules
    coverage       Run tests under llvm-cov and enforce per-crate thresholds
    budgets        Time the data paths and the editor; enforce .config/budgets.toml
    icons          Render assets/logo/dataworks.svg into assets/icons (--check: verify)
    package        Build a release and wrap it for this OS into target/dist
                   (--target <TRIPLE>, --label <NAME>, --skip-build)
    ci             lint-policy + fmt + clippy + tests + coverage (what CI runs)
";

/// The only crate allowed to relax `#![forbid(unsafe_code)]`.
const UNSAFE_ALLOWED: &str = "dataworks-platform";

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_default();
    let result = match cmd.as_str() {
        "lint-policy" => lint_policy(&root()),
        "coverage" => coverage(&root()),
        "budgets" => budgets(&root()),
        "icons" => icons::icons(&root(), std::env::args().any(|a| a == "--check")),
        "package" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            package::package(&root(), &args)
        }
        "ci" => ci(&root()),
        _ => {
            let _ignored = std::io::stdout().write_all(HELP.as_bytes());
            return if cmd.is_empty() || cmd == "help" {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            };
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ignored = writeln!(std::io::stderr(), "xtask: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn say(msg: &str) {
    let _ignored = writeln!(std::io::stdout(), "{msg}");
}

fn run(root: &Path, program: &str, args: &[&str]) -> Result<()> {
    say(&format!("$ {program} {}", args.join(" ")));
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .status()
        .with_context(|| format!("running {program}"))?;
    if !status.success() {
        bail!("{program} {} failed with {status}", args.join(" "));
    }
    Ok(())
}

fn ci(root: &Path) -> Result<()> {
    lint_policy(root)?;
    run(root, "cargo", &["fmt", "--all", "--check"])?;
    run(
        root,
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    coverage(root)
}

/// Builds the workspace as the tests do (so nothing rebuilds) and checks
/// the performance budgets.
fn budgets(root: &Path) -> Result<()> {
    run(
        root,
        "cargo",
        &["build", "--workspace", "--all-targets", "--locked"],
    )?;
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let bin = target
        .join("debug")
        .join(format!("budgets{}", std::env::consts::EXE_SUFFIX));
    run(
        root,
        &bin.to_string_lossy(),
        &[&root.join(".config/budgets.toml").to_string_lossy()],
    )
}

// ---------------------------------------------------------------- policy

fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        if p.is_dir() {
            source_files(&p, out);
        } else if matches!(
            p.extension().and_then(|x| x.to_str()),
            Some("rs" | "toml" | "yml" | "yaml")
        ) {
            out.push(p);
        }
    }
}

/// Every source file carries an SPDX header; every crate root forbids
/// `unsafe` except the quarantined platform crate.
fn lint_policy(root: &Path) -> Result<()> {
    let mut files = Vec::new();
    for dir in ["crates", "xtask", ".github", ".config", ".cargo"] {
        source_files(&root.join(dir), &mut files);
    }
    for f in [
        "Cargo.toml",
        "rust-toolchain.toml",
        "rustfmt.toml",
        "clippy.toml",
        "deny.toml",
        "typos.toml",
    ] {
        files.push(root.join(f));
    }
    let mut problems = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?;
        let head: String = text.lines().take(3).collect::<Vec<_>>().join("\n");
        if !head.contains("SPDX-License-Identifier: Apache-2.0") {
            problems.push(format!(
                "{}: missing `SPDX-License-Identifier: Apache-2.0` header",
                rel(root, f)
            ));
        }
        problems.extend(ui_text_problems(&rel(root, f), &text));
    }
    let crates = fs::read_dir(root.join("crates")).context("listing crates")?;
    for c in crates.flatten() {
        let name = c.file_name().to_string_lossy().into_owned();
        for entry in ["src/lib.rs", "src/main.rs"] {
            let p = c.path().join(entry);
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let forbids = text.contains("#![forbid(unsafe_code)]");
            if name != UNSAFE_ALLOWED && !forbids {
                problems.push(format!(
                    "{}: crate root must contain #![forbid(unsafe_code)]",
                    rel(root, &p)
                ));
            }
        }
    }
    if problems.is_empty() {
        say(&format!("lint-policy: {} files OK", files.len()));
        Ok(())
    } else {
        bail!("policy violations:\n  {}", problems.join("\n  "))
    }
}

/// Interface typography rules: view code takes font sizes from the type
/// scale (`fonts::BODY`, `fonts::SMALL` or a named constant), and user-facing
/// text uses plain wording: no `·` separators, no dashes between clauses and
/// no sentences joined with semicolons.
fn ui_text_problems(path: &str, text: &str) -> Vec<String> {
    let path = path.replace('\\', "/");
    let ui =
        path.starts_with("crates/dataworks/src/") || path.starts_with("crates/dataworks-ui/src/");
    let view = path.starts_with("crates/dataworks/src/view/");
    let mut out = Vec::new();
    if !ui {
        return out;
    }
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        if line.contains('\u{b7}') {
            out.push(format!(
                "{path}:{}: `·` separator in UI text; use plain wording",
                i + 1
            ));
        }
        for lit in literals(line) {
            if lit.contains(['\u{2014}', '\u{2013}']) {
                out.push(format!(
                    "{path}:{}: dash in UI text; use a period, comma or hyphen",
                    i + 1
                ));
            }
            let joined = lit
                .match_indices("; ")
                .any(|(at, m)| lit[at + m.len()..].starts_with(|c: char| c.is_ascii_lowercase()));
            if joined && !line.contains("reason =") {
                out.push(format!(
                    "{path}:{}: sentences joined with `;` in UI text; split them",
                    i + 1
                ));
            }
        }
        let literal_size = line
            .match_indices(".size(")
            .any(|(at, m)| line[at + m.len()..].starts_with(|c: char| c.is_ascii_digit()));
        if view && literal_size {
            out.push(format!(
                "{path}:{}: literal font size; use fonts::BODY, fonts::SMALL or a named constant",
                i + 1
            ));
        }
    }
    out
}

/// The contents of the string literals on one line of Rust.
fn literals(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match (start, c) {
            (Some(_), _) if escaped => escaped = false,
            (Some(_), '\\') => escaped = true,
            (Some(from), '"') => {
                out.push(&line[from..at]);
                start = None;
            }
            (None, '"') => start = Some(at + 1),
            (None, '/') if line[at..].starts_with("//") => break,
            _ => {}
        }
    }
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

// ---------------------------------------------------------------- coverage

/// Parses `.config/coverage.toml`'s `[crates]` table (`name = percent`).
fn thresholds(text: &str) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    let mut in_crates = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_crates = line == "[crates]";
            continue;
        }
        if !in_crates {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && let Ok(v) = v.trim().parse::<f64>()
        {
            out.insert(k.trim().to_owned(), v);
        }
    }
    out
}

/// Line coverage per crate from an llvm-cov JSON export.
fn per_crate(json: &serde_json::Value, root: &Path) -> BTreeMap<String, (u64, u64)> {
    let mut out: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let files = json
        .pointer("/data/0/files")
        .and_then(serde_json::Value::as_array);
    for f in files.into_iter().flatten() {
        let Some(name) = f.get("filename").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let path = Path::new(name);
        let Ok(relative) = path.strip_prefix(root.join("crates")) else {
            continue;
        };
        let Some(krate) = relative.components().next() else {
            continue;
        };
        let lines = f.pointer("/summary/lines");
        let count = lines
            .and_then(|l| l.get("count"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let covered = lines
            .and_then(|l| l.get("covered"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let e = out
            .entry(krate.as_os_str().to_string_lossy().into_owned())
            .or_default();
        e.0 += covered;
        e.1 += count;
    }
    out
}

#[allow(clippy::cast_precision_loss, reason = "line counts are far below 2^52")]
fn percent((covered, total): (u64, u64)) -> f64 {
    if total == 0 {
        100.0
    } else {
        covered as f64 * 100.0 / total as f64
    }
}

fn coverage(root: &Path) -> Result<()> {
    let out = root.join("target/coverage.json");
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).context("creating target/")?;
    }
    run(
        root,
        "cargo",
        &[
            "llvm-cov",
            "nextest",
            "--workspace",
            "--exclude",
            "xtask",
            "--json",
            "--output-path",
            out.to_str().context("non-UTF-8 path")?,
        ],
    )?;
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out)?)?;
    let want = thresholds(&fs::read_to_string(root.join(".config/coverage.toml"))?);
    let got = per_crate(&json, root);
    let mut failed = Vec::new();
    say("\ncrate                      lines     coverage   minimum");
    for (krate, min) in &want {
        let stats = got.get(krate).copied().unwrap_or((0, 0));
        let pct = percent(stats);
        let mark = if pct + 1e-9 >= *min { "ok " } else { "LOW" };
        say(&format!(
            "{krate:<26} {:>6}    {pct:>6.2}%   {min:>6.2}%  {mark}",
            stats.1
        ));
        if pct + 1e-9 < *min {
            failed.push(format!("{krate}: {pct:.2}% < {min:.2}%"));
        }
    }
    for krate in got.keys().filter(|k| !want.contains_key(*k)) {
        failed.push(format!("{krate}: no threshold in .config/coverage.toml"));
    }
    if failed.is_empty() {
        Ok(())
    } else {
        bail!("coverage gate failed:\n  {}", failed.join("\n  "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_thresholds() {
        let t = thresholds("# c\n[other]\nx = 1\n[crates]\na = 90.0 # note\nb=70\nbad = nope\n");
        assert_eq!(t.len(), 2, "only [crates] numeric entries");
        assert!((t["a"] - 90.0).abs() < f64::EPSILON, "a");
        assert!((t["b"] - 70.0).abs() < f64::EPSILON, "b");
    }

    #[test]
    fn aggregates_per_crate() {
        let root = Path::new("/repo");
        let json = serde_json::json!({"data": [{"files": [
            {"filename": "/repo/crates/a/src/lib.rs", "summary": {"lines": {"count": 10, "covered": 9}}},
            {"filename": "/repo/crates/a/src/x.rs", "summary": {"lines": {"count": 10, "covered": 10}}},
            {"filename": "/elsewhere/dep.rs", "summary": {"lines": {"count": 5, "covered": 0}}},
        ]}]});
        let got = per_crate(&json, root);
        assert_eq!(got.len(), 1, "foreign files ignored");
        assert_eq!(got["a"], (19, 20), "summed");
        assert!((percent(got["a"]) - 95.0).abs() < 1e-9, "percent");
        assert!(
            (percent((0, 0)) - 100.0).abs() < f64::EPSILON,
            "empty crate"
        );
    }

    #[test]
    fn ui_typography_rules() {
        let view = "crates/dataworks/src/view/x.rs";
        assert!(
            ui_text_problems(view, "text(a).size(fonts::BODY)").is_empty(),
            "scale"
        );
        assert_eq!(
            ui_text_problems(view, "text(a).size(12.5)").len(),
            1,
            "literal"
        );
        assert_eq!(
            ui_text_problems(view, "\"a \u{b7} b\"").len(),
            1,
            "separator"
        );
        assert!(
            ui_text_problems(view, "// a \u{b7} b, .size(3.0)").is_empty(),
            "comments"
        );
        assert!(
            ui_text_problems("crates/dataworks-ui/src/grid.rs", "size(12.5)").is_empty(),
            "literal sizes allowed outside views"
        );
        assert_eq!(
            ui_text_problems("crates\\dataworks-ui\\src\\a.rs", "\"\u{b7}\"").len(),
            1,
            "windows paths"
        );
        assert!(
            ui_text_problems("docs/a.md", "\u{b7}").is_empty(),
            "docs exempt"
        );
        assert_eq!(
            ui_text_problems(view, "f(\"a \u{2014} b\")").len(),
            1,
            "dash"
        );
        assert!(
            ui_text_problems(view, "f(x); // a \u{2014} b").is_empty(),
            "dash in a trailing comment"
        );
        assert_eq!(
            ui_text_problems(view, "\"saved; try again\"").len(),
            1,
            "semicolon"
        );
        assert!(
            ui_text_problems(view, "\"SELECT 1; DROP x\"; let a = b; c").is_empty(),
            "SQL and code"
        );
        assert!(
            ui_text_problems(view, "#[allow(x, reason = \"a; b\")]").is_empty(),
            "lint reasons"
        );
    }

    #[test]
    fn finds_string_literals() {
        assert_eq!(literals(r#"f("a", "b\"c") // "d""#), ["a", r#"b\"c"#]);
        assert!(literals("no strings").is_empty(), "none");
    }

    #[test]
    fn repository_satisfies_policy() {
        lint_policy(&root()).unwrap();
    }
}
