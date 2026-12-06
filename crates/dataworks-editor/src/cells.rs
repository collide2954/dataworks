// SPDX-License-Identifier: Apache-2.0
//! Code cells: a Python file split into parts by `# %%` lines, as in
//! `PyCharm`, VS Code and Spyder, each run on its own.
//!
//! Markers are found by scanning the text for `%%`, which skips most lines
//! without looking at them, so a big file is searched in a few
//! milliseconds.

use std::ops::Range;

use ropey::Rope;

/// Whether `line` starts a cell, and if so the title after the marker
/// (`# %% Load the trips` has the title `Load the trips`, `#%%` none).
#[must_use]
pub fn cell_title(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?;
    let rest = rest.trim_start().strip_prefix("%%")?;
    Some(rest.trim())
}

/// The lines of `rope` that start cells, in order.
#[must_use]
pub fn cell_markers(rope: &Rope) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut byte = 0;
    let mut last: Option<char> = None;
    for chunk in rope.chunks() {
        // `%%` split across two chunks.
        if last == Some('%') && chunk.starts_with('%') {
            note(rope, byte - 1, &mut lines);
        }
        for (i, _) in chunk.match_indices("%%") {
            note(rope, byte + i, &mut lines);
        }
        byte += chunk.len();
        last = chunk.chars().next_back();
    }
    lines.dedup();
    lines
}

/// Adds the line holding byte `at` if it is a marker.
fn note(rope: &Rope, at: usize, lines: &mut Vec<usize>) {
    let line = rope.byte_to_line(at);
    if lines.last() == Some(&line) {
        return;
    }
    let text = rope.line(line);
    // Markers are short; a long line is code that happens to hold `%%`.
    let head: String = text.chars().take(64).collect();
    if cell_title(&head).is_some() {
        lines.push(line);
    }
}

/// The cell holding `line` in a file of `line_count` lines with cells
/// starting on `markers`: its lines, from its marker (or the top) to the
/// next marker (or the end).
#[must_use]
pub fn cell_at(markers: &[usize], line_count: usize, line: usize) -> Range<usize> {
    let next = markers.partition_point(|m| *m <= line);
    let start = if next == 0 { 0 } else { markers[next - 1] };
    let end = markers.get(next).copied().unwrap_or(line_count);
    start..end
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    #[test]
    fn reads_markers() {
        assert_eq!(cell_title("# %% Load"), Some("Load"));
        assert_eq!(cell_title("#%%"), Some(""));
        assert_eq!(cell_title("  # %%  "), Some(""));
        assert_eq!(cell_title("x = 1 # %%"), None);
        assert_eq!(cell_title("# %"), None);
    }

    #[test]
    fn finds_markers_in_any_chunk() {
        let rope = Rope::from_str("import x\n# %% one\nprint('100%%')\n#%%\ny\n");
        assert_eq!(cell_markers(&rope), [1, 3], "not the string");
        // Long enough that ropey splits it into chunks.
        let mut text = String::new();
        for i in 0..2000 {
            let _ = write!(text, "# %% cell {i}\nx = {i}\n");
        }
        let markers = cell_markers(&Rope::from_str(&text));
        assert_eq!(markers.len(), 2000, "every one");
        assert!(markers.iter().enumerate().all(|(i, m)| *m == 2 * i));
        assert_eq!(
            cell_markers(&Rope::from_str("no cells\n")),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn finds_the_cell_of_a_line() {
        let markers = [2, 5];
        assert_eq!(cell_at(&markers, 9, 0), 0..2, "before the first marker");
        assert_eq!(cell_at(&markers, 9, 2), 2..5, "on a marker");
        assert_eq!(cell_at(&markers, 9, 4), 2..5);
        assert_eq!(cell_at(&markers, 9, 8), 5..9, "the last");
        assert_eq!(cell_at(&[], 3, 1), 0..3, "no markers: the file");
        assert_eq!(cell_at(&[0], 1, 0), 0..1, "one line");
    }
}
