// SPDX-License-Identifier: Apache-2.0
//! Native dialogs: the system folder picker and save panel (the XDG desktop portal on
//! Linux, falling back to zenity; the system panels on macOS and Windows).

use std::path::{Path, PathBuf};

/// Asks for a folder with the system picker, opened at `start` when it is a
/// folder. `None` when the user cancels or no picker is available.
pub async fn pick_folder(title: String, start: Option<PathBuf>) -> Option<PathBuf> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
    if let Some(dir) = start.as_deref().filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder().await.map(|f| f.path().to_path_buf())
}

/// Asks where to save a file, in `dir`, suggesting `name`, with a filter
/// per `(label, extension)`. `None` when the user cancels or no dialog is
/// available.
pub async fn save_file(
    title: String,
    dir: Option<PathBuf>,
    name: String,
    filters: Vec<(String, String)>,
) -> Option<PathBuf> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_file_name(name);
    if let Some(dir) = dir.as_deref().filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    for (label, extension) in &filters {
        dialog = dialog.add_filter(label.as_str(), &[extension.as_str()]);
    }
    dialog.save_file().await.map(|f| f.path().to_path_buf())
}

/// The folder a picker should start in for `typed`: the typed path if it is
/// a folder, else its nearest existing parent.
#[must_use]
pub fn start_folder(typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    Path::new(typed)
        .ancestors()
        .find(|p| p.is_dir())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_in_the_nearest_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_string_lossy().into_owned();
        assert_eq!(start_folder(&p).as_deref(), Some(d.path()), "a folder");
        let missing = d.path().join("not/yet");
        assert_eq!(
            start_folder(&missing.to_string_lossy()).as_deref(),
            Some(d.path()),
            "nearest existing parent"
        );
        assert_eq!(start_folder("  "), None, "nothing typed");
    }
}
