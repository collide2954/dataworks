// SPDX-License-Identifier: Apache-2.0
//! Cleaning recipes: point-and-click steps that compile to one readable
//! DuckDB query.
//!
//! Each step becomes a named CTE that reads the one before it, with the
//! step's description as a comment above, so the SQL reads like the list
//! of steps people built:
//!
//! ```sql
//! WITH
//! -- Rename fare_usd to fare
//! renamed AS (
//!     SELECT * RENAME ("fare_usd" AS "fare") FROM trips
//! ),
//! -- Remove duplicate rows
//! distinct_rows AS (
//!     SELECT DISTINCT * FROM renamed
//! )
//! SELECT * FROM distinct_rows
//! ```

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::names::{quote_identifier, quote_string};

/// A type a column can be changed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    /// `VARCHAR`.
    Text,
    /// `BIGINT`.
    Integer,
    /// `DOUBLE`.
    Decimal,
    /// `DATE`.
    Date,
    /// `TIMESTAMP`.
    Timestamp,
    /// `BOOLEAN`.
    Boolean,
}

impl Type {
    /// Every type, in menu order.
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::Integer,
        Self::Decimal,
        Self::Date,
        Self::Timestamp,
        Self::Boolean,
    ];

    /// The DuckDB type name.
    #[must_use]
    pub const fn sql(self) -> &'static str {
        match self {
            Self::Text => "VARCHAR",
            Self::Integer => "BIGINT",
            Self::Decimal => "DOUBLE",
            Self::Date => "DATE",
            Self::Timestamp => "TIMESTAMP",
            Self::Boolean => "BOOLEAN",
        }
    }

    /// The type's name in menus.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Integer => "Integer",
            Self::Decimal => "Decimal",
            Self::Date => "Date",
            Self::Timestamp => "Date and time",
            Self::Boolean => "True or false",
        }
    }
}

/// One cleaning step. Column names are as the step sees them, after the
/// steps before it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Step {
    /// Gives a column a new name, keeping its place.
    Rename {
        /// The column.
        column: String,
        /// Its new name.
        to: String,
    },
    /// Removes a column.
    Remove {
        /// The column.
        column: String,
    },
    /// Converts a column to another type; values that do not convert
    /// become empty (`TRY_CAST`).
    Convert {
        /// The column.
        column: String,
        /// The new type.
        to: Type,
    },
    /// Replaces empty values (`NULL`) with `value`, read as the column's
    /// type.
    Fill {
        /// The column.
        column: String,
        /// The value, as typed.
        value: String,
    },
    /// Removes spaces at both ends of text values.
    Trim {
        /// The column.
        column: String,
    },
    /// Replaces every `find` in text values with `with`.
    Replace {
        /// The column.
        column: String,
        /// The text to find.
        find: String,
        /// Its replacement.
        with: String,
    },
    /// Adds `parts` columns holding the pieces of a text column split on
    /// `separator`, named `<column>_1`, `<column>_2`, ...
    Split {
        /// The column.
        column: String,
        /// What to split on.
        separator: String,
        /// How many pieces to keep, at least 1.
        parts: u8,
    },
    /// Removes rows where a column is empty.
    RemoveEmpty {
        /// The column.
        column: String,
    },
    /// Removes rows that repeat an earlier row exactly.
    RemoveDuplicates,
}

impl Step {
    /// What the step does, in a sentence.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Rename { column, to } => format!("Rename {column} to {to}"),
            Self::Remove { column } => format!("Remove column {column}"),
            Self::Convert { column, to } => format!("Convert {column} to {}", to.label()),
            Self::Fill { column, value } => {
                // Quoted only where the quotes say something.
                if value.is_empty() || value.trim() != value {
                    format!("Fill empty {column} with {value:?}")
                } else {
                    format!("Fill empty {column} with {value}")
                }
            }
            Self::Trim { column } => format!("Trim spaces in {column}"),
            Self::Replace { column, find, with } => {
                format!("Replace {find:?} with {with:?} in {column}")
            }
            Self::Split {
                column,
                separator,
                parts,
            } => format!("Split {column} on {separator:?} into {parts}"),
            Self::RemoveEmpty { column } => format!("Remove rows where {column} is empty"),
            Self::RemoveDuplicates => "Remove duplicate rows".to_owned(),
        }
    }

    /// The column the step works on, if it works on one.
    #[must_use]
    pub fn column(&self) -> Option<&str> {
        match self {
            Self::Rename { column, .. }
            | Self::Remove { column }
            | Self::Convert { column, .. }
            | Self::Fill { column, .. }
            | Self::Trim { column }
            | Self::Replace { column, .. }
            | Self::Split { column, .. }
            | Self::RemoveEmpty { column } => Some(column),
            Self::RemoveDuplicates => None,
        }
    }

    /// The name a column called `name` has after the step, or `None` if
    /// the step removes it.
    #[must_use]
    pub fn renames(&self, name: &str) -> Option<String> {
        match self {
            Self::Rename { column, to } if column == name => Some(to.clone()),
            Self::Remove { column } if column == name => None,
            _ => Some(name.to_owned()),
        }
    }

    /// The CTE name: what the rows are after the step.
    const fn name(&self) -> &'static str {
        match self {
            Self::Rename { .. } => "renamed",
            Self::Remove { .. } => "removed",
            Self::Convert { .. } => "converted",
            Self::Fill { .. } => "filled",
            Self::Trim { .. } => "trimmed",
            Self::Replace { .. } => "replaced",
            Self::Split { .. } => "split",
            Self::RemoveEmpty { .. } => "non_empty",
            Self::RemoveDuplicates => "distinct_rows",
        }
    }

    /// The step's `SELECT`, reading `from`.
    fn select(&self, from: &str) -> String {
        let q = |c: &str| quote_identifier(c);
        let replace =
            |c: &str, expr: String| format!("SELECT * REPLACE ({expr} AS {}) FROM {from}", q(c));
        match self {
            Self::Rename { column, to } => {
                format!("SELECT * RENAME ({} AS {}) FROM {from}", q(column), q(to))
            }
            Self::Remove { column } => format!("SELECT * EXCLUDE ({}) FROM {from}", q(column)),
            Self::Convert { column, to } => {
                replace(column, format!("TRY_CAST({} AS {})", q(column), to.sql()))
            }
            Self::Fill { column, value } => replace(
                column,
                format!("coalesce({}, {})", q(column), quote_string(value)),
            ),
            Self::Trim { column } => replace(column, format!("trim({})", q(column))),
            Self::Replace { column, find, with } => replace(
                column,
                format!(
                    "replace({}, {}, {})",
                    q(column),
                    quote_string(find),
                    quote_string(with)
                ),
            ),
            Self::Split {
                column,
                separator,
                parts,
            } => {
                let pieces: Vec<String> = (1..=(*parts).max(1))
                    .map(|i| {
                        format!(
                            "string_split({}, {})[{i}] AS {}",
                            q(column),
                            quote_string(separator),
                            q(&format!("{column}_{i}"))
                        )
                    })
                    .collect();
                format!("SELECT *, {} FROM {from}", pieces.join(", "))
            }
            Self::RemoveEmpty { column } => {
                format!("SELECT * FROM {from} WHERE {} IS NOT NULL", q(column))
            }
            Self::RemoveDuplicates => format!("SELECT DISTINCT * FROM {from}"),
        }
    }
}

/// One query running `steps` in order over `source`, a table expression
/// (a view name or a `read_parquet(...)` call). Without steps it is
/// `SELECT * FROM source`.
#[must_use]
pub fn compile(source: &str, steps: &[Step]) -> String {
    if steps.is_empty() {
        return format!("SELECT * FROM {source}");
    }
    let mut used: HashMap<&str, usize> = HashMap::new();
    let mut sql = String::from("WITH\n");
    let mut from = source.to_owned();
    for (i, step) in steps.iter().enumerate() {
        let seen = used.entry(step.name()).or_default();
        *seen += 1;
        let name = if *seen == 1 {
            step.name().to_owned()
        } else {
            format!("{}_{seen}", step.name())
        };
        let comma = if i + 1 < steps.len() { "," } else { "" };
        let _ = write!(
            sql,
            "-- {}\n{name} AS (\n    {}\n){comma}\n",
            one_line(&step.describe()),
            step.select(&from)
        );
        from = name;
    }
    let _ = write!(sql, "SELECT * FROM {from}");
    sql
}

/// `text` on one line, so it stays inside a `--` comment.
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(s: &str) -> String {
        s.to_owned()
    }

    #[test]
    fn compiles_steps_to_a_readable_chain() {
        let sql = compile(
            "trips",
            &[
                Step::Rename {
                    column: col("fare_usd"),
                    to: col("fare"),
                },
                Step::Fill {
                    column: col("tip"),
                    value: col("0"),
                },
                Step::Fill {
                    column: col("rating"),
                    value: col("it's"),
                },
                Step::RemoveDuplicates,
            ],
        );
        assert_eq!(
            sql,
            "WITH\n\
             -- Rename fare_usd to fare\n\
             renamed AS (\n    SELECT * RENAME (\"fare_usd\" AS \"fare\") FROM trips\n),\n\
             -- Fill empty tip with 0\n\
             filled AS (\n    SELECT * REPLACE (coalesce(\"tip\", '0') AS \"tip\") FROM renamed\n),\n\
             -- Fill empty rating with it's\n\
             filled_2 AS (\n    SELECT * REPLACE (coalesce(\"rating\", 'it''s') AS \"rating\") FROM filled\n),\n\
             -- Remove duplicate rows\n\
             distinct_rows AS (\n    SELECT DISTINCT * FROM filled_2\n)\n\
             SELECT * FROM distinct_rows",
        );
        assert_eq!(compile("t", &[]), "SELECT * FROM t", "no steps");
    }

    #[test]
    fn describes_every_step() {
        let steps = [
            Step::Remove { column: col("a") },
            Step::Convert {
                column: col("a"),
                to: Type::Timestamp,
            },
            Step::Trim { column: col("a") },
            Step::Replace {
                column: col("a"),
                find: col("x"),
                with: col("y"),
            },
            Step::Split {
                column: col("a"),
                separator: col(","),
                parts: 2,
            },
            Step::RemoveEmpty { column: col("a") },
        ];
        let described: Vec<String> = steps.iter().map(Step::describe).collect();
        assert_eq!(
            described,
            [
                "Remove column a",
                "Convert a to Date and time",
                "Trim spaces in a",
                "Replace \"x\" with \"y\" in a",
                "Split a on \",\" into 2",
                "Remove rows where a is empty",
            ],
        );
        assert!(steps.iter().all(|s| s.column() == Some("a")), "columns");
        assert_eq!(Step::RemoveDuplicates.column(), None, "whole rows");
        let rename = Step::Rename {
            column: col("a"),
            to: col("b"),
        };
        assert_eq!(rename.renames("a").as_deref(), Some("b"), "renamed");
        assert_eq!(rename.renames("c").as_deref(), Some("c"), "another column");
        assert_eq!(steps[0].renames("a"), None, "removed");
        let types: Vec<&str> = Type::ALL.iter().map(|t| t.sql()).collect();
        assert_eq!(types.len(), 6, "{types:?}");
    }

    #[test]
    fn comments_stay_on_one_line() {
        let sql = compile(
            "t",
            &[Step::Rename {
                column: col("a"),
                to: col("b\nDROP TABLE x"),
            }],
        );
        assert!(
            sql.starts_with("WITH\n-- Rename a to b DROP TABLE x\n"),
            "the name cannot leave its comment: {sql}"
        );
    }
}
