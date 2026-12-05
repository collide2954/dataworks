// SPDX-License-Identifier: Apache-2.0
//! Display formatting for individual values.

use polars::prelude::AnyValue;

/// A formatted grid cell. `None` is a SQL-style null, rendered distinctly.
pub type Cell = Option<Box<str>>;

/// Formats a float for display: at most four decimals, trailing zeros
/// trimmed, scientific notation for very large or very small magnitudes.
#[must_use]
pub fn format_float(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_owned();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "∞".to_owned()
        } else {
            "-∞".to_owned()
        };
    }
    let mag = v.abs();
    if mag != 0.0 && !(1e-4..1e15).contains(&mag) {
        return format!("{v:.3e}");
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// Formats one value for display.
pub(crate) fn format_value(v: &AnyValue<'_>) -> Cell {
    let text = match v {
        AnyValue::Null => return None,
        AnyValue::Boolean(b) => if *b { "true" } else { "false" }.to_owned(),
        AnyValue::Float32(f) => format_float(f64::from(*f)),
        AnyValue::Float64(f) => format_float(*f),
        other => other
            .get_str()
            .map_or_else(|| other.to_string(), str::to_owned),
    };
    Some(text.into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_are_compact() {
        let cases = [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (12.5, "12.5"),
            (1.234_567_8, "1.2346"),
            (-2.000_01, "-2"),
            (1.5e20, "1.500e20"),
            (2.5e-7, "2.500e-7"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "∞"),
            (f64::NEG_INFINITY, "-∞"),
        ];
        for (v, want) in cases {
            assert_eq!(format_float(v), want, "{v}");
        }
    }

    #[test]
    fn values_format_by_type() {
        assert_eq!(format_value(&AnyValue::Null), None, "null");
        assert_eq!(
            format_value(&AnyValue::Boolean(true)).as_deref(),
            Some("true"),
            "bool"
        );
        assert_eq!(
            format_value(&AnyValue::Boolean(false)).as_deref(),
            Some("false"),
            "bool"
        );
        assert_eq!(
            format_value(&AnyValue::Int64(-7)).as_deref(),
            Some("-7"),
            "int"
        );
        assert_eq!(
            format_value(&AnyValue::Float32(0.5)).as_deref(),
            Some("0.5"),
            "f32"
        );
        assert_eq!(
            format_value(&AnyValue::Float64(2.25)).as_deref(),
            Some("2.25"),
            "f64"
        );
        assert_eq!(
            format_value(&AnyValue::String("hi")).as_deref(),
            Some("hi"),
            "no quotes"
        );
        assert_eq!(
            format_value(&AnyValue::Date(0)).as_deref(),
            Some("1970-01-01"),
            "date"
        );
    }
}
