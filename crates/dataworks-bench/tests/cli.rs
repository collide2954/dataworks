// SPDX-License-Identifier: Apache-2.0
//! The `budgets` binary passes, fails and reports errors by exit status.
#![allow(missing_docs, reason = "integration test crate")]
#![allow(
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    reason = "integration test crate: every item is a test or fixture"
)]

use std::process::Command;

const OPERATIONS: [&str; 11] = [
    "open_first_screen",
    "page_mid_table",
    "profile_numeric",
    "profile_text",
    "sql_group_by",
    "sql_filter_sort",
    "editor_open",
    "editor_type",
    "editor_jump_end",
    "editor_type_highlighted",
    "editor_reparse",
];

fn budgets(operations: &[&str]) -> String {
    let limits = operations.iter().fold(String::new(), |mut acc, o| {
        use std::fmt::Write as _;
        let _ok = writeln!(acc, "{o} = 60000");
        acc
    });
    format!("rows = 2000\nlines = 2000\nruns = 1\n[budgets]\n{limits}")
}

#[test]
fn exit_status_follows_the_budgets() {
    let dir = tempfile::tempdir().unwrap();
    let run = |text: Option<String>| {
        let path = dir.path().join("budgets.toml");
        match text {
            Some(t) => std::fs::write(&path, t).unwrap(),
            None => drop(std::fs::remove_file(&path)),
        }
        Command::new(env!("CARGO_BIN_EXE_budgets"))
            .arg(&path)
            .output()
            .unwrap()
    };
    let ok = run(Some(budgets(&OPERATIONS)));
    assert!(ok.status.success(), "{ok:?}");
    assert!(
        String::from_utf8_lossy(&ok.stdout).contains("sql_group_by"),
        "table"
    );
    let missing = run(Some(budgets(&OPERATIONS[1..])));
    assert!(!missing.status.success(), "unbudgeted operation fails");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("open_first_screen (no budget)"),
        "{missing:?}"
    );
    let unreadable = run(None);
    assert!(!unreadable.status.success(), "no file");
    assert!(
        String::from_utf8_lossy(&unreadable.stderr).starts_with("budgets:"),
        "why"
    );
}
