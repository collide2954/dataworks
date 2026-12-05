// SPDX-License-Identifier: Apache-2.0
//! # dataworks-sql
//!
//! SQL for DataWorks, powered by DuckDB:
//!
//! * [`Engine`]: an in-memory database where every workspace dataset is a
//!   view named after its file (`trips.parquet` → `trips`). Query results are
//!   written to Parquet so the grid pages through them lazily.
//! * [`lex`]: the SQL lexer from `dataworks-lang`, shared by statement
//!   splitting, completion and the editor's highlighting.
//! * [`names`]: view names for files, and SQL quoting.
//! * [`complete`]: context-aware completion of tables, columns and keywords.
//! * [`recipe`]: cleaning steps compiled to one readable query.
//!
//! All engine calls block; callers run them off the UI thread.
#![forbid(unsafe_code)]

pub mod complete;
mod engine;
pub use dataworks_lang::sql as lex;
pub mod names;
pub mod recipe;

use std::path::{Path, PathBuf};

pub use engine::{Engine, Outcome, Run, returns_rows};

/// Errors from the SQL engine.
#[derive(Debug, thiserror::Error)]
pub enum SqlError {
    /// DuckDB rejected a statement or could not read a file.
    #[error("{0}")]
    DuckDb(#[from] duckdb::Error),
    /// A dataset could not be converted for DuckDB.
    #[error(transparent)]
    Data(#[from] dataworks_data::DataError),
    /// The file type cannot be registered as a view.
    #[error("unsupported file type: {}", .0.display())]
    Unsupported(PathBuf),
    /// A file or folder could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// The script holds no statements.
    #[error("nothing to run")]
    Empty,
}

impl SqlError {
    fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Convenience alias for results in this crate.
pub type Result<T, E = SqlError> = std::result::Result<T, E>;
