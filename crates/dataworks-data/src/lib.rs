// SPDX-License-Identifier: Apache-2.0
//! # dataworks-data
//!
//! The DataWorks data engine. It opens tabular files of many formats behind
//! one [`Dataset`] type and serves the UI exactly what it needs to stay fast:
//!
//! * **Pages** of formatted cells for the virtualized grid ([`Dataset::page`]).
//!   Columnar formats (Parquet, Arrow IPC) stay lazy, so opening a multi-GB
//!   file only reads metadata and the rows on screen.
//! * **Column profiles** for the inspector ([`Dataset::profile`]): null
//!   counts, distinct values, summary statistics and histograms.
//!
//! All functions are blocking and CPU-bound; callers run them off the UI
//! thread.
#![forbid(unsafe_code)]

mod cell;
mod dataset;
mod error;
mod excel;
mod format;
mod profile;

pub use cell::{Cell, format_float};
pub use dataset::{Column, ColumnKind, Dataset, Page, SCHEMA_SAMPLE_ROWS};
pub use error::{DataError, reason};
pub use format::Format;
pub use profile::{ColumnProfile, HISTOGRAM_BINS, Histogram, Stats};

/// Convenience alias for results in this crate.
pub type Result<T, E = DataError> = std::result::Result<T, E>;

/// Re-export of the dataframe library, for callers constructing frames.
pub use polars;
