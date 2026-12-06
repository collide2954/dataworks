// SPDX-License-Identifier: Apache-2.0
//! Quick charts for small query results: a result whose rows all fit on
//! screen, with a text column and a numeric one (the shape of a
//! `GROUP BY`), can show as horizontal bars instead of a grid.

use iced::Task;

use super::{App, Message, TabContent, TabId, Table};

/// Results with more rows than this stay grids.
pub(crate) const MAX_BARS: usize = 50;

/// A bar chart: one bar per row, labeled by one column and sized by
/// another.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bars {
    pub label_column: String,
    pub value_column: String,
    /// Label, value, and the value as written.
    pub rows: Vec<(String, f64, String)>,
}

/// The bars for `table`, when it is small, fully loaded, and has a text
/// column (the labels) and a numeric one (the sizes): the first of each.
pub(crate) fn bars(table: &Table) -> Option<Bars> {
    let rows = usize::try_from(table.dataset.row_count()).ok()?;
    if rows == 0 || rows > MAX_BARS || table.page.offset != 0 || table.page.rows.len() < rows {
        return None;
    }
    let columns = table.dataset.columns();
    let label = columns.iter().position(|c| !c.kind.is_numeric())?;
    let value = columns.iter().position(|c| c.kind.is_numeric())?;
    let bars = table.page.rows[..rows]
        .iter()
        .filter_map(|row| {
            let text = row.get(value)?.as_deref()?;
            let v: f64 = text.parse().ok().filter(|v: &f64| v.is_finite())?;
            let name = row.get(label)?.as_deref().unwrap_or("null");
            Some((name.to_owned(), v, text.to_owned()))
        })
        .collect::<Vec<_>>();
    (!bars.is_empty()).then(|| Bars {
        label_column: columns[label].name.clone(),
        value_column: columns[value].name.clone(),
        rows: bars,
    })
}

impl App {
    /// Switches result `id` between its grid and its chart.
    pub(super) fn toggle_chart(&mut self, id: TabId) -> Task<Message> {
        if let Some(TabContent::Table(table)) = self
            .results
            .iter_mut()
            .find(|r| r.id == id)
            .map(|r| &mut r.content)
            && bars(table).is_some()
        {
            table.chart = !table.chart;
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataworks_data::Dataset;
    use dataworks_data::polars::prelude::*;

    use super::*;

    fn table(df: DataFrame) -> Table {
        let ds = Dataset::from_frame("r", df).unwrap();
        let page = ds.page(0, 100).unwrap();
        Table::new(Arc::new(ds), page, std::time::Instant::now())
    }

    #[test]
    fn charts_small_grouped_results() {
        let t = table(
            df!("borough" => ["Queens", "Bronx"], "trips" => [3_i64, -1], "x" => [1.5, 2.0])
                .unwrap(),
        );
        let b = bars(&t).unwrap();
        assert_eq!(
            (b.label_column.as_str(), b.value_column.as_str()),
            ("borough", "trips"),
            "first of each"
        );
        assert_eq!(
            b.rows[1],
            ("Bronx".into(), -1.0, "-1".into()),
            "negative values kept"
        );

        let only_numbers = table(df!("a" => [1_i64], "b" => [2_i64]).unwrap());
        assert!(bars(&only_numbers).is_none(), "no labels");
        let only_text = table(df!("a" => ["x"]).unwrap());
        assert!(bars(&only_text).is_none(), "no values");
        let many: Vec<i64> = (0..60).collect();
        let names: Vec<String> = many.iter().map(i64::to_string).collect();
        assert!(
            bars(&table(df!("n" => names, "v" => many).unwrap())).is_none(),
            "too many rows"
        );
        let nulls = table(df!("n" => ["a"], "v" => [None::<f64>]).unwrap());
        assert!(bars(&nulls).is_none(), "no value to draw");
    }

    #[test]
    fn toggles_between_grid_and_chart() {
        let mut a = crate::app::tests::app(crate::args::Args::default());
        let chartable = df!("k" => ["a"], "v" => [1_i64]).unwrap();
        for (id, df) in [(7, chartable), (8, df!("v" => [1_i64]).unwrap())] {
            a.results.push(crate::app::Tab {
                id,
                path: "r.parquet".into(),
                title: "Result".into(),
                content: TabContent::Table(Box::new(table(df))),
                pinned: false,
                preview: false,
                group: crate::app::Group::First,
            });
        }
        let chart = |a: &App, id| match &a.results.iter().find(|r| r.id == id).unwrap().content {
            TabContent::Table(t) => t.chart,
            _ => unreachable!("a table"),
        };
        let _task = a.update(Message::ToggleChart(7));
        assert!(chart(&a, 7), "chart shown");
        let _task = a.update(Message::ToggleChart(7));
        assert!(!chart(&a, 7), "grid again");
        let _task = a.update(Message::ToggleChart(8));
        assert!(!chart(&a, 8), "cannot be a chart");
        let _task = a.update(Message::ToggleChart(99));
    }
}
