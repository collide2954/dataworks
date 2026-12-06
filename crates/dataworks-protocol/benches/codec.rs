// SPDX-License-Identifier: Apache-2.0
//! Codec throughput benchmarks.
#![allow(missing_docs, reason = "criterion macros generate undocumented items")]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use dataworks_protocol::{FrameDecoder, Message, RequestId, encode_arrow, encode_message};

fn bench(c: &mut Criterion) {
    let msg = Message::Execute {
        id: RequestId(1),
        code: "x = 1\n".repeat(64),
        silent: false,
        file: None,
        line: 0,
    };
    let mut g = c.benchmark_group("dwp");
    g.bench_function("encode_execute", |b| {
        b.iter(|| encode_message(black_box(&msg)));
    });

    let payload = vec![7_u8; 1 << 20];
    let frame = encode_arrow(RequestId(1), &payload).unwrap_or_default();
    g.throughput(Throughput::Bytes(payload.len() as u64));
    g.bench_function("decode_arrow_1mib", |b| {
        b.iter(|| {
            let mut dec = FrameDecoder::new();
            dec.extend(black_box(&frame));
            dec.next_frame().ok().flatten()
        });
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
