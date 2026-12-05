// SPDX-License-Identifier: Apache-2.0
//! Performance budgets for the data paths a person waits on: opening a
//! large Parquet file to its first screen, paging, profiling a column,
//! and SQL over the file.
//!
//! The budgets live in `.config/budgets.toml`, in milliseconds, and may
//! only ever be lowered. Each operation runs several times on generated,
//! deterministic data; its median is checked. `cargo xtask budgets` runs
//! the check, and CI fails when an operation runs over.
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use dataworks_data::Dataset;
use dataworks_data::polars::prelude::*;
use dataworks_sql::{Engine, Outcome};

/// Rows the first screen shows, and a page holds.
const PAGE: usize = 512;

/// What `budgets.toml` asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Budgets {
    /// Rows in the generated table.
    pub rows: usize,
    /// Timed runs per operation; the median counts.
    pub runs: usize,
    /// Operation names and their limits, in file order.
    pub limits: Vec<(String, Duration)>,
}

/// Parses `budgets.toml`.
///
/// # Errors
///
/// Fails on invalid TOML, a missing `rows`, or a limit that is not a
/// positive number of milliseconds.
pub fn parse(text: &str) -> Result<Budgets, String> {
    let root: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    let count = |key: &str, default: Option<usize>| -> Result<usize, String> {
        match root.get(key) {
            Some(v) => v
                .as_integer()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{key} must be a positive integer")),
            None => default.ok_or_else(|| format!("{key} is missing")),
        }
    };
    let limits = root
        .get("budgets")
        .and_then(toml::Value::as_table)
        .ok_or("[budgets] is missing")?
        .iter()
        .map(|(name, v)| {
            v.as_integer()
                .and_then(|ms| u64::try_from(ms).ok())
                .filter(|ms| *ms > 0)
                .map(|ms| (name.clone(), Duration::from_millis(ms)))
                .ok_or_else(|| format!("budget {name} must be a positive number of milliseconds"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Budgets {
        rows: count("rows", None)?,
        runs: count("runs", Some(5))?,
        limits,
    })
}

/// A table like the demo's trips: ids, timestamps-as-numbers, a
/// low-cardinality text column and floats.
fn trips(rows: usize) -> PolarsResult<DataFrame> {
    let boroughs = ["Manhattan", "Brooklyn", "Queens", "Bronx", "Staten Island"];
    let mut state = 7_u64;
    let mut next = move || {
        // SplitMix64: fast and deterministic.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut id = Vec::with_capacity(rows);
    let mut borough = Vec::with_capacity(rows);
    let mut distance = Vec::with_capacity(rows);
    let mut fare = Vec::with_capacity(rows);
    for i in 0..rows {
        let r = next();
        id.push(i64::try_from(i).unwrap_or(i64::MAX));
        borough.push(boroughs[usize::try_from(r % 5).unwrap_or(0)]);
        #[allow(clippy::cast_precision_loss, reason = "synthetic data")]
        let d = (r >> 40) as f64 / f64::from(1_u32 << 20);
        distance.push(d);
        fare.push(3.0 + d * 1.75);
    }
    df!(
        "trip_id" => id,
        "borough" => borough,
        "distance_km" => distance,
        "fare_usd" => fare,
    )
}

/// The median of `runs` timings of `f`.
fn median<T>(runs: usize, mut f: impl FnMut() -> Result<T, String>) -> Result<Duration, String> {
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let _out = std::hint::black_box(f()?);
        times.push(start.elapsed());
    }
    times.sort();
    times
        .get(times.len() / 2)
        .copied()
        .ok_or_else(|| "no runs".to_owned())
}

/// Generates the table under `dir` and times each operation `runs` times.
///
/// # Errors
///
/// Fails when the data cannot be written or an operation fails.
pub fn measure(dir: &Path, rows: usize, runs: usize) -> Result<Vec<(String, Duration)>, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let path = dir.join("trips.parquet");
    let mut frame = trips(rows).map_err(|e| err(&e))?;
    let file = std::fs::File::create(&path).map_err(|e| err(&e))?;
    ParquetWriter::new(file)
        .finish(&mut frame)
        .map_err(|e| err(&e))?;
    drop(frame);

    let mut out = Vec::new();
    out.push((
        "open_first_screen".to_owned(),
        median(runs, || {
            let ds = Dataset::open(&path).map_err(|e| err(&e))?;
            ds.page(0, PAGE).map_err(|e| err(&e))
        })?,
    ));
    let ds = Dataset::open(&path).map_err(|e| err(&e))?;
    let middle = u64::try_from(rows / 2).unwrap_or(0);
    out.push((
        "page_mid_table".to_owned(),
        median(runs, || ds.page(middle, PAGE).map_err(|e| err(&e)))?,
    ));
    for (name, column) in [("profile_numeric", 3), ("profile_text", 1)] {
        out.push((
            name.to_owned(),
            median(runs, || ds.profile(column).map_err(|e| err(&e)))?,
        ));
    }

    let mut engine = Engine::open(&dir.join("state")).map_err(|e| err(&e))?;
    engine.register("trips", &path).map_err(|e| err(&e))?;
    let query = "SELECT borough, count(*) AS trips, avg(fare_usd) AS fare \
                 FROM trips GROUP BY borough ORDER BY trips DESC";
    out.push((
        "sql_group_by".to_owned(),
        median(runs, || {
            rows_of(engine.run(query).map_err(|e| err(&e))?.outcome)
        })?,
    ));
    out.push((
        "sql_filter_sort".to_owned(),
        median(runs, || {
            let run = engine
                .filter(&path, "fare_usd > 20", "distance_km DESC")
                .map_err(|e| err(&e))?;
            rows_of(run.outcome)
        })?,
    ));
    Ok(out)
}

fn rows_of(outcome: Outcome) -> Result<u64, String> {
    match outcome {
        Outcome::Rows { rows, .. } => Ok(rows),
        Outcome::Changed(_) => Err("expected rows".to_owned()),
    }
}

/// A budget check: a table to print, and what failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// One line per operation: median, budget, verdict.
    pub text: String,
    /// Operations over budget, or measured without one, or budgeted but
    /// not measured.
    pub failures: Vec<String>,
}

/// Compares `measured` against `budgets`.
#[must_use]
pub fn check(budgets: &Budgets, measured: &[(String, Duration)]) -> Report {
    let mut text = format!(
        "{} rows, median of {} runs\n\noperation              median     budget\n",
        budgets.rows, budgets.runs
    );
    let mut failures = Vec::new();
    for (name, took) in measured {
        let limit = budgets.limits.iter().find(|(n, _)| n == name).map(|l| l.1);
        let verdict = match limit {
            Some(l) if *took <= l => "ok",
            Some(_) => {
                failures.push(name.clone());
                "OVER"
            }
            None => {
                failures.push(format!("{name} (no budget)"));
                "NO BUDGET"
            }
        };
        let _ok = writeln!(
            text,
            "{name:<20} {:>7.1} ms {:>7} ms  {verdict}",
            took.as_secs_f64() * 1e3,
            limit.map_or_else(|| "-".to_owned(), |l| l.as_millis().to_string()),
        );
    }
    for (name, _) in &budgets.limits {
        if !measured.iter().any(|(n, _)| n == name) {
            failures.push(format!("{name} (not measured)"));
        }
    }
    Report { text, failures }
}

/// Reads the budgets at `path`, measures, and checks.
///
/// # Errors
///
/// Fails when the budgets cannot be read or a measurement fails.
pub fn run(path: &Path) -> Result<Report, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let budgets = parse(&text)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let measured = measure(dir.path(), budgets.rows, budgets.runs)?;
    Ok(check(&budgets, &measured))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGETS: &str = "rows = 3000\nruns = 1\n\n[budgets]\n\
        open_first_screen = 60000\npage_mid_table = 60000\nprofile_numeric = 60000\n\
        profile_text = 60000\nsql_group_by = 60000\nsql_filter_sort = 60000\n";

    #[test]
    fn parses_budgets() {
        let b = parse(BUDGETS).unwrap();
        assert_eq!((b.rows, b.runs), (3000, 1), "sizes");
        assert_eq!(b.limits.len(), 6, "every operation");
        assert_eq!(
            parse("rows = 1\n[budgets]\n").unwrap().runs,
            5,
            "default runs"
        );
        assert!(parse("rows = [").is_err(), "invalid TOML");
        for (bad, why) in [
            ("[budgets]\n", "missing"),
            ("rows = 0\n[budgets]\n", "positive"),
            ("rows = 1\n", "[budgets]"),
            ("rows = 1\n[budgets]\nx = -1\n", "milliseconds"),
        ] {
            assert!(parse(bad).unwrap_err().contains(why), "{bad}: {why}");
        }
    }

    #[test]
    fn measures_and_checks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("budgets.toml");
        std::fs::write(&path, BUDGETS).unwrap();
        let report = run(&path).unwrap();
        assert!(report.failures.is_empty(), "{report:?}");
        assert!(report.text.contains("sql_group_by"), "{}", report.text);
        assert!(run(&dir.path().join("none.toml")).is_err(), "no file");
    }

    #[test]
    fn reports_failures() {
        let budgets = Budgets {
            rows: 1,
            runs: 1,
            limits: vec![
                ("fast".into(), Duration::from_millis(10)),
                ("slow".into(), Duration::from_millis(10)),
                ("gone".into(), Duration::from_millis(10)),
            ],
        };
        let measured = [
            ("fast".to_owned(), Duration::from_millis(5)),
            ("slow".to_owned(), Duration::from_millis(50)),
            ("new".to_owned(), Duration::from_millis(1)),
        ];
        let report = check(&budgets, &measured);
        assert_eq!(
            report.failures,
            ["slow", "new (no budget)", "gone (not measured)"],
            "{}",
            report.text
        );
        assert!(report.text.contains("OVER"), "marked");
        assert!(median(0, || Ok(())).is_err(), "no runs");
        assert!(rows_of(Outcome::Changed(1)).is_err(), "not rows");
    }
}
