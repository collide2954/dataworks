// SPDX-License-Identifier: Apache-2.0
//! Column profiling for the inspector panel.

use polars::prelude::*;

use crate::cell::format_value;
use crate::dataset::{Column, ColumnKind};

/// Number of histogram bins computed for numeric columns.
pub const HISTOGRAM_BINS: usize = 32;

/// Equal-width histogram over `[min, max]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    /// Lower bound of the first bin.
    pub min: f64,
    /// Upper bound of the last bin.
    pub max: f64,
    /// Count per bin.
    pub counts: Vec<u64>,
}

/// Type-specific statistics.
#[derive(Debug, Clone, PartialEq)]
pub enum Stats {
    /// Numeric columns.
    Numeric {
        /// Smallest finite value.
        min: f64,
        /// Largest finite value.
        max: f64,
        /// Arithmetic mean.
        mean: f64,
        /// Sample standard deviation.
        std: f64,
        /// Median.
        median: f64,
        /// Value distribution.
        histogram: Histogram,
    },
    /// Text, boolean and temporal columns: most frequent values.
    Categorical {
        /// `(value, count)` pairs, most frequent first.
        top: Vec<(String, u64)>,
    },
    /// No statistics available (empty or unsupported column).
    None,
}

/// Summary of one column.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnProfile {
    /// Column name.
    pub name: String,
    /// Broad category.
    pub kind: ColumnKind,
    /// Number of rows.
    pub count: u64,
    /// Number of null values.
    pub nulls: u64,
    /// Number of distinct values (including null), if computable.
    pub distinct: Option<u64>,
    /// Type-specific statistics.
    pub stats: Stats,
}

impl ColumnProfile {
    /// Fraction of values that are null, in `[0, 1]`.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "a ratio for display")]
    pub fn null_fraction(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.nulls as f64 / self.count as f64
        }
    }
}

pub(crate) fn profile(column: &Column, s: &Series) -> crate::Result<ColumnProfile> {
    let count = s.len() as u64;
    let nulls = s.null_count() as u64;
    let distinct = s.n_unique().ok().map(|n| n as u64);
    let stats = if column.kind.is_numeric() {
        numeric(s)?
    } else if matches!(column.kind, ColumnKind::Other) {
        Stats::None
    } else {
        top_values(s, 6)?
    };
    Ok(ColumnProfile {
        name: column.name.clone(),
        kind: column.kind,
        count,
        nulls,
        distinct,
        stats,
    })
}

fn numeric(s: &Series) -> crate::Result<Stats> {
    let f = s.cast(&DataType::Float64)?;
    let ca = f.f64()?;
    let finite: Vec<f64> = ca.iter().flatten().filter(|v| v.is_finite()).collect();
    let (Some(min), Some(max)) = (
        finite.iter().copied().reduce(f64::min),
        finite.iter().copied().reduce(f64::max),
    ) else {
        return Ok(Stats::None);
    };
    let finite_series = Series::new(PlSmallStr::EMPTY, &finite);
    let mean = finite_series.mean().unwrap_or(f64::NAN);
    let std = finite_series.std(1).unwrap_or(0.0);
    let median = finite_series.median().unwrap_or(f64::NAN);
    Ok(Stats::Numeric {
        min,
        max,
        mean,
        std,
        median,
        histogram: histogram(&finite, min, max),
    })
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bin index is clamped to [0, HISTOGRAM_BINS)"
)]
fn histogram(values: &[f64], min: f64, max: f64) -> Histogram {
    let mut counts = vec![0_u64; HISTOGRAM_BINS];
    let width = (max - min) / HISTOGRAM_BINS as f64;
    for v in values {
        let bin = if width > 0.0 {
            ((v - min) / width) as usize
        } else {
            0
        };
        if let Some(c) = counts.get_mut(bin.min(HISTOGRAM_BINS - 1)) {
            *c += 1;
        }
    }
    Histogram { min, max, counts }
}

fn top_values(s: &Series, k: usize) -> crate::Result<Stats> {
    let counts = s.value_counts(true, false, PlSmallStr::from_static("n"), false)?;
    let values = counts.select_at_idx(0);
    let ns = counts.column("n")?.cast(&DataType::UInt64)?;
    let ns = ns.u64()?;
    let mut top = Vec::with_capacity(k);
    for i in 0..counts.height().min(k) {
        let label = values.and_then(|c| c.get(i).ok()).map_or_else(
            || "∅".to_owned(),
            |v| format_value(&v).map_or_else(|| "null".into(), String::from),
        );
        top.push((label, ns.get(i).unwrap_or(0)));
    }
    Ok(Stats::Categorical { top })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dataset;

    fn ds() -> Dataset {
        let df = df!(
            "n" => [Some(1.0_f64), Some(2.0), None, Some(4.0), Some(f64::INFINITY)],
            "t" => [Some("a"), Some("b"), Some("a"), None, Some("a")],
            "c" => [Some(5_i32), Some(5), Some(5), Some(5), Some(5)],
            "e" => [None::<f64>, None, None, None, None],
        )
        .unwrap();
        Dataset::from_frame("p", df).unwrap()
    }

    #[test]
    fn numeric_profile() {
        let p = ds().profile(0).unwrap();
        assert_eq!((p.count, p.nulls), (5, 1), "counts");
        assert!((p.null_fraction() - 0.2).abs() < 1e-12, "null fraction");
        let Stats::Numeric {
            min,
            max,
            mean,
            median,
            histogram,
            ..
        } = p.stats
        else {
            panic!("numeric stats expected: {:?}", p.stats)
        };
        assert!(
            (min - 1.0).abs() < 1e-12 && (max - 4.0).abs() < 1e-12,
            "finite range"
        );
        assert!((mean - 7.0 / 3.0).abs() < 1e-12, "mean of finite values");
        assert!((median - 2.0).abs() < 1e-12, "median");
        assert_eq!(histogram.counts.len(), HISTOGRAM_BINS, "bins");
        assert_eq!(
            histogram.counts.iter().sum::<u64>(),
            3,
            "every finite value binned"
        );
        assert_eq!(
            histogram.counts[HISTOGRAM_BINS - 1],
            1,
            "max lands in last bin"
        );
    }

    #[test]
    fn constant_and_empty_numeric_columns() {
        let p = ds().profile(2).unwrap();
        let Stats::Numeric { histogram, std, .. } = p.stats else {
            panic!("numeric")
        };
        assert_eq!(histogram.counts[0], 5, "zero-width range uses one bin");
        assert!(std.abs() < 1e-12, "no spread");
        assert_eq!(p.distinct, Some(1), "one distinct value");
        assert_eq!(ds().profile(3).unwrap().stats, Stats::None, "all null");
    }

    #[test]
    fn text_profile_ranks_values() {
        let p = ds().profile(1).unwrap();
        let Stats::Categorical { top } = p.stats else {
            panic!("categorical")
        };
        assert_eq!(top[0], ("a".to_owned(), 3), "most frequent first");
        assert!(
            top.iter().any(|(v, n)| v == "null" && *n == 1),
            "nulls counted: {top:?}"
        );
    }

    #[test]
    fn empty_profile_has_zero_null_fraction() {
        let p = ColumnProfile {
            name: String::new(),
            kind: ColumnKind::Other,
            count: 0,
            nulls: 0,
            distinct: None,
            stats: Stats::None,
        };
        assert!(p.null_fraction().abs() < f64::EPSILON, "no rows");
    }
}
