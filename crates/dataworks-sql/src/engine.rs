// SPDX-License-Identifier: Apache-2.0
//! The DuckDB engine behind SQL consoles.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use dataworks_data::{Dataset, Format};
use duckdb::Connection;

use crate::complete::{ColumnInfo, TableInfo};
use crate::lex;
use crate::names::{identifier, quote_identifier, quote_string};
use crate::recipe::{self, Step};
use crate::{Result, SqlError};

/// Statements that produce rows, by first word.
const ROW_STATEMENTS: [&str; 11] = [
    "DESCRIBE",
    "EXPLAIN",
    "FROM",
    "PIVOT",
    "SELECT",
    "SHOW",
    "SUMMARIZE",
    "TABLE",
    "UNPIVOT",
    "VALUES",
    "WITH",
];

/// What the last statement of a run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Rows, written to a Parquet file that opens as a lazy dataset.
    Rows {
        /// The result file.
        path: PathBuf,
        /// Number of rows.
        rows: u64,
    },
    /// A statement without rows (DDL, `INSERT`, `SET`, ...): rows changed.
    Changed(usize),
}

/// The result of running a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// What the last statement produced.
    pub outcome: Outcome,
    /// How many statements ran.
    pub statements: usize,
    /// Wall-clock time for the whole script.
    pub elapsed: Duration,
}

/// An in-memory DuckDB database with workspace files as views.
///
/// Query results are written to Parquet under `<state>/results`, so the grid
/// pages through them lazily, however large they are. Formats DuckDB cannot
/// read itself are converted once to Parquet under `<state>/cache`.
pub struct Engine {
    conn: Connection,
    results: PathBuf,
    cache: PathBuf,
    next_result: u64,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("results", &self.results)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Opens an empty database keeping its files under `state`. Results left
    /// by an earlier session are removed.
    ///
    /// # Errors
    ///
    /// Fails if the folders cannot be created or DuckDB cannot start.
    pub fn open(state: &Path) -> Result<Self> {
        let results = state.join("results");
        let cache = state.join("cache");
        if results.exists() {
            fs::remove_dir_all(&results).map_err(|e| SqlError::io(&results, e))?;
        }
        for dir in [&results, &cache] {
            fs::create_dir_all(dir).map_err(|e| SqlError::io(dir, e))?;
        }
        Ok(Self {
            conn: Connection::open_in_memory()?,
            results,
            cache,
            next_result: 0,
        })
    }

    /// Creates (or replaces) a view `name` over the file at `path`.
    ///
    /// # Errors
    ///
    /// Fails if the format is unsupported or DuckDB cannot read the file.
    pub fn register(&self, name: &str, path: &Path) -> Result<()> {
        let source = self.reader(path)?;
        self.conn.execute_batch(&format!(
            "CREATE OR REPLACE VIEW {} AS SELECT * FROM {source}",
            quote_identifier(name)
        ))?;
        Ok(())
    }

    /// Removes the view `name`, if there is one.
    ///
    /// # Errors
    ///
    /// Fails if DuckDB rejects the statement.
    pub fn unregister(&self, name: &str) -> Result<()> {
        self.conn
            .execute_batch(&format!("DROP VIEW IF EXISTS {}", quote_identifier(name)))?;
        Ok(())
    }

    /// Attaches the DuckDB database file at `path`, read-only, as `name`,
    /// replacing an earlier attachment so changes to the file show.
    ///
    /// # Errors
    ///
    /// Fails if the file is not a DuckDB database or another program holds
    /// it open for writing.
    pub fn attach(&self, name: &str, path: &Path) -> Result<()> {
        self.detach(name)?;
        self.conn.execute_batch(&format!(
            "ATTACH {} AS {} (READ_ONLY)",
            quote_string(&path.to_string_lossy()),
            quote_identifier(name)
        ))?;
        Ok(())
    }

    /// Detaches the database `name`, if attached.
    ///
    /// # Errors
    ///
    /// Fails if DuckDB rejects the statement.
    pub fn detach(&self, name: &str) -> Result<()> {
        self.conn.execute_batch(&format!(
            "DETACH DATABASE IF EXISTS {}",
            quote_identifier(name)
        ))?;
        Ok(())
    }

    /// Every table and view with its columns, for completion: workspace
    /// views, anything a console created, and the tables of attached
    /// databases.
    ///
    /// # Errors
    ///
    /// Fails if DuckDB cannot list its catalog.
    pub fn catalog(&self) -> Result<Vec<TableInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT CASE WHEN table_catalog = current_database() THEN NULL \
             ELSE table_catalog END, table_name, column_name, data_type \
             FROM information_schema.columns \
             WHERE table_schema = 'main' AND table_catalog NOT IN ('system', 'temp') \
             ORDER BY table_catalog <> current_database(), table_catalog, table_name, \
             ordinal_position",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out: Vec<TableInfo> = Vec::new();
        for row in rows {
            let (database, table, name, dtype) = row?;
            let column = ColumnInfo {
                name,
                dtype: dtype.to_lowercase(),
            };
            match out.last_mut() {
                Some(t) if t.name == table && t.database == database => t.columns.push(column),
                _ => out.push(TableInfo {
                    database,
                    name: table,
                    columns: vec![column],
                }),
            }
        }
        Ok(out)
    }

    /// Runs every statement in `sql`, in order. If the last one produces
    /// rows they are written to a new result file.
    ///
    /// # Errors
    ///
    /// Fails on the first statement DuckDB rejects, or if `sql` holds none.
    pub fn run(&mut self, sql: &str) -> Result<Run> {
        let start = Instant::now();
        let ranges = lex::statements(sql);
        let Some((last, before)) = ranges.split_last() else {
            return Err(SqlError::Empty);
        };
        for r in before {
            self.conn.execute_batch(&sql[r.clone()])?;
        }
        let stmt = &sql[last.clone()];
        let outcome = if returns_rows(stmt) {
            self.next_result += 1;
            let path = self
                .results
                .join(format!("result-{}.parquet", self.next_result));
            let rows = self.conn.execute(
                &format!(
                    "COPY ({stmt}) TO {} (FORMAT parquet)",
                    quote_string(&path.to_string_lossy())
                ),
                [],
            )?;
            self.make_readable(&path)?;
            Outcome::Rows {
                path,
                rows: u64::try_from(rows).unwrap_or(u64::MAX),
            }
        } else {
            Outcome::Changed(self.conn.execute(stmt, [])?)
        };
        Ok(Run {
            outcome,
            statements: ranges.len(),
            elapsed: start.elapsed(),
        })
    }

    /// Rewrites columns of types the grid cannot read (intervals, UUIDs,
    /// unions, ...) in the result at `path` as text. Most results need no
    /// rewrite; checking reads only the file's metadata.
    fn make_readable(&self, path: &Path) -> Result<()> {
        let source = format!("read_parquet({})", quote_string(&path.to_string_lossy()));
        let mut stmt = self
            .conn
            .prepare(&format!("DESCRIBE SELECT * FROM {source}"))?;
        let columns =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut text = Vec::new();
        for c in columns {
            let (name, dtype) = c?;
            if !readable(&dtype) {
                let q = quote_identifier(&name);
                text.push(format!("CAST({q} AS VARCHAR) AS {q}"));
            }
        }
        if text.is_empty() {
            return Ok(());
        }
        let partial = path.with_extension("partial");
        self.conn.execute_batch(&format!(
            "COPY (SELECT * REPLACE ({}) FROM {source}) TO {} (FORMAT parquet)",
            text.join(", "),
            quote_string(&partial.to_string_lossy())
        ))?;
        fs::rename(&partial, path).map_err(|e| SqlError::io(path, e))
    }

    /// Rows of the file at `path` matching `condition` (a `WHERE` clause),
    /// sorted by `order` (an `ORDER BY` clause); either may be empty.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read or DuckDB rejects the clauses.
    pub fn filter(&mut self, path: &Path, condition: &str, order: &str) -> Result<Run> {
        self.clean(path, &[], condition, order)
    }

    /// Rows of the file at `path` after cleaning `steps`, then filtered by
    /// `condition` and sorted by `order` as in [`Engine::filter`].
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read or DuckDB rejects a step or clause.
    pub fn clean(
        &mut self,
        path: &Path,
        steps: &[Step],
        condition: &str,
        order: &str,
    ) -> Result<Run> {
        let mut source = self.reader(path)?;
        if !steps.is_empty() {
            source = format!("(\n{}\n) AS cleaned", recipe::compile(&source, steps));
        }
        self.run(&filtered(&source, condition, order))
    }

    /// A DuckDB table expression reading the file at `path`.
    fn reader(&self, path: &Path) -> Result<String> {
        let format = Format::from_path(path).ok_or_else(|| SqlError::Unsupported(path.into()))?;
        let file = |p: &Path| quote_string(&p.to_string_lossy());
        Ok(match format {
            Format::Parquet => format!("read_parquet({})", file(path)),
            Format::Csv => format!("read_csv({})", file(path)),
            Format::Tsv => format!("read_csv({}, delim = '\\t')", file(path)),
            Format::Json => format!("read_json({}, format = 'array')", file(path)),
            Format::NdJson => format!("read_json({}, format = 'newline_delimited')", file(path)),
            Format::ArrowIpc | Format::Spreadsheet => {
                format!("read_parquet({})", file(&self.cached(path)?))
            }
        })
    }

    /// A Parquet copy of `path`, converted once and reused until the file
    /// changes.
    fn cached(&self, path: &Path) -> Result<PathBuf> {
        let meta = fs::metadata(path).map_err(|e| SqlError::io(path, e))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let mut hasher = DefaultHasher::new();
        (path, meta.len(), modified).hash(&mut hasher);
        let stem = identifier(&path.file_stem().unwrap_or_default().to_string_lossy());
        let out = self
            .cache
            .join(format!("{stem}-{:016x}.parquet", hasher.finish()));
        if !out.exists() {
            let partial = out.with_extension("partial");
            Dataset::open(path)?.write_parquet(&partial)?;
            fs::rename(&partial, &out).map_err(|e| SqlError::io(&out, e))?;
        }
        Ok(out)
    }
}

/// `SELECT * FROM source`, with the clauses that are not blank. A trailing
/// semicolon is dropped, as people often type one.
fn filtered(source: &str, condition: &str, order: &str) -> String {
    let clean = |c: &str| c.trim().trim_end_matches(';').trim().to_owned();
    let mut sql = format!("SELECT * FROM {source}");
    for (keyword, clause) in [("WHERE", clean(condition)), ("ORDER BY", clean(order))] {
        if !clause.is_empty() {
            sql = format!("{sql} {keyword} {clause}");
        }
    }
    sql
}

/// Whether the grid can read a column of DuckDB type `dtype` from Parquet.
fn readable(dtype: &str) -> bool {
    let t = dtype.to_ascii_uppercase();
    let words: Vec<&str> = t
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &str| words.contains(&w);
    !(has("INTERVAL")
        || has("UUID")
        || has("UNION")
        || has("MAP")
        || has("BIT")
        || has("BIGNUM")
        || has("VARINT")
        || t.contains("TIME WITH TIME ZONE")
        || has("TIMETZ"))
}

/// Whether `statement` produces rows to show in a grid.
#[must_use]
pub fn returns_rows(statement: &str) -> bool {
    lex::first_word(statement).is_some_and(|w| ROW_STATEMENTS.binary_search(&w.as_str()).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataworks_data::polars::df;
    use dataworks_data::polars::prelude::{IpcWriter, SerWriter};

    struct Fixture {
        dir: tempfile::TempDir,
        engine: Engine,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let engine = Engine::open(&dir.path().join(".dataworks")).unwrap();
            Self { dir, engine }
        }

        fn file(&self, name: &str, body: &str) -> PathBuf {
            let p = self.dir.path().join(name);
            fs::write(&p, body).unwrap();
            p
        }

        fn rows_err(&mut self, sql: &str) -> bool {
            self.engine.run(sql).is_err()
        }

        fn rows(&mut self, sql: &str) -> Dataset {
            match self.engine.run(sql).unwrap().outcome {
                Outcome::Rows { path, .. } => Dataset::open(path).unwrap(),
                Outcome::Changed(n) => panic!("expected rows from {sql}, got {n} changed"),
            }
        }
    }

    /// Writes a DuckDB database file holding `sql`'s tables.
    fn database(path: &Path, sql: &str) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    #[test]
    fn attaches_database_files() {
        let mut fx = Fixture::new();
        let db = fx.dir.path().join("shop.duckdb");
        database(
            &db,
            "CREATE TABLE orders AS SELECT range AS id FROM range(3);",
        );
        fx.engine.attach("shop", &db).unwrap();
        let n = fx.rows("SELECT count(*) AS n FROM shop.orders");
        assert_eq!(
            n.page(0, 1).unwrap().rows[0][0].as_deref(),
            Some("3"),
            "rows"
        );
        let catalog = fx.engine.catalog().unwrap();
        assert_eq!(catalog.len(), 1, "one table: {catalog:?}");
        assert_eq!(catalog[0].database.as_deref(), Some("shop"), "qualified");
        assert_eq!(catalog[0].name, "orders", "name");

        // Re-attaching shows what changed in the file.
        fx.engine.detach("shop").unwrap();
        database(&db, "CREATE TABLE customers (name VARCHAR);");
        fx.engine.attach("shop", &db).unwrap();
        fx.engine.attach("shop", &db).unwrap();
        let names: Vec<String> = fx
            .engine
            .catalog()
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["customers", "orders"], "new table seen");
        fx.engine.run("CREATE TABLE mine (x INTEGER)").unwrap();
        let first = fx.engine.catalog().unwrap().remove(0);
        assert_eq!(
            (first.database, first.name.as_str()),
            (None, "mine"),
            "own tables first"
        );

        assert!(
            fx.engine.run("INSERT INTO shop.orders VALUES (9)").is_err(),
            "read-only"
        );
        fx.engine.detach("shop").unwrap();
        fx.engine.detach("shop").unwrap();
        assert!(fx.rows_err("SELECT * FROM shop.orders"), "detached");
        let bogus = fx.file("bogus.duckdb", "not a database");
        assert!(fx.engine.attach("bogus", &bogus).is_err(), "not a database");
    }

    #[test]
    fn registers_every_format_as_a_view() {
        let mut fx = Fixture::new();
        let csv = fx.file("trips.csv", "id,fare\n1,2.5\n2,4.0\n3,1.0\n");
        let tsv = fx.file("zones.tsv", "id\tname\n1\tMidtown\n");
        let json = fx.file("a.json", r#"[{"x": 1}, {"x": 2}]"#);
        let ndjson = fx.file("b.ndjson", "{\"x\": 1}\n{\"x\": 2}\n{\"x\": 3}\n");
        let mut df = df!("k" => [1_i64, 2, 3, 4]).unwrap();
        let arrow = fx.dir.path().join("c.arrow");
        IpcWriter::new(fs::File::create(&arrow).unwrap())
            .finish(&mut df)
            .unwrap();
        let parquet = fx.dir.path().join("d.parquet");
        Dataset::open(&csv)
            .unwrap()
            .write_parquet(&parquet)
            .unwrap();
        for (name, path, rows) in [
            ("trips", &csv, 3),
            ("zones", &tsv, 1),
            ("a", &json, 2),
            ("b", &ndjson, 3),
            ("c", &arrow, 4),
            ("d", &parquet, 3),
        ] {
            fx.engine.register(name, path).unwrap();
            let got = fx.rows(&format!("SELECT * FROM {name}"));
            assert_eq!(got.row_count(), rows, "{name} rows");
        }
        let sum = fx.rows("SELECT sum(fare) AS total FROM trips");
        assert_eq!(sum.columns()[0].name, "total", "named result column");
        assert_eq!(
            sum.page(0, 1).unwrap().rows[0][0].as_deref(),
            Some("7.5"),
            "query over a view"
        );
        // Converted formats are cached once per file version.
        fx.engine.register("c", &arrow).unwrap();
        let cached = fs::read_dir(&fx.engine.cache).unwrap().count();
        assert_eq!(cached, 1, "one cached copy");
        let err = fx.engine.register("x", &fx.file("notes.txt", "hi"));
        assert!(
            matches!(err, Err(SqlError::Unsupported(_))),
            "unsupported type"
        );
        let missing = fx.engine.register("m", &fx.dir.path().join("gone.arrow"));
        assert!(matches!(missing, Err(SqlError::Io { .. })), "missing file");
        fx.engine.unregister("trips").unwrap();
        fx.engine.unregister("trips").unwrap();
        let names: Vec<String> = fx
            .engine
            .catalog()
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert!(!names.contains(&"trips".to_owned()), "dropped: {names:?}");
        assert!(names.contains(&"zones".to_owned()), "others kept");
    }

    #[test]
    fn runs_scripts() {
        let mut fx = Fixture::new();
        let run = fx
            .engine
            .run("CREATE TABLE t AS SELECT 1 AS x; INSERT INTO t VALUES (2), (3);\nSELECT * FROM t ORDER BY x;")
            .unwrap();
        assert_eq!(run.statements, 3, "every statement ran");
        let Outcome::Rows { path, rows } = run.outcome else {
            panic!("rows expected");
        };
        assert_eq!(rows, 3, "row count reported");
        assert!(
            path.starts_with(&fx.engine.results),
            "written under results"
        );
        assert_eq!(
            fx.engine
                .run("INSERT INTO t VALUES (4), (5)")
                .unwrap()
                .outcome,
            Outcome::Changed(2),
            "rows changed"
        );
        assert_eq!(
            fx.engine.run("CREATE VIEW v AS SELECT 1").unwrap().outcome,
            Outcome::Changed(0),
            "DDL"
        );
        for sql in [
            "DESCRIBE t",
            "SHOW TABLES",
            "SUMMARIZE t",
            "FROM t",
            "VALUES (1), (2)",
            "WITH a AS (SELECT 1 AS y) SELECT * FROM a",
            "TABLE t",
        ] {
            assert!(fx.rows(sql).row_count() > 0, "{sql} returns rows");
        }
        let catalog = fx.engine.catalog().unwrap();
        let names: Vec<&str> = catalog.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["t", "v"], "tables and views, sorted");
        assert_eq!(
            catalog[0].columns,
            [ColumnInfo {
                name: "x".into(),
                dtype: "integer".into()
            }],
            "columns with lower-case types"
        );
        let second = fx.rows("SELECT 42");
        assert_ne!(
            second.path(),
            Some(path.as_path()),
            "each run gets a new file"
        );
        assert!(
            matches!(fx.engine.run(" -- nothing\n"), Err(SqlError::Empty)),
            "empty"
        );
        let err = fx.engine.run("SELECT (1").unwrap_err();
        assert!(matches!(err, SqlError::DuckDb(_)), "syntax error");
        assert!(
            err.to_string().contains("syntax"),
            "readable message: {err}"
        );
        assert!(
            fx.engine.run("SELECT 1; SELECT (2; SELECT 3").is_err(),
            "stops at failure"
        );
    }

    #[test]
    fn opens_every_duckdb_type() {
        let mut fx = Fixture::new();
        let ds = fx.rows(
            "SELECT 1.5 AS dec, 1::TINYINT AS i8, 2::SMALLINT AS i16, 3::UTINYINT AS u8, \
             4::USMALLINT AS u16, 5::HUGEINT AS i128, {'a': 1} AS s, [1, 2] AS l, \
             [1, 2]::INTEGER[2] AS arr, DATE '2025-01-02' AS d, TIMESTAMP '2025-01-02 03:04' AS ts, \
             INTERVAL 1 DAY AS iv, uuid() AS id, 'x'::BLOB AS b, true AS t",
        );
        assert_eq!(ds.row_count(), 1, "one row");
        let page = ds.page(0, 1).unwrap();
        assert_eq!(
            page.rows[0][0].as_deref(),
            Some("1.5"),
            "decimal shown as written"
        );
        assert!(
            page.rows[0].iter().all(Option::is_some),
            "every value shown"
        );
        for i in 0..ds.columns().len() {
            let _profile = ds.profile(i).unwrap();
        }
    }

    #[test]
    fn filters_files() {
        let mut fx = Fixture::new();
        let csv = fx.file("trips.csv", "id,fare\n1,2.5\n2,4.0\n3,1.0\n");
        let run = fx
            .engine
            .filter(&csv, "fare > 1.5 ", " fare DESC;")
            .unwrap();
        let Outcome::Rows { path, rows } = run.outcome else {
            panic!("rows expected");
        };
        assert_eq!(rows, 2, "filtered");
        let ds = Dataset::open(path).unwrap();
        assert_eq!(
            ds.page(0, 1).unwrap().rows[0][1].as_deref(),
            Some("4"),
            "sorted"
        );
        let all = fx.engine.filter(&csv, "", "  ").unwrap();
        assert!(
            matches!(all.outcome, Outcome::Rows { rows: 3, .. }),
            "blank clauses keep every row"
        );
        assert!(
            fx.engine.filter(&csv, "nope > 1", "").is_err(),
            "bad clause"
        );
        assert_eq!(
            filtered("t", "a = 1;", ""),
            "SELECT * FROM t WHERE a = 1",
            "trailing semicolon dropped"
        );
    }

    #[test]
    fn cleans_files_with_every_step() {
        use crate::recipe::Type;
        let mut fx = Fixture::new();
        let csv = fx.file(
            "people.csv",
            "id,name,score,tags,note\n1, Ann ,7,a;b,x\n2,Bo,,c,y\n2,Bo,,c,y\n3,Cy,9,d;e;f,\n",
        );
        let c = |s: &str| s.to_owned();
        let steps = [
            Step::RemoveDuplicates,
            Step::Trim { column: c("name") },
            Step::Replace {
                column: c("name"),
                find: c("Cy"),
                with: c("Cyd"),
            },
            Step::Fill {
                column: c("score"),
                value: c("0"),
            },
            Step::Convert {
                column: c("score"),
                to: Type::Decimal,
            },
            Step::Split {
                column: c("tags"),
                separator: c(";"),
                parts: 2,
            },
            Step::RemoveEmpty { column: c("note") },
            Step::Remove { column: c("tags") },
            Step::Rename {
                column: c("id"),
                to: c("person"),
            },
        ];
        let run = fx.engine.clean(&csv, &steps, "", "person").unwrap();
        let Outcome::Rows { path, rows } = run.outcome else {
            panic!("rows expected");
        };
        assert_eq!(rows, 2, "a duplicate and an empty note removed");
        let ds = Dataset::open(path).unwrap();
        let names: Vec<&str> = ds.columns().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["person", "name", "score", "note", "tags_1", "tags_2"],
            "renamed in place, split pieces last"
        );
        assert_eq!(
            ds.columns()[2].kind,
            dataworks_data::ColumnKind::Float,
            "converted"
        );
        let page = ds.page(0, 2).unwrap();
        let row =
            |i: usize| -> Vec<Option<&str>> { page.rows[i].iter().map(Option::as_deref).collect() };
        assert_eq!(
            row(0),
            [
                Some("1"),
                Some("Ann"),
                Some("7"),
                Some("x"),
                Some("a"),
                Some("b")
            ],
            "trimmed, converted, split"
        );
        assert_eq!(
            row(1),
            [Some("2"), Some("Bo"), Some("0"), Some("y"), Some("c"), None],
            "filled; a missing piece is empty"
        );
    }

    #[test]
    fn cleaning_failures() {
        use crate::recipe::Type;
        let mut fx = Fixture::new();
        let csv = fx.file("people.csv", "id,name\n1,Ann\n2,Bo\n");
        let c = |s: &str| s.to_owned();
        // Values that do not convert become empty instead of failing.
        let dates = [Step::Convert {
            column: c("name"),
            to: Type::Date,
        }];
        let run = fx.engine.clean(&csv, &dates, "name IS NULL", "").unwrap();
        assert!(
            matches!(run.outcome, Outcome::Rows { rows: 2, .. }),
            "all empty"
        );
        let bad = [Step::Trim { column: c("nope") }];
        assert!(
            fx.engine.clean(&csv, &bad, "", "").is_err(),
            "unknown column"
        );
    }

    #[test]
    fn knows_readable_types() {
        for ok in [
            "BIGINT",
            "DECIMAL(9,2)",
            "STRUCT(a INTEGER)",
            "TIMESTAMP WITH TIME ZONE",
            "BLOB",
        ] {
            assert!(readable(ok), "{ok}");
        }
        for no in [
            "INTERVAL",
            "UUID",
            "STRUCT(i INTERVAL)",
            "MAP(VARCHAR, INTEGER)",
            "TIME WITH TIME ZONE",
            "BIT",
        ] {
            assert!(!readable(no), "{no}");
        }
    }

    #[test]
    fn starts_clean() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".dataworks");
        let mut engine = Engine::open(&state).unwrap();
        let _run = engine.run("SELECT 1").unwrap();
        assert_eq!(
            fs::read_dir(state.join("results")).unwrap().count(),
            1,
            "one result"
        );
        let _again = Engine::open(&state).unwrap();
        assert_eq!(
            fs::read_dir(state.join("results")).unwrap().count(),
            0,
            "stale results removed"
        );
        let blocked = dir.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(
            matches!(Engine::open(&blocked), Err(SqlError::Io { .. })),
            "state path is a file"
        );
        assert!(format!("{engine:?}").contains("results"), "debug output");
    }

    #[test]
    fn classifies_statements() {
        for yes in [
            "select 1",
            "  WITH x AS (SELECT 1) SELECT * FROM x",
            "(SELECT 1)",
            "from t",
            "show tables",
        ] {
            assert!(returns_rows(yes), "{yes}");
        }
        for no in [
            "CREATE TABLE t (x INT)",
            "insert into t values (1)",
            "SET threads = 2",
            "",
        ] {
            assert!(!returns_rows(no), "{no}");
        }
    }
}
