// SPDX-License-Identifier: Apache-2.0
//! File format detection.

use std::fmt;
use std::path::Path;

/// A tabular file format DataWorks can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// Comma-separated values.
    Csv,
    /// Tab-separated values.
    Tsv,
    /// Apache Parquet.
    Parquet,
    /// Arrow IPC file (Feather v2).
    ArrowIpc,
    /// A JSON array of records.
    Json,
    /// Newline-delimited JSON.
    NdJson,
    /// Excel / `OpenDocument` spreadsheet (first sheet).
    Spreadsheet,
}

impl Format {
    /// Every supported format.
    pub const ALL: [Self; 7] = [
        Self::Csv,
        Self::Tsv,
        Self::Parquet,
        Self::ArrowIpc,
        Self::Json,
        Self::NdJson,
        Self::Spreadsheet,
    ];

    /// Detects the format from a file extension (case-insensitive).
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|f| f.extensions().contains(&ext.as_str()))
    }

    /// File extensions associated with the format.
    #[must_use]
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Csv => &["csv"],
            Self::Tsv => &["tsv", "tab"],
            Self::Parquet => &["parquet", "pq"],
            Self::ArrowIpc => &["arrow", "feather", "ipc"],
            Self::Json => &["json"],
            Self::NdJson => &["ndjson", "jsonl"],
            Self::Spreadsheet => &["xlsx", "xlsm", "xlsb", "xls", "ods"],
        }
    }

    /// Whether the format supports reading a row range without scanning
    /// the whole file (columnar formats with row-group metadata).
    #[must_use]
    pub const fn is_random_access(self) -> bool {
        matches!(self, Self::Parquet | Self::ArrowIpc)
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Parquet => "Parquet",
            Self::ArrowIpc => "Arrow IPC",
            Self::Json => "JSON",
            Self::NdJson => "NDJSON",
            Self::Spreadsheet => "Spreadsheet",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_by_extension() {
        let cases = [
            ("a.csv", Some(Format::Csv)),
            ("A.CSV", Some(Format::Csv)),
            ("b.tsv", Some(Format::Tsv)),
            ("c.parquet", Some(Format::Parquet)),
            ("d.feather", Some(Format::ArrowIpc)),
            ("e.json", Some(Format::Json)),
            ("f.jsonl", Some(Format::NdJson)),
            ("g.xlsx", Some(Format::Spreadsheet)),
            ("h.txt", None),
            ("noext", None),
        ];
        for (p, want) in cases {
            assert_eq!(Format::from_path(Path::new(p)), want, "{p}");
        }
    }

    #[test]
    fn labels_and_access() {
        for f in Format::ALL {
            assert!(!f.to_string().is_empty(), "{f:?} has a label");
            assert!(!f.extensions().is_empty(), "{f:?} has extensions");
        }
        assert!(
            Format::Parquet.is_random_access(),
            "parquet is random access"
        );
        assert!(!Format::Csv.is_random_access(), "csv is sequential");
    }
}
