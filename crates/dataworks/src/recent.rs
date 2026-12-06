// SPDX-License-Identifier: Apache-2.0
//! Recently opened projects, newest first, in `recent.toml` in the user
//! config folder.

use std::fs;
use std::path::{Path, PathBuf};

/// The file inside the config folder.
pub(crate) const FILE: &str = "recent.toml";
/// How many projects are remembered.
const LIMIT: usize = 20;

/// Recently opened project folders, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Recent {
    pub projects: Vec<PathBuf>,
}

impl Recent {
    /// Reads the list in `dir`. A missing or unreadable file gives an empty
    /// list: losing it is harmless.
    pub(crate) fn load(dir: &Path) -> Self {
        let text = fs::read_to_string(dir.join(FILE)).unwrap_or_default();
        let table: toml::Table = text.parse().unwrap_or_default();
        let projects = table
            .get("projects")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(PathBuf::from)
            // A relative path was relative to wherever DataWorks started,
            // which is lost; older versions saved them.
            .filter(|p| p.has_root());
        let mut out = Self::default();
        for p in projects {
            if !out.projects.contains(&p) && out.projects.len() < LIMIT {
                out.projects.push(p);
            }
        }
        out
    }

    /// Moves `project` to the front, dropping the oldest beyond the limit.
    pub(crate) fn touch(&mut self, project: &Path) {
        self.forget(project);
        self.projects.insert(0, project.to_path_buf());
        self.projects.truncate(LIMIT);
    }

    /// Removes `project` from the list.
    pub(crate) fn forget(&mut self, project: &Path) {
        self.projects.retain(|p| p != project);
    }

    /// The list as TOML.
    pub(crate) fn to_toml(&self) -> String {
        let mut out = String::from("# Recent DataWorks projects, newest first.\nprojects = [\n");
        for p in &self.projects {
            out.push_str("    ");
            out.push_str(&crate::settings::quoted(&p.to_string_lossy()));
            out.push_str(",\n");
        }
        out.push_str("]\n");
        out
    }

    /// Writes the list into `dir`, creating it.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(FILE);
        fs::write(&path, self.to_toml()).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_newest_first() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Recent::load(d.path()), Recent::default(), "no file");
        let mut r = Recent::default();
        for i in 0..25 {
            r.touch(Path::new(&format!("/p/{i}")));
        }
        assert_eq!(r.projects.len(), LIMIT, "limited");
        assert_eq!(r.projects[0], Path::new("/p/24"), "newest first");
        r.touch(Path::new("/p/10"));
        assert_eq!(r.projects[0], Path::new("/p/10"), "reopened moves up");
        assert_eq!(r.projects.len(), LIMIT, "no duplicates");
        r.forget(Path::new("/p/10"));
        assert!(!r.projects.contains(&PathBuf::from("/p/10")), "forgotten");
        r.touch(Path::new("/Users/a \"b\" \\c"));
        r.save(d.path()).unwrap();
        assert_eq!(Recent::load(d.path()), r, "saved and loaded");
        fs::write(
            d.path().join(FILE),
            "projects = [\"rel/p\", \"/p/1\", \"/p/1\", \"/p/2\"]",
        )
        .unwrap();
        assert_eq!(
            Recent::load(d.path()).projects,
            [Path::new("/p/1"), Path::new("/p/2")],
            "relative paths and repeats dropped"
        );
        fs::write(d.path().join(FILE), "[[").unwrap();
        assert_eq!(Recent::load(d.path()), Recent::default(), "broken file");
        let blocked = d.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(r.save(&blocked).is_err(), "folder is a file");
    }
}
