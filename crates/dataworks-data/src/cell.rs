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

/// Pads the decimals of column `col` in `rows` with zeros so every plain
/// number in it shows as many decimals as the longest one (`2.2` and `2.69`
/// become `2.20` and `2.69`), which lines the decimal points up.
/// Scientific notation, `NaN` and infinities are left as they are.
pub(crate) fn align_decimals(rows: &mut [Vec<Cell>], col: usize) {
    let decimals = |s: &str| -> Option<usize> {
        let plain = s
            .strip_prefix('-')
            .unwrap_or(s)
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.');
        plain.then(|| s.find('.').map_or(0, |dot| s.len() - dot - 1))
    };
    let most = rows
        .iter()
        .filter_map(|r| r.get(col)?.as_deref().and_then(decimals))
        .max()
        .unwrap_or(0);
    if most == 0 {
        return;
    }
    for row in rows {
        let Some(Some(cell)) = row.get_mut(col) else {
            continue;
        };
        let Some(have) = decimals(cell) else {
            continue;
        };
        if have < most {
            let mut padded = String::with_capacity(cell.len() + most - have + 1);
            padded.push_str(cell);
            if have == 0 {
                padded.push('.');
            }
            padded.extend(std::iter::repeat_n('0', most - have));
            *cell = padded.into_boxed_str();
        }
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
    fn lines_up_decimal_points() {
        let cell = |s: &str| Some(Box::<str>::from(s));
        let mut rows = vec![
            vec![cell("2.2"), cell("x")],
            vec![cell("2.69"), None],
            vec![cell("-4"), cell("y")],
            vec![None, cell("z")],
            vec![cell("1.500e20"), cell("w")],
            vec![cell("NaN")],
        ];
        align_decimals(&mut rows, 0);
        let col: Vec<_> = rows.iter().map(|r| r[0].as_deref()).collect();
        assert_eq!(
            col,
            [
                Some("2.20"),
                Some("2.69"),
                Some("-4.00"),
                None,
                Some("1.500e20"),
                Some("NaN")
            ],
            "padded"
        );
        let mut whole = vec![vec![cell("3")], vec![cell("12")]];
        align_decimals(&mut whole, 0);
        assert_eq!(whole[0][0].as_deref(), Some("3"), "integers stay");
        align_decimals(&mut whole, 5);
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
