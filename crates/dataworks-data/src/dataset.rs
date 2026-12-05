// SPDX-License-Identifier: Apache-2.0
//! The [`Dataset`] type: one opened table, lazily or eagerly backed.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use polars::prelude::*;

use crate::cell::{Cell, align_decimals, format_value};
use crate::error::DataError;
use crate::excel;
use crate::format::Format;
use crate::profile::{self, ColumnProfile};

/// Broad column category, used for icons, alignment and profiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnKind {
    /// Signed or unsigned integers.
    Integer,
    /// Floating point or decimal numbers.
    Float,
    /// UTF-8 text, categoricals and enums.
    Text,
    /// Booleans.
    Boolean,
    /// Dates, datetimes, times and durations.
    Temporal,
    /// Lists, structs, binary and anything else.
    Other,
}

impl ColumnKind {
    fn of(dtype: &DataType) -> Self {
        if dtype.is_integer() {
            Self::Integer
        } else if dtype.is_float() || dtype.is_decimal() {
            Self::Float
        } else if dtype.is_bool() {
            Self::Boolean
        } else if dtype.is_temporal() {
            Self::Temporal
        } else if dtype.is_string() || dtype.is_categorical() || dtype.is_enum() {
            Self::Text
        } else {
            Self::Other
        }
    }

    /// Whether values are numeric (right-aligned, histogram-able).
    #[must_use]
    pub const fn is_numeric(self) -> bool {
        matches!(self, Self::Integer | Self::Float)
    }
}

/// Schema entry for one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Column name.
    pub name: String,
    /// Broad category.
    pub kind: ColumnKind,
    /// Precise engine type, e.g. `datetime[ms]`.
    pub dtype: String,
}

/// A window of formatted rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    /// Index of the first row in the page.
    pub offset: u64,
    /// Rows, each with one cell per column.
    pub rows: Vec<Vec<Cell>>,
}

impl Page {
    /// Whether row `index` (absolute) is inside this page.
    #[must_use]
    pub fn contains(&self, index: u64) -> bool {
        index >= self.offset && index - self.offset < self.rows.len() as u64
    }

    /// The row at absolute `index`, if loaded.
    #[must_use]
    pub fn row(&self, index: u64) -> Option<&[Cell]> {
        let i = usize::try_from(index.checked_sub(self.offset)?).ok()?;
        self.rows.get(i).map(Vec::as_slice)
    }
}

#[derive(Clone)]
enum Source {
    /// Fully materialized in memory.
    Eager(DataFrame),
    /// Scanned on demand with slice and projection push-down.
    Lazy(Box<LazyFrame>),
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Eager(_) => "Eager",
            Self::Lazy(_) => "Lazy",
        })
    }
}

/// An opened table.
#[derive(Debug, Clone)]
pub struct Dataset {
    name: String,
    path: Option<PathBuf>,
    format: Option<Format>,
    source: Source,
    columns: Vec<Column>,
    row_count: u64,
    byte_size: u64,
}

impl Dataset {
    /// Opens a file, detecting its format from the extension.
    ///
    /// Parquet and Arrow IPC files are scanned lazily (only metadata is read
    /// up front); other formats are parsed into memory in parallel.
    ///
    /// # Errors
    ///
    /// Fails if the format is unsupported, the file cannot be read, or the
    /// contents cannot be parsed.
    pub fn open(path: impl AsRef<Path>) -> crate::Result<Self> {
        let path = path.as_ref();
        let format = Format::from_path(path).ok_or_else(|| DataError::Unsupported(path.into()))?;
        let io = |source| DataError::Io {
            path: path.into(),
            source,
        };
        let byte_size = std::fs::metadata(path).map_err(io)?.len();
        let source = match format {
            Format::Csv | Format::Tsv => Source::Eager(read_delimited(path, format, None)?),
            Format::Json | Format::NdJson => {
                let file = File::open(path).map_err(io)?;
                let json_format = if format == Format::Json {
                    JsonFormat::Json
                } else {
                    JsonFormat::JsonLines
                };
                Source::Eager(
                    JsonReader::new(file)
                        .with_json_format(json_format)
                        .finish()?,
                )
            }
            Format::Parquet => Source::Lazy(Box::new(LazyFrame::scan_parquet(
                PlRefPath::try_from_path(path)?,
                ScanArgsParquet::default(),
            )?)),
            Format::ArrowIpc => Source::Lazy(Box::new(LazyFrame::scan_ipc(
                PlRefPath::try_from_path(path)?,
                IpcScanOptions::default(),
                UnifiedScanArgs::default(),
            )?)),
            Format::Spreadsheet => Source::Eager(excel::read_first_sheet(path)?),
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut ds = Self::from_source(name, source)?;
        ds.path = Some(path.to_path_buf());
        ds.format = Some(format);
        ds.byte_size = byte_size;
        Ok(ds)
    }

    /// Reads only the column schema of a file, as cheaply as the format allows.
    ///
    /// Parquet and Arrow IPC read metadata; CSV and TSV infer types from the
    /// first [`SCHEMA_SAMPLE_ROWS`] rows; other formats are parsed in full, so
    /// callers should bound the file size they pass.
    ///
    /// # Errors
    ///
    /// Fails like [`Dataset::open`].
    pub fn read_schema(path: impl AsRef<Path>) -> crate::Result<Vec<Column>> {
        let path = path.as_ref();
        match Format::from_path(path) {
            Some(format @ (Format::Csv | Format::Tsv)) => {
                let df = read_delimited(path, format, Some(SCHEMA_SAMPLE_ROWS))?;
                Ok(columns_of(df.schema()))
            }
            _ => Ok(Self::open(path)?.columns),
        }
    }

    /// Wraps an in-memory frame (e.g. one streamed from a language agent).
    ///
    /// # Errors
    ///
    /// Infallible for eager frames today; kept fallible for API stability.
    pub fn from_frame(name: impl Into<String>, df: DataFrame) -> crate::Result<Self> {
        Self::from_source(name.into(), Source::Eager(df))
    }

    fn from_source(name: String, mut source: Source) -> crate::Result<Self> {
        let (schema, row_count) = match &mut source {
            Source::Eager(df) => (Arc::clone(df.schema()), df.height() as u64),
            Source::Lazy(lf) => {
                let schema = lf.collect_schema()?;
                let n = lf.clone().select([len()]).collect()?;
                let rows = n.columns().first().and_then(|c| c.get(0).ok());
                let rows = rows.and_then(|v| v.extract::<u64>()).unwrap_or(0);
                (schema, rows)
            }
        };
        let columns = columns_of(&schema);
        Ok(Self {
            name,
            path: None,
            format: None,
            source,
            columns,
            row_count,
            byte_size: 0,
        })
    }

    /// Display name (file name for opened files).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Source path, if opened from a file.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Detected format, if opened from a file.
    #[must_use]
    pub const fn format(&self) -> Option<Format> {
        self.format
    }

    /// Column schema.
    #[must_use]
    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// Total number of rows.
    #[must_use]
    pub const fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Size of the source file in bytes (0 for in-memory frames).
    #[must_use]
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    /// Whether the dataset is scanned lazily from disk.
    #[must_use]
    pub const fn is_lazy(&self) -> bool {
        matches!(self.source, Source::Lazy(_))
    }

    /// Reads and formats rows `[offset, offset + len)`, clamped to the table.
    ///
    /// # Errors
    ///
    /// Fails if a lazy scan fails (e.g. the file changed on disk).
    pub fn page(&self, offset: u64, len: usize) -> crate::Result<Page> {
        let offset = offset.min(self.row_count);
        let start = i64::try_from(offset).unwrap_or(i64::MAX);
        let df = match &self.source {
            Source::Eager(df) => df.slice(start, len),
            Source::Lazy(lf) => {
                let len = IdxSize::try_from(len).unwrap_or(IdxSize::MAX);
                lf.clone().slice(start, len).collect()?
            }
        };
        let cols = df.columns();
        let mut rows: Vec<Vec<Cell>> = (0..df.height())
            .map(|r| {
                cols.iter()
                    .map(|c| c.get(r).ok().as_ref().and_then(format_value))
                    .collect()
            })
            .collect();
        for (i, c) in cols.iter().enumerate() {
            if c.dtype().is_float() {
                align_decimals(&mut rows, i);
            }
        }
        Ok(Page { offset, rows })
    }

    /// Writes every row to a Parquet file at `path`, for engines that read
    /// Parquet but not this dataset's own format.
    ///
    /// # Errors
    ///
    /// Fails if the rows cannot be read or the file cannot be written.
    pub fn write_parquet(&self, path: &Path) -> crate::Result<()> {
        let mut df = match &self.source {
            Source::Eager(df) => df.clone(),
            Source::Lazy(lf) => lf.clone().collect()?,
        };
        let file = File::create(path).map_err(|source| DataError::Io {
            path: path.into(),
            source,
        })?;
        ParquetWriter::new(file).finish(&mut df)?;
        Ok(())
    }

    /// Writes every row to `path`: CSV (with a header row) or Parquet,
    /// by its extension.
    ///
    /// # Errors
    ///
    /// Fails for any other extension, or if the rows cannot be read or the
    /// file cannot be written.
    pub fn export(&self, path: &Path) -> crate::Result<()> {
        match Format::from_path(path) {
            Some(Format::Parquet) => self.write_parquet(path),
            Some(Format::Csv) => {
                let mut df = match &self.source {
                    Source::Eager(df) => df.clone(),
                    Source::Lazy(lf) => lf.clone().collect()?,
                };
                let file = File::create(path).map_err(|source| DataError::Io {
                    path: path.into(),
                    source,
                })?;
                CsvWriter::new(file).include_header(true).finish(&mut df)?;
                Ok(())
            }
            _ => Err(DataError::Unsupported(path.into())),
        }
    }

    /// Computes summary statistics for one column.
    ///
    /// # Errors
    ///
    /// Fails if `index` is out of range or the column cannot be read.
    pub fn profile(&self, index: usize) -> crate::Result<ColumnProfile> {
        let column = self
            .columns
            .get(index)
            .ok_or(DataError::NoSuchColumn(index))?;
        let series = match &self.source {
            Source::Eager(df) => df
                .select_at_idx(index)
                .map(|c| c.as_materialized_series().clone()),
            Source::Lazy(lf) => {
                let df = lf.clone().select([col(column.name.as_str())]).collect()?;
                df.columns()
                    .first()
                    .map(|c| c.as_materialized_series().clone())
            }
        }
        .ok_or(DataError::NoSuchColumn(index))?;
        profile::profile(column, &series)
    }
}

/// Rows sampled to infer a delimited file's schema in [`Dataset::read_schema`].
pub const SCHEMA_SAMPLE_ROWS: usize = 500;

fn columns_of(schema: &Schema) -> Vec<Column> {
    schema
        .iter()
        .map(|(name, dtype)| Column {
            name: name.to_string(),
            kind: ColumnKind::of(dtype),
            dtype: dtype.to_string(),
        })
        .collect()
}

fn read_delimited(path: &Path, format: Format, rows: Option<usize>) -> crate::Result<DataFrame> {
    let separator = if format == Format::Tsv { b'\t' } else { b',' };
    Ok(CsvReadOptions::default()
        .with_has_header(true)
        .with_n_rows(rows)
        .with_infer_schema_length(Some(10_000))
        .with_parse_options(
            CsvParseOptions::default()
                .with_separator(separator)
                .with_try_parse_dates(true),
        )
        .try_into_reader_with_file_path(Some(path.to_path_buf()))?
        .finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn sample() -> DataFrame {
        df!(
            "id" => [1_i64, 2, 3, 4],
            "name" => [Some("ada"), None, Some("grace"), Some("linus")],
            "score" => [1.5_f64, 2.0, f64::NAN, 4.25],
            "ok" => [true, false, true, true],
        )
        .unwrap()
    }

    fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.path().join(name);
        File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    #[test]
    fn eager_frame_pages_and_schema() {
        let ds = Dataset::from_frame("t", sample()).unwrap();
        assert_eq!(ds.name(), "t", "name");
        assert_eq!(ds.row_count(), 4, "rows");
        assert!(!ds.is_lazy(), "eager");
        assert_eq!(ds.path(), None, "no path");
        assert_eq!(ds.format(), None, "no format");
        assert_eq!(ds.byte_size(), 0, "no size");
        let kinds: Vec<_> = ds.columns().iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                ColumnKind::Integer,
                ColumnKind::Text,
                ColumnKind::Float,
                ColumnKind::Boolean
            ],
            "kinds"
        );
        let page = ds.page(1, 2).unwrap();
        assert_eq!(page.offset, 1, "offset");
        assert_eq!(page.rows.len(), 2, "len");
        assert_eq!(page.rows[0][1], None, "null preserved");
        assert_eq!(page.rows[1][2].as_deref(), Some("NaN"), "NaN formatted");
        assert!(
            page.contains(2) && !page.contains(0) && !page.contains(3),
            "contains"
        );
        assert_eq!(page.row(1).unwrap()[0].as_deref(), Some("2"), "row lookup");
        assert!(
            page.row(0).is_none() && page.row(9).is_none(),
            "out of page"
        );
        assert!(
            ds.page(100, 10).unwrap().rows.is_empty(),
            "past the end is empty"
        );
    }

    #[test]
    fn round_trips_through_parquet() {
        let dir = tempfile::tempdir().unwrap();
        let src = write(&dir, "a.csv", b"x,y\n1,a\n2,b\n3,c\n");
        let out = dir.path().join("a.parquet");
        Dataset::open(&src).unwrap().write_parquet(&out).unwrap();
        let back = Dataset::open(&out).unwrap();
        assert_eq!(back.row_count(), 3, "every row written");
        assert_eq!(back.columns()[1].name, "y", "schema kept");
        let lazy = dir.path().join("b.parquet");
        back.write_parquet(&lazy).unwrap();
        assert_eq!(Dataset::open(&lazy).unwrap().row_count(), 3, "lazy source");
        assert!(
            back.write_parquet(&dir.path().join("missing/x.parquet"))
                .is_err(),
            "unwritable path"
        );
    }

    #[test]
    fn exports_csv_and_parquet() {
        let dir = tempfile::tempdir().unwrap();
        let src = write(&dir, "a.csv", b"x,y\n1,a\n2,b\n");
        let parquet = dir.path().join("p.parquet");
        Dataset::open(&src).unwrap().export(&parquet).unwrap();
        let lazy = Dataset::open(&parquet).unwrap();
        let csv = dir.path().join("out.csv");
        lazy.export(&csv).unwrap();
        assert_eq!(
            std::fs::read_to_string(&csv).unwrap(),
            "x,y\n1,a\n2,b\n",
            "a header and every row"
        );
        let eager = Dataset::open(&csv).unwrap();
        eager.export(&dir.path().join("again.csv")).unwrap();
        assert!(
            eager.export(&dir.path().join("x.xlsx")).is_err(),
            "not a format we write"
        );
        assert!(
            eager.export(&dir.path().join("missing/x.csv")).is_err(),
            "unwritable path"
        );
    }

    #[test]
    fn opens_every_text_format() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            write(&dir, "a.csv", b"x,y\n1,a\n2,b\n"),
            write(&dir, "a.tsv", b"x\ty\n1\ta\n2\tb\n"),
            write(&dir, "a.json", br#"[{"x":1,"y":"a"},{"x":2,"y":"b"}]"#),
            write(
                &dir,
                "a.ndjson",
                b"{\"x\":1,\"y\":\"a\"}\n{\"x\":2,\"y\":\"b\"}\n",
            ),
        ];
        for p in cases {
            let ds = Dataset::open(&p).unwrap();
            assert_eq!(ds.row_count(), 2, "{}", p.display());
            assert_eq!(ds.columns().len(), 2, "{}", p.display());
            assert!(ds.byte_size() > 0, "size recorded");
            assert_eq!(ds.path(), Some(p.as_path()), "path recorded");
            let page = ds.page(0, 10).unwrap();
            assert_eq!(page.rows[1][1].as_deref(), Some("b"), "{}", p.display());
        }
    }

    #[test]
    fn reads_schemas_cheaply() {
        let dir = tempfile::tempdir().unwrap();
        let csv = write(&dir, "a.tsv", b"x\ty\n1\thello\n2\tworld\n");
        let cols = Dataset::read_schema(&csv).unwrap();
        let names: Vec<_> = cols.iter().map(|c| (c.name.as_str(), c.kind)).collect();
        assert_eq!(
            names,
            [("x", ColumnKind::Integer), ("y", ColumnKind::Text)],
            "tsv schema"
        );
        let json = write(&dir, "a.json", br#"[{"k": true}]"#);
        assert_eq!(
            Dataset::read_schema(&json).unwrap()[0].kind,
            ColumnKind::Boolean,
            "json schema"
        );
        assert!(
            Dataset::read_schema(dir.path().join("a.txt")).is_err(),
            "unsupported"
        );
    }

    #[test]
    fn columnar_formats_are_lazy() {
        let dir = tempfile::tempdir().unwrap();
        let mut df = sample();
        let pq = dir.path().join("a.parquet");
        ParquetWriter::new(File::create(&pq).unwrap())
            .finish(&mut df)
            .unwrap();
        let ipc = dir.path().join("a.arrow");
        IpcWriter::new(File::create(&ipc).unwrap())
            .finish(&mut df)
            .unwrap();
        for p in [pq, ipc] {
            let ds = Dataset::open(&p).unwrap();
            assert!(ds.is_lazy(), "{} is lazy", p.display());
            assert_eq!(ds.row_count(), 4, "row count from metadata");
            let page = ds.page(2, 5).unwrap();
            assert_eq!(page.rows.len(), 2, "clamped page");
            assert_eq!(page.rows[0][1].as_deref(), Some("grace"), "values");
            let prof = ds.profile(2).unwrap();
            assert_eq!(prof.count, 4, "lazy profile");
        }
    }

    #[test]
    fn open_errors_are_descriptive() {
        let dir = tempfile::tempdir().unwrap();
        let err = Dataset::open(dir.path().join("x.txt")).unwrap_err();
        assert!(
            matches!(err, DataError::Unsupported(_)),
            "unsupported: {err}"
        );
        let err = Dataset::open(dir.path().join("missing.csv")).unwrap_err();
        assert!(err.to_string().contains("missing.csv"), "names file: {err}");
        let bad = write(&dir, "bad.json", b"{not json");
        assert!(Dataset::open(bad).is_err(), "parse error surfaces");
        let ds = Dataset::from_frame("t", sample()).unwrap();
        assert!(
            matches!(ds.profile(99), Err(DataError::NoSuchColumn(99))),
            "bad column"
        );
    }

    #[test]
    fn column_kinds_cover_dtypes() {
        assert_eq!(
            ColumnKind::of(&DataType::Date),
            ColumnKind::Temporal,
            "date"
        );
        assert_eq!(
            ColumnKind::of(&DataType::Binary),
            ColumnKind::Other,
            "binary"
        );
        assert_eq!(ColumnKind::of(&DataType::UInt8), ColumnKind::Integer, "u8");
        assert!(
            ColumnKind::Float.is_numeric() && !ColumnKind::Text.is_numeric(),
            "numeric"
        );
    }
}
