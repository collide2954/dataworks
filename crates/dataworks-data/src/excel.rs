// SPDX-License-Identifier: Apache-2.0
//! Spreadsheet (xlsx/xls/ods) loading via `calamine`.

use std::path::Path;

use calamine::{Data, Reader, open_workbook_auto};
use polars::prelude::*;

use crate::error::DataError;

/// Reads the first worksheet; the first row is the header.
pub(crate) fn read_first_sheet(path: &Path) -> crate::Result<DataFrame> {
    let mut wb = open_workbook_auto(path).map_err(|e| DataError::Excel(e.to_string()))?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or_else(|| DataError::Excel("workbook has no sheets".to_owned()))?
        .map_err(|e| DataError::Excel(e.to_string()))?;
    let mut rows = range.rows();
    let header: Vec<String> = rows.next().map_or_else(Vec::new, |r| {
        r.iter()
            .enumerate()
            .map(|(i, c)| match c {
                Data::Empty => format!("column_{}", i + 1),
                other => other.to_string(),
            })
            .collect()
    });
    let body: Vec<&[Data]> = rows.collect();
    let columns = header
        .iter()
        .enumerate()
        .map(|(i, name)| build_column(name, body.iter().map(|r| r.get(i).unwrap_or(&Data::Empty))))
        .collect();
    Ok(DataFrame::new_infer_height(columns)?)
}

/// Builds the narrowest column type that holds every non-empty cell.
fn build_column<'a>(name: &str, cells: impl Iterator<Item = &'a Data> + Clone) -> Column {
    let name = PlSmallStr::from_str(name);
    let non_empty = cells.clone().filter(|c| !matches!(c, Data::Empty));
    if non_empty
        .clone()
        .all(|c| matches!(c, Data::Int(_) | Data::Float(_)))
    {
        let v: Vec<Option<f64>> = cells.map(calamine::DataType::as_f64).collect();
        let all_int = v
            .iter()
            .flatten()
            .all(|f| f.fract() == 0.0 && f.abs() < 9.0e15);
        let s = Series::new(name, v);
        if all_int && let Ok(ints) = s.cast(&DataType::Int64) {
            return ints.into();
        }
        return s.into();
    }
    if non_empty.clone().all(|c| matches!(c, Data::Bool(_))) {
        let v: Vec<Option<bool>> = cells.map(calamine::DataType::get_bool).collect();
        return Series::new(name, v).into();
    }
    let v: Vec<Option<String>> = cells
        .map(|c| match c {
            Data::Empty => None,
            other => Some(other.to_string()),
        })
        .collect();
    Series::new(name, v).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_column_types() {
        let ints = [Data::Int(1), Data::Float(2.0), Data::Empty];
        assert_eq!(
            build_column("a", ints.iter()).dtype(),
            &DataType::Int64,
            "integral floats"
        );
        let floats = [Data::Float(1.5), Data::Int(2)];
        assert_eq!(
            build_column("b", floats.iter()).dtype(),
            &DataType::Float64,
            "floats"
        );
        let bools = [Data::Bool(true), Data::Empty];
        assert_eq!(
            build_column("c", bools.iter()).dtype(),
            &DataType::Boolean,
            "bools"
        );
        let mixed = [Data::Int(1), Data::String("x".into()), Data::Empty];
        let col = build_column("d", mixed.iter());
        assert_eq!(col.dtype(), &DataType::String, "mixed falls back to text");
        assert_eq!(col.null_count(), 1, "empty is null");
    }

    #[test]
    fn missing_workbook_is_an_error() {
        let err = read_first_sheet(Path::new("/definitely/missing.xlsx")).unwrap_err();
        assert!(matches!(err, DataError::Excel(_)), "excel error: {err}");
    }
}
