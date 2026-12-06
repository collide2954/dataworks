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
    #[error("cannot read {}: {}", path.display(), reason(source))]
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

/// What went wrong reading a file, in words rather than an OS code.
#[must_use]
pub fn reason(e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::NotFound => "the file is not there".to_owned(),
        ErrorKind::PermissionDenied => "permission denied".to_owned(),
        ErrorKind::IsADirectory => "it is a folder".to_owned(),
        ErrorKind::InvalidData => "it is not UTF-8 text".to_owned(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_why_in_words() {
        use std::io::{Error, ErrorKind};
        let io = |kind| DataError::Io {
            path: PathBuf::from("t.csv"),
            source: Error::from(kind),
        };
        assert_eq!(
            io(ErrorKind::NotFound).to_string(),
            "cannot read t.csv: the file is not there"
        );
        assert_eq!(
            io(ErrorKind::PermissionDenied).to_string(),
            "cannot read t.csv: permission denied"
        );
        assert_eq!(
            io(ErrorKind::IsADirectory).to_string(),
            "cannot read t.csv: it is a folder"
        );
        assert_eq!(
            io(ErrorKind::InvalidData).to_string(),
            "cannot read t.csv: it is not UTF-8 text"
        );
        assert_eq!(
            io(ErrorKind::Interrupted).to_string(),
            "cannot read t.csv: operation interrupted"
        );
    }
}
