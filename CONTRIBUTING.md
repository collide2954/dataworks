# Contributing to DataWorks

Thanks for helping build DataWorks! This guide covers what every pull request
must satisfy. Everything below is **enforced by CI**, so nothing depends on
reviewers remembering it.

## Quick start

```sh
git clone https://github.com/collide2954/dataworks && cd dataworks
cargo run --release -p dataworks-data --example gen_demo -- target/demo/taxi-insights
cargo run --release -- -w target/demo/taxi-insights target/demo/taxi-insights/data/trips.parquet
```

The toolchain is pinned in `rust-toolchain.toml`; `rustup` installs it automatically.
Developer tools:

```sh
cargo install --locked cargo-nextest cargo-llvm-cov cargo-deny cargo-mutants typos-cli
```

Run everything CI runs with one command:

```sh
cargo xtask ci
```

## Pull request checklist

| Gate | Command | Rule |
|---|---|---|
| Formatting | `cargo fmt --all --check` | rustfmt, `rustfmt.toml` |
| Lints | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | `clippy::pedantic` + selected restriction lints, all **deny** (see `[workspace.lints]`) |
| Policy | `cargo xtask lint-policy` | SPDX header on every source file; `#![forbid(unsafe_code)]` in every crate except `dataworks-platform`; the UI text rules below |
| Tests | `cargo nextest run --workspace` | Windows, macOS and Linux |
| Coverage | `cargo xtask coverage` | Per-crate line coverage minimums in `.config/coverage.toml` (≥90% everywhere today); thresholds only go up |
| Performance | `cargo xtask budgets` | Data-path medians (first screen of a 10M-row Parquet file, paging, profiling, SQL) within `.config/budgets.toml`; budgets only go down |
| Mutation | `cargo mutants --in-diff <(git diff origin/main)` | **No surviving mutants** in changed code |
| Visual | golden hashes in `crates/*/tests/snapshots` | UI pixel output must match on Linux |
| Supply chain | `cargo deny check` | Licenses, advisories, bans and sources |
| Spelling | `typos` | `typos.toml` |
| Commits | PR title check | [Conventional Commits](https://www.conventionalcommits.org) |
| Sign-off | DCO check | Every commit has `Signed-off-by:` (`git commit -s`) |

## Code standards

- **No panics in production code.** `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`
  are denied outside tests. Return errors; surface them in the UI.
- **Documentation.** Every public item has docs (`missing_docs` is denied).
  Module docs explain *why*, not just *what*.
- **`#[allow]` needs a reason.** `#[allow(lint, reason = "...")]`; bare allows are denied.
- **Assertions explain themselves.** Every `assert!` carries a message.
- **Performance.** No blocking work on the UI thread; heavy work runs in
  `spawn_blocking` and returns a message. Anything on the scroll or render path
  gets a criterion benchmark.
- **Pure logic is separate from widgets.** Geometry, parsing and state machines
  live in plain functions with exhaustive unit tests (e.g. `grid/layout.rs`).

## Interface text

Labels, hints and messages are short, plain sentences that say what happened or
what to do. `cargo xtask lint-policy` checks the mechanical parts in the app crates:

- Font sizes come from the type scale (`fonts::BODY`, `fonts::SMALL` or a named
  constant), never a number in view code.
- No `·` separators, no em or en dashes, and no sentences joined with a
  semicolon. Write two sentences instead.

The rest is for review: don't promise what the app doesn't do, name things the
way the UI names them, and use "…" only on commands that open a dialog.

## Commit messages and DCO

Use Conventional Commits (`feat(grid): sticky header`, `fix(data): ...`) and sign
off every commit to certify the [Developer Certificate of Origin](https://developercertificate.org):

```sh
git commit -s -m "feat(data): open Arrow IPC streams"
```

## Updating visual goldens

After an intentional visual change, delete the affected files in
`crates/dataworks-ui/tests/snapshots/` and run the tests on Linux to regenerate them.
Commit the new hashes along with a screenshot in the PR description.

## Releasing

1. Set `version` under `[workspace.package]` in `Cargo.toml` and run
   `cargo update --workspace`.
2. Add the version's section to `CHANGELOG.md` (`git cliff --tag vX.Y.Z` writes it
   from the commits). The release's notes are taken from it.
3. Push a tag `vX.Y.Z` on that commit. The release workflow builds the installers
   and publishes them; it fails when the tag and the version differ.

## License

By contributing you agree your contributions are licensed under the
[Apache License 2.0](LICENSE).
