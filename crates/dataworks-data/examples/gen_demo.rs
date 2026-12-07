// SPDX-License-Identifier: Apache-2.0
//! Generates a deterministic demo workspace for screenshots and benchmarks.
//!
//! ```text
//! cargo run --release -p dataworks-data --example gen_demo -- target/demo [ROWS]
//! ```
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    reason = "synthetic data generation"
)]

use std::fs::{self, File};
use std::path::Path;

use dataworks_data::polars::prelude::*;

/// Small, fast, deterministic PRNG (`SplitMix64`).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Approximately normal via the sum of uniforms.
    fn normal(&mut self) -> f64 {
        (0..6).map(|_| self.unit()).sum::<f64>() - 3.0
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

fn trips(n: usize) -> PolarsResult<DataFrame> {
    let mut rng = Rng(7);
    let boroughs = ["Manhattan", "Brooklyn", "Queens", "Bronx", "Staten Island"];
    let weights = [0.52, 0.2, 0.17, 0.08, 0.03];
    let payments = ["card", "card", "card", "cash", "app"];
    let start_ms: i64 = 1_735_689_600_000; // 2025-01-01T00:00:00Z

    let mut id = Vec::with_capacity(n);
    let mut pickup = Vec::with_capacity(n);
    let mut borough = Vec::with_capacity(n);
    let mut distance = Vec::with_capacity(n);
    let mut duration = Vec::with_capacity(n);
    let mut fare = Vec::with_capacity(n);
    let mut tip = Vec::with_capacity(n);
    let mut passengers = Vec::with_capacity(n);
    let mut payment = Vec::with_capacity(n);
    let mut rating = Vec::with_capacity(n);
    let mut shared = Vec::with_capacity(n);
    for i in 0..n {
        id.push(100_000 + i as i64);
        pickup.push(start_ms + (i as i64) * 2_500 + (rng.next() % 2_000) as i64);
        let u = rng.unit();
        let mut acc = 0.0;
        let b = weights.iter().position(|w| {
            acc += w;
            u < acc
        });
        borough.push(boroughs[b.unwrap_or(0)]);
        let d = (rng.normal() * 0.55 + 1.0).exp().min(60.0);
        distance.push((d * 100.0).round() / 100.0);
        let mins = (d * 3.2 + rng.unit() * 9.0 + 2.0).round();
        duration.push(mins);
        let f = 3.0 + d * 1.75 + mins * 0.5;
        fare.push((f * 100.0).round() / 100.0);
        let pay = rng.pick(&payments);
        tip.push(if pay == "cash" {
            0.0
        } else {
            (f * (0.1 + rng.unit() * 0.15) * 100.0).round() / 100.0
        });
        payment.push(pay);
        passengers.push(1 + (rng.next() % 100 / 70) as i32 + (rng.next() % 100 / 92) as i32);
        rating.push(
            (rng.unit() > 0.12)
                .then(|| ((4.6 + rng.normal() * 0.25).clamp(1.0, 5.0) * 10.0).round() / 10.0),
        );
        shared.push(rng.unit() < 0.18);
    }
    let pickup = Series::new("pickup_at".into(), pickup)
        .cast(&DataType::Datetime(TimeUnit::Milliseconds, None))?;
    df!(
        "trip_id" => id,
        "pickup_at" => pickup,
        "borough" => borough,
        "distance_km" => distance,
        "duration_min" => duration,
        "fare_usd" => fare,
        "tip_usd" => tip,
        "passengers" => passengers,
        "payment" => payment,
        "rating" => rating,
        "is_shared" => shared,
    )
}

fn zones() -> PolarsResult<DataFrame> {
    df!(
        "zone_id" => [1_i32, 2, 3, 4, 5],
        "borough" => ["Manhattan", "Brooklyn", "Queens", "Bronx", "Staten Island"],
        "area_km2" => [59.1_f64, 183.4, 281.1, 109.3, 151.5],
        "population" => [1_694_251_i64, 2_736_074, 2_405_464, 1_472_654, 495_747],
    )
}

const PIXI_TOML: &str = r#"[workspace]
name = "taxi-insights"
channels = ["conda-forge"]
platforms = ["linux-64", "osx-arm64", "win-64"]

[dependencies]
python = "3.13.*"
polars = ">=1.20"
duckdb = ">=1.2"
pyarrow = ">=19"
matplotlib = "*"

[pypi-dependencies]
great-tables = ">=0.15"

[tasks]
fares = { cmd = "python analysis/fares.py", description = "Fare and tip patterns by borough" }
check = { cmd = "python -c \"import polars, duckdb; print('imports ok')\"", description = "Import the core libraries" }
report = { depends-on = ["check", "fares"], description = "Check, then print the fares report" }

[feature.test.dependencies]
pytest = "*"

[feature.test.tasks]
test = "pytest -q"

[environments]
test = ["test"]
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let root = args.next().unwrap_or_else(|| "target/demo".to_owned());
    let rows: usize = args.next().map_or(Ok(1_000_000), |s| s.parse())?;
    let root = Path::new(&root);
    fs::create_dir_all(root.join("data/raw"))?;
    fs::create_dir_all(root.join("analysis"))?;

    let mut t = trips(rows)?;
    ParquetWriter::new(File::create(root.join("data/trips.parquet"))?).finish(&mut t)?;
    let mut sample = t.head(Some(5_000));
    CsvWriter::new(File::create(root.join("data/raw/trips_sample.csv"))?).finish(&mut sample)?;
    let mut z = zones()?;
    CsvWriter::new(File::create(root.join("data/zones.csv"))?).finish(&mut z)?;
    JsonWriter::new(File::create(root.join("data/raw/zones.ndjson"))?)
        .with_json_format(JsonFormat::JsonLines)
        .finish(&mut z)?;
    IpcWriter::new(File::create(root.join("data/zones.arrow"))?).finish(&mut z)?;

    fs::write(root.join("pixi.toml"), PIXI_TOML)?;
    fs::write(root.join("analysis/fares.py"), FARES_PY)?;
    fs::write(root.join("analysis/explore.py"), EXPLORE_PY)?;
    fs::write(root.join("analysis/plots.py"), PLOTS_PY)?;
    fs::write(root.join("analysis/zones.R"), ZONES_R)?;
    fs::write(
        root.join("README.md"),
        "# Taxi insights\n\nDemo workspace generated by `gen_demo`.\n",
    )?;
    Ok(())
}

/// A script in `# %%` cells, run one at a time in the Python Console.
const EXPLORE_PY: &str = r#""""Zones by borough, explored a cell at a time."""

# %% Load the zones
import csv
from collections import Counter
from pathlib import Path

zones = list(csv.DictReader(Path("data/zones.csv").read_text().splitlines()))
len(zones)

# %% Zones per borough
per_borough = Counter(z["borough"] for z in zones)
per_borough.most_common(3)

# %% Most people per square kilometre
def density(zone):
    """People per square kilometre of a zone.

    Parameters
    ----------
    zone : dict
        A row of zones.csv, with its population and area.
    """
    return int(zone["population"]) / float(zone["area_km2"])

densest = max(zones, key=density)
print(densest["borough"], round(density(densest)))
"#;

/// Cells that draw with matplotlib; the plots show in the Python Console.
const PLOTS_PY: &str = r##""""People and density by borough, drawn in the Python Console."""

# %% People per borough
import csv
from pathlib import Path

import matplotlib.pyplot as plt

zones = list(csv.DictReader(Path("data/zones.csv").read_text().splitlines()))
boroughs = [z["borough"] for z in zones]
people = [int(z["population"]) / 1e6 for z in zones]

fig, ax = plt.subplots(figsize=(6, 3))
ax.bar(boroughs, people, color="#3574f0")
ax.set_ylabel("People (millions)")
ax.set_title("People per borough")

# %% People per square kilometre
density = [int(z["population"]) / float(z["area_km2"]) for z in zones]

fig, ax = plt.subplots(figsize=(6, 3))
ax.barh(boroughs, density, color="#e08855")
ax.set_xlabel("People per km²")
ax.set_title("Density")
"##;

/// R cells for the R Console.
const ZONES_R: &str = r##"# People and density by borough, drawn in the R Console.

# %% Zones
zones <- read.csv("data/zones.csv")
zones$density <- zones$population / zones$area_km2
head(zones[order(-zones$density), ], n = 5)

# %% People per borough
by_borough <- aggregate(population ~ borough, data = zones, FUN = sum)
barplot(by_borough$population / 1e6, names.arg = by_borough$borough,
        col = "#3574f0", ylab = "People (millions)", main = "People per borough")

# %% Densest zones
densest <- function(df, n = 3L) {
  df[order(df$density, decreasing = TRUE), c("zone_id", "borough", "density")] |>
    head(n)
}
densest(zones)
"##;

/// A short analysis script for the demo's `analysis/` folder.
const FARES_PY: &str = r#""""Fare and tip patterns by borough, from the trips table."""

from functools import cache

import polars as pl

TRIPS = "data/trips.parquet"
MIN_KM = 0.8  # shorter trips skew the per-km fare


@cache
def trips() -> pl.LazyFrame:
    """All trips, read lazily so filters run inside the scan."""
    return pl.scan_parquet(TRIPS)


def by_borough(min_km: float = MIN_KM) -> pl.DataFrame:
    """Trips, average fare, fare per km and tip rate per borough."""
    return (
        trips()
        .filter(pl.col("distance_km") >= min_km)
        .group_by("borough")
        .agg(
            pl.len().alias("trips"),
            pl.col("fare_usd").mean().alias("avg_fare"),
            (pl.col("fare_usd") / pl.col("distance_km")).mean().alias("fare_per_km"),
            (pl.col("tip_usd") / pl.col("fare_usd")).mean().alias("tip_rate"),
        )
        .sort("trips", descending=True)
        .collect()
    )


if __name__ == "__main__":
    print(by_borough())
"#;
