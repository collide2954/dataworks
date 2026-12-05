// SPDX-License-Identifier: Apache-2.0
//! Solves conda-forge packages into `pixi.lock`, from the command line:
//!
//! ```text
//! cargo run -p dataworks-env --example lock -- DIR PLATFORMS SPEC... [ENV:SPEC...]
//! ```
//!
//! `PLATFORMS` is comma separated (`linux-64,osx-arm64,win-64`). Plain specs
//! go to the default environment; `test:pytest` adds `pytest` to a `test`
//! environment that also has the default specs.
#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool reports on the terminal"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use dataworks_env::{DEFAULT_ENVIRONMENT, SolveRequest, cache_dir, solve};

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(dir), Some(platforms)) = (args.next(), args.next()) else {
        eprintln!("usage: lock DIR PLATFORMS SPEC... [ENV:SPEC...]");
        return ExitCode::FAILURE;
    };
    let mut defaults = Vec::new();
    let mut extra: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for spec in args {
        match spec.split_once(':') {
            Some((env, s)) => extra.entry(env.to_owned()).or_default().push(s.to_owned()),
            None => defaults.push(spec),
        }
    }
    let mut environments = vec![(DEFAULT_ENVIRONMENT.to_owned(), defaults.clone())];
    for (env, specs) in extra {
        environments.push((env, defaults.iter().cloned().chain(specs).collect()));
    }
    let request = SolveRequest {
        channels: vec!["conda-forge".to_owned()],
        platforms: platforms.split(',').map(str::to_owned).collect(),
        environments,
    };
    let result = match cache_dir() {
        Ok(cache) => solve(&PathBuf::from(dir), &request, &cache).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(r) => {
            println!("locked {} packages in {:.1?}", r.packages, r.elapsed);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
