// SPDX-License-Identifier: Apache-2.0
//! Paging and profiling benchmarks: the operations on the scroll path.
#![allow(missing_docs, reason = "criterion macros generate undocumented items")]
#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    reason = "synthetic benchmark data"
)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use dataworks_data::Dataset;
use dataworks_data::polars::prelude::*;

fn frame(rows: usize) -> DataFrame {
    let ids: Vec<i64> = (0..rows as i64).collect();
    let values: Vec<f64> = ids.iter().map(|i| (*i as f64).sin() * 100.0).collect();
    let labels: Vec<String> = ids.iter().map(|i| format!("item-{}", i % 1_000)).collect();
    df!("id" => ids, "value" => values, "label" => labels).unwrap_or_default()
}

fn bench(c: &mut Criterion) {
    let Ok(ds) = Dataset::from_frame("bench", frame(1_000_000)) else {
        return;
    };
    let mut g = c.benchmark_group("dataset");
    g.bench_function("page_512_rows_mid_table", |b| {
        b.iter(|| ds.page(black_box(500_000), 512));
    });
    g.bench_function("profile_numeric_1m", |b| {
        b.iter(|| ds.profile(black_box(1)));
    });
    g.bench_function("profile_text_1m", |b| b.iter(|| ds.profile(black_box(2))));
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
