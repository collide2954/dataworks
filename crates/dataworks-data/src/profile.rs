// SPDX-License-Identifier: Apache-2.0
//! Column profiling for the inspector panel.

use polars::prelude::*;

use crate::cell::format_value;
use crate::dataset::{Column, ColumnKind};

/// Number of histogram bins computed for numeric columns. A column whose
/// values sit on fewer evenly spaced points gets one bin per point instead.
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
    let (distinct, stats) = if column.kind.is_numeric() {
        (s.n_unique().ok(), numeric(s)?)
    } else if matches!(column.kind, ColumnKind::Other) {
        (s.n_unique().ok(), Stats::None)
    } else {
        // One hash pass: the value counts also give the distinct count.
        let (groups, top) = top_values(s, 6)?;
        (Some(groups), top)
    };
    let distinct = distinct.map(|n| n as u64);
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
    let (mean, std) = mean_std(&finite);
    let histogram = histogram(&finite, min, max);
    let median = median(finite);
    Ok(Stats::Numeric {
        min,
        max,
        mean,
        std,
        median,
        histogram,
    })
}

/// Mean and sample standard deviation (0 for a single value), in two
/// passes for accuracy.
#[allow(clippy::cast_precision_loss, reason = "a count as a divisor")]
fn mean_std(values: &[f64]) -> (f64, f64) {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    if values.len() < 2 {
        return (mean, 0.0);
    }
    let squares: f64 = values.iter().map(|v| (v - mean) * (v - mean)).sum();
    (mean, (squares / (n - 1.0)).sqrt())
}

/// The median, by selection rather than a sort: linear time. Even counts
/// average the two middle values.
fn median(mut values: Vec<f64>) -> f64 {
    let len = values.len();
    let mid = len / 2;
    if len == 0 {
        return f64::NAN;
    }
    let (lower, upper, _) = values.select_nth_unstable_by(mid, f64::total_cmp);
    let upper = *upper;
    if len % 2 == 1 {
        return upper;
    }
    let below = lower.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    f64::midpoint(below, upper)
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bin index is clamped to [0, HISTOGRAM_BINS)"
)]
fn histogram(values: &[f64], min: f64, max: f64) -> Histogram {
    // Values on a few evenly spaced points (counts, ratings, codes) get one
    // bar per point, centered on it, instead of thin bars with gaps.
    let (bins, min, max) = match grid_step(values, min, max) {
        Some(step) => {
            let points = ((max - min) / step).round() as usize + 1;
            (points, min - step / 2.0, max + step / 2.0)
        }
        None => (HISTOGRAM_BINS, min, max),
    };
    let mut counts = vec![0_u64; bins];
    let width = (max - min) / bins as f64;
    for v in values {
        let bin = if width > 0.0 {
            ((v - min) / width) as usize
        } else {
            0
        };
        if let Some(c) = counts.get_mut(bin.min(bins - 1)) {
            *c += 1;
        }
    }
    Histogram { min, max, counts }
}

/// The spacing of `values` when they all sit on at most [`HISTOGRAM_BINS`]
/// evenly spaced points from `min` to `max` (not necessarily all used).
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "exact repeats of the same value; a small bin count"
)]
fn grid_step(values: &[f64], min: f64, max: f64) -> Option<f64> {
    let mut distinct: Vec<f64> = Vec::with_capacity(HISTOGRAM_BINS + 1);
    let mut last = f64::NAN;
    for &v in values {
        if v == last || distinct.contains(&v) {
            last = v;
            continue;
        }
        if distinct.len() == HISTOGRAM_BINS {
            return None;
        }
        distinct.push(v);
        last = v;
    }
    distinct.sort_by(f64::total_cmp);
    let step = distinct
        .windows(2)
        .map(|w| w[1] - w[0])
        .fold(f64::INFINITY, f64::min);
    if !step.is_finite() || step <= 0.0 {
        return None;
    }
    let points = (max - min) / step;
    let on_grid = |v: f64| {
        let k = (v - min) / step;
        (k - k.round()).abs() < 1e-6
    };
    (points.round() < HISTOGRAM_BINS as f64 && distinct.iter().all(|&v| on_grid(v))).then_some(step)
}

/// The number of distinct values (null counts as one), and the `k` most
/// frequent.
fn top_values(s: &Series, k: usize) -> crate::Result<(usize, Stats)> {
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
    Ok((counts.height(), Stats::Categorical { top }))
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
    fn median_and_spread() {
        assert!(median(Vec::new()).is_nan(), "empty");
        assert!((median(vec![3.0, 1.0, 2.0]) - 2.0).abs() < 1e-12, "odd");
        assert!(
            (median(vec![4.0, 1.0, 3.0, 2.0]) - 2.5).abs() < 1e-12,
            "even"
        );
        let (mean, std) = mean_std(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert!((mean - 5.0).abs() < 1e-12, "mean");
        assert!((std - (32.0_f64 / 7.0).sqrt()).abs() < 1e-12, "sample std");
        assert_eq!(mean_std(&[1.5]), (1.5, 0.0), "one value");
    }

    #[test]
    fn bins_fractions_and_wide_ranges_evenly() {
        let h = histogram(&[0.0, 0.3, 1.0], 0.0, 1.0);
        assert_eq!(h.counts.len(), HISTOGRAM_BINS, "not evenly spaced");
        assert_eq!(h.counts[HISTOGRAM_BINS - 1], 1, "max in the last bin");
        let h = histogram(&[0.0, 1.0, 100.0], 0.0, 100.0);
        assert_eq!(h.counts.len(), HISTOGRAM_BINS, "too many points apart");
        let two = histogram(&[0.0, 100.0], 0.0, 100.0);
        assert_eq!(two.counts, vec![1, 1], "two values, two bars");
        let h = histogram(&[3.0, 3.0], 3.0, 3.0);
        assert_eq!(
            h.counts.len(),
            HISTOGRAM_BINS,
            "one value: no spacing to use"
        );
        let ratings: Vec<f64> = [3.9, 4.0, 4.0, 4.2, 5.0].to_vec();
        let h = histogram(&ratings, 3.9, 5.0);
        assert_eq!(h.counts.len(), 12, "a bar per tenth from 3.9 to 5.0");
        assert_eq!(h.counts[1], 2, "4.0 twice");
        assert_eq!(h.counts[3], 1, "4.2");
        assert_eq!(h.counts[11], 1, "5.0 in the last bar");
        let uneven = histogram(&[0.0, 1.0, 1.5], 0.0, 1.5);
        assert_eq!(h.counts.iter().sum::<u64>(), 5, "all counted");
        assert_eq!(uneven.counts.len(), 4, "0, 0.5, 1 and 1.5 on a 0.5 grid");
        let off = histogram(&[0.0, 1.0, 2.5], 0.0, 2.5);
        assert_eq!(
            off.counts.len(),
            HISTOGRAM_BINS,
            "2.5 is off the grid of the smallest gap"
        );
        let many: Vec<f64> = (0..40).map(f64::from).collect();
        assert_eq!(
            histogram(&many, 0.0, 39.0).counts.len(),
            HISTOGRAM_BINS,
            "too many points"
        );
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
        // 1 to 4 in whole numbers: one bin per value.
        assert_eq!(histogram.counts.len(), 4, "a bin per value");
        assert_eq!(
            (histogram.min, histogram.max),
            (0.5, 4.5),
            "bins centered on the values"
        );
        assert_eq!(
            histogram.counts.iter().sum::<u64>(),
            3,
            "every finite value binned"
        );
        assert_eq!(histogram.counts[3], 1, "max lands in last bin");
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
