// SPDX-License-Identifier: Apache-2.0
//! Error type for the data engine.

use std::path::PathBuf;

/// Errors raised while opening or querying a dataset.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    /// The file extension is not a supported tabular format.
    #[error("unsupported file type: {}", .0.display())]
    Unsupported(PathBuf),
    /// The file could not be read.
    #[error("cannot read {}: {source}", path.display())]
    Io {
        /// File being read.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// The dataframe engine reported an error.
    #[error(transparent)]
    Polars(#[from] polars::error::PolarsError),
    /// The spreadsheet reader reported an error.
    #[error("spreadsheet error: {0}")]
    Excel(String),
    /// A column index was out of range.
    #[error("no column at index {0}")]
    NoSuchColumn(usize),
}
