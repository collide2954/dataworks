# Engineering standards

DataWorks treats quality as a set of **reproducible, machine-enforced gates**.
Each gate runs in CI; each can be run locally with one command.

| Area | Standard | Enforcement |
|---|---|---|
| Toolchain | Exact Rust version pinned; `Cargo.lock` committed; MSRV declared | `rust-toolchain.toml`, CI `--locked` |
| Safety | `#![forbid(unsafe_code)]` in all crates except `dataworks-platform`; every `unsafe` block documented with `// SAFETY:` | `cargo xtask lint-policy`, clippy `undocumented_unsafe_blocks` |
| Robustness | No `unwrap`/`expect`/`panic!`/`todo!` outside tests; decoders fuzzed with proptest | clippy restriction lints (deny) |
| Readability | `clippy::pedantic` denied; functions ≤ 80 lines; cognitive complexity ≤ 20; every public item documented; every `#[allow]` has a reason; every assertion has a message | `[workspace.lints]`, `clippy.toml` |
| Coverage | ≥ 90% line coverage per crate; thresholds never decrease | `cargo xtask coverage`, `.config/coverage.toml` |
| Test quality | Mutation testing: no surviving mutants in a PR's diff; nightly full run ≥ 90% caught | `cargo mutants`, `.cargo/mutants.toml` |
| UI | Golden pixel hashes for widgets (tiny-skia, Linux); full-window render tests for every app state | `iced_test` simulator |
| Typography | Two text sizes (`fonts::BODY` 13 px, `fonts::SMALL` 12 px), regular weight, semibold only for titles; no `·` separators, roadmap promises or decorative pills in UI copy | `TextSize` enum in views, `cargo xtask lint-policy` |
| Performance | Time budgets on the data paths (first screen of a 10M-row Parquet file, paging, profiling, SQL), medians of 5 runs; budgets never increase. Criterion benchmarks on the scroll and profile paths | `cargo xtask budgets`, `.config/budgets.toml`; `cargo bench` |
| Supply chain | Allowed licenses, RustSec advisories, no unknown registries or git sources, no OpenSSL | `cargo deny check` |
| Legal | SPDX header on every source file; DCO sign-off | `cargo xtask lint-policy`, DCO check |
| History | Conventional Commits; generated changelog | PR title check, `git-cliff` |
