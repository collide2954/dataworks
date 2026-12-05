// SPDX-License-Identifier: Apache-2.0
//! Checks the performance budgets in `.config/budgets.toml`.
//!
//! ```text
//! budgets [BUDGETS.toml]
//! ```
//!
//! Prints each operation's median time against its budget and exits with
//! status 1 when any runs over.
#![forbid(unsafe_code)]

use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| ".config/budgets.toml".to_owned());
    match dataworks_bench::run(std::path::Path::new(&path)) {
        Ok(report) => {
            let _ignored = std::io::stdout().write_all(report.text.as_bytes());
            if report.failures.is_empty() {
                ExitCode::SUCCESS
            } else {
                let failed = report.failures.join(", ");
                let _ignored = writeln!(std::io::stderr(), "over budget: {failed}");
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            let _ignored = writeln!(std::io::stderr(), "budgets: {e}");
            ExitCode::FAILURE
        }
    }
}
