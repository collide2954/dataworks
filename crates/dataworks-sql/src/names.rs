// SPDX-License-Identifier: Apache-2.0
//! SQL names for workspace files: `data/trips.parquet` becomes `trips`.

use std::collections::HashMap;
use std::path::Path;

/// A SQL identifier from a file stem: letters, digits and underscores, never
/// starting with a digit.
#[must_use]
pub fn identifier(stem: &str) -> String {
    let mut out: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 't');
        out.insert(1, '_');
    }
    out
}

/// One view name per path, in order. Names come from file stems; files that
/// share a stem are told apart by their extension (`trips_csv`,
/// `trips_parquet`), then by a counter.
#[must_use]
pub fn view_names(paths: &[&Path]) -> Vec<String> {
    let stem = |p: &Path| identifier(&p.file_stem().unwrap_or_default().to_string_lossy());
    let mut stems: HashMap<String, usize> = HashMap::new();
    for p in paths {
        *stems.entry(stem(p).to_lowercase()).or_default() += 1;
    }
    let mut taken: HashMap<String, usize> = HashMap::new();
    paths
        .iter()
        .map(|p| {
            let base = stem(p);
            let name = if stems[&base.to_lowercase()] > 1 {
                let ext = p.extension().unwrap_or_default().to_string_lossy();
                format!("{base}_{}", identifier(&ext))
            } else {
                base
            };
            // SQL names are case-insensitive: compare lower case.
            let seen = taken.entry(name.to_lowercase()).or_default();
            *seen += 1;
            if *seen == 1 {
                name
            } else {
                format!("{name}_{seen}")
            }
        })
        .collect()
}

/// Whether `path` is a DuckDB database file, attached rather than read as
/// a view.
#[must_use]
pub fn is_database(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("duckdb") || e.eq_ignore_ascii_case("ddb"))
}

/// `name` as a double-quoted SQL identifier.
#[must_use]
pub fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `text` as a single-quoted SQL string literal.
#[must_use]
pub fn quote_string(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_safe() {
        assert_eq!(identifier("trips"), "trips", "plain");
        assert_eq!(
            identifier("taxi zones-2024"),
            "taxi_zones_2024",
            "separators"
        );
        assert_eq!(identifier("2024_trips"), "t_2024_trips", "leading digit");
        assert_eq!(identifier(""), "t_", "empty");
        assert_eq!(identifier("café"), "café", "unicode letters kept");
    }

    #[test]
    fn names_are_unique() {
        let paths = [
            Path::new("data/trips.parquet"),
            Path::new("raw/trips.csv"),
            Path::new("zones.csv"),
            Path::new("a/Zones.CSV"),
            Path::new("b/zones.csv"),
        ];
        assert_eq!(
            view_names(&paths),
            [
                "trips_parquet",
                "trips_csv",
                "zones_csv",
                "Zones_CSV_2",
                "zones_csv_3"
            ],
            "stems, then extensions, then counters"
        );
        assert_eq!(
            view_names(&[Path::new("x/fares.json")]),
            ["fares"],
            "lone stem"
        );
        assert!(view_names(&[]).is_empty(), "nothing");
    }

    #[test]
    fn quoting_escapes() {
        assert_eq!(quote_identifier("a\"b"), "\"a\"\"b\"", "identifier");
        assert_eq!(quote_string("it's"), "'it''s'", "string");
    }
}
