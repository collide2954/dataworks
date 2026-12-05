// SPDX-License-Identifier: Apache-2.0
//! Workspace metadata: the pixi manifest and the version-control branch.
//!
//! Read once at startup and on demand; both are small and fast to parse. Full
//! environment management (solving, installing) arrives with `dataworks-env`.

use std::path::Path;

use toml::{Table, Value};

/// Where a package comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Conda,
    PyPi,
}

/// One declared dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    pub name: String,
    /// Version constraint as written, e.g. `>=1.20`.
    pub spec: String,
    pub source: Source,
    /// The feature that declares it (`None` for the default feature).
    pub feature: Option<String>,
}

/// A named environment and the features it combines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Environment {
    pub name: String,
    pub features: Vec<String>,
    /// Whether it leaves out the default feature (`no-default-feature`).
    pub no_default: bool,
}

/// A `[tasks]` entry: a shell command to run with the environment
/// activated, after the tasks it depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PixiTask {
    pub name: String,
    /// The command; `None` for an alias that only runs its dependencies.
    pub cmd: Option<String>,
    pub depends_on: Vec<String>,
    /// Where it runs, relative to the workspace root.
    pub cwd: Option<String>,
    pub description: Option<String>,
    /// The feature that declares it (`None` for the default feature).
    pub feature: Option<String>,
}

/// The parts of a `pixi.toml` the IDE shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct PixiManifest {
    pub name: Option<String>,
    pub channels: Vec<String>,
    pub platforms: Vec<String>,
    /// Environments declared in `[environments]`.
    pub environments: Vec<Environment>,
    pub packages: Vec<Package>,
    pub tasks: Vec<PixiTask>,
}

impl PixiManifest {
    /// Parses a manifest.
    ///
    /// # Errors
    ///
    /// Returns the TOML parse error as text.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let root: Table = text
            .parse()
            .map_err(|e: toml::de::Error| e.message().to_owned())?;
        // pixi accepts `[workspace]` and the older `[project]`.
        let meta = root
            .get("workspace")
            .or_else(|| root.get("project"))
            .and_then(Value::as_table);
        let strings = |key: &str| -> Vec<String> {
            meta.and_then(|m| m.get(key))
                .and_then(Value::as_array)
                .map_or_default(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
        };
        let mut packages = Vec::new();
        let mut tasks = Vec::new();
        collect(&root, None, &mut packages);
        collect_tasks(&root, None, &mut tasks);
        if let Some(features) = root.get("feature").and_then(Value::as_table) {
            for (name, feature) in features {
                if let Some(t) = feature.as_table() {
                    collect(t, Some(name), &mut packages);
                    collect_tasks(t, Some(name), &mut tasks);
                }
            }
        }
        Ok(Self {
            name: meta
                .and_then(|m| m.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            channels: strings("channels"),
            platforms: strings("platforms"),
            environments: root
                .get("environments")
                .and_then(Value::as_table)
                .map_or_default(|t| t.iter().map(|(k, v)| environment(k, v)).collect()),
            packages,
            tasks,
        })
    }

    /// One shell command line running task `name` after its dependencies,
    /// each once, in dependency order. Steps with a `cwd` change into it in
    /// a subshell, so the line runs from the workspace root.
    ///
    /// # Errors
    ///
    /// Fails on an unknown task or a dependency cycle.
    pub(crate) fn task_command(&self, name: &str) -> Result<String, String> {
        let mut order = Vec::new();
        self.visit_task(name, &mut Vec::new(), &mut order)?;
        let steps: Vec<String> = order
            .iter()
            .filter_map(|t| {
                let cmd = t.cmd.as_deref()?;
                Some(match &t.cwd {
                    Some(cwd) => format!("(cd \"{cwd}\" && {cmd})"),
                    None => cmd.to_owned(),
                })
            })
            .collect();
        if steps.is_empty() {
            return Err(format!("Task {name} has no command"));
        }
        Ok(steps.join(" && "))
    }

    fn visit_task<'a>(
        &'a self,
        name: &str,
        path: &mut Vec<String>,
        order: &mut Vec<&'a PixiTask>,
    ) -> Result<(), String> {
        if order.iter().any(|t| t.name == name) {
            return Ok(());
        }
        if path.iter().any(|p| p == name) {
            return Err(format!("Task cycle: {} -> {name}", path.join(" -> ")));
        }
        let task = self
            .tasks
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("No task named {name}"))?;
        path.push(name.to_owned());
        for dep in &task.depends_on {
            self.visit_task(dep, path, order)?;
        }
        path.pop();
        order.push(task);
        Ok(())
    }

    /// What to solve for `pixi.lock`: the conda dependencies of `default`
    /// and of every declared environment, each with the default feature
    /// unless it opts out.
    ///
    /// # Errors
    ///
    /// Fails on path, git or URL dependencies, which need pixi to build.
    pub(crate) fn solve_request(&self) -> Result<dataworks_env::SolveRequest, String> {
        let specs = |features: &[&str], with_default: bool| -> Result<Vec<String>, String> {
            self.packages
                .iter()
                .filter(|p| p.source == Source::Conda)
                .filter(|p| match &p.feature {
                    None => with_default,
                    Some(f) => features.contains(&f.as_str()),
                })
                .map(|p| {
                    if p.spec.contains(": ") {
                        Err(format!(
                            "{} is a source dependency: lock it with pixi",
                            p.name
                        ))
                    } else if p.spec == "*" {
                        Ok(p.name.clone())
                    } else {
                        Ok(format!("{} {}", p.name, p.spec))
                    }
                })
                .collect()
        };
        let mut environments = Vec::new();
        if !self.environments.iter().any(|e| e.name == "default") {
            environments.push(("default".to_owned(), specs(&[], true)?));
        }
        for e in &self.environments {
            let features: Vec<&str> = e.features.iter().map(String::as_str).collect();
            environments.push((e.name.clone(), specs(&features, !e.no_default)?));
        }
        Ok(dataworks_env::SolveRequest {
            channels: self.channels.clone(),
            platforms: self.platforms.clone(),
            environments,
        })
    }

    /// Reads `pixi.toml` from a workspace root, if present.
    pub(crate) fn load(root: &Path) -> Option<Result<Self, String>> {
        let text = std::fs::read_to_string(root.join("pixi.toml")).ok()?;
        Some(Self::parse(&text))
    }
}

/// An `[environments]` entry: a list of features, or a table with
/// `features` and `no-default-feature`.
fn environment(name: &str, value: &Value) -> Environment {
    let (features, no_default) = match value {
        Value::Table(t) => (
            t.get("features"),
            t.get("no-default-feature")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
        other => (Some(other), false),
    };
    Environment {
        name: name.to_owned(),
        features: features.and_then(Value::as_array).map_or_default(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        }),
        no_default,
    }
}

/// The `tasks` of a manifest or feature table.
fn collect_tasks(table: &Table, feature: Option<&String>, out: &mut Vec<PixiTask>) {
    let Some(tasks) = table.get("tasks").and_then(Value::as_table) else {
        return;
    };
    let text = |v: Option<&Value>| -> Option<String> {
        match v? {
            Value::String(s) => Some(s.clone()),
            Value::Array(a) => Some(
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        }
    };
    for (name, value) in tasks {
        let (cmd, depends_on, cwd, description) = match value {
            Value::Table(t) => (
                text(t.get("cmd")),
                t.get("depends-on")
                    .or_else(|| t.get("depends_on"))
                    .map_or_default(dependencies),
                t.get("cwd").and_then(Value::as_str).map(str::to_owned),
                t.get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            ),
            other => (text(Some(other)), Vec::new(), None, None),
        };
        out.push(PixiTask {
            name: name.clone(),
            cmd,
            depends_on,
            cwd,
            description,
            feature: feature.cloned(),
        });
    }
}

/// `depends-on`: a name, a list of names, or a list of `{ task = .. }`.
fn dependencies(value: &Value) -> Vec<String> {
    let name = |v: &Value| -> Option<String> {
        v.as_str()
            .or_else(|| v.get("task").and_then(Value::as_str))
            .map(str::to_owned)
    };
    match value {
        Value::Array(a) => a.iter().filter_map(name).collect(),
        other => name(other).into_iter().collect(),
    }
}

fn collect(table: &Table, feature: Option<&String>, out: &mut Vec<Package>) {
    for (key, source) in [
        ("dependencies", Source::Conda),
        ("pypi-dependencies", Source::PyPi),
    ] {
        let Some(deps) = table.get(key).and_then(Value::as_table) else {
            continue;
        };
        for (name, spec) in deps {
            out.push(Package {
                name: name.clone(),
                spec: describe(spec),
                source,
                feature: feature.cloned(),
            });
        }
    }
}

/// A one-line description of a dependency spec (string or table).
fn describe(spec: &Value) -> String {
    if let Some(s) = spec.as_str() {
        return s.to_owned();
    }
    let Some(t) = spec.as_table() else {
        return match spec {
            Value::Integer(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Boolean(b) => b.to_string(),
            _ => "*".to_owned(),
        };
    };
    for key in ["version", "path", "git", "url"] {
        if let Some(v) = t.get(key).and_then(Value::as_str) {
            return if key == "version" {
                v.to_owned()
            } else {
                format!("{key}: {v}")
            };
        }
    }
    "*".to_owned()
}

/// The checked-out branch of the git repository containing `start`, or a
/// short commit id when detached.
pub(crate) fn git_branch(start: &Path) -> Option<String> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let git = d.join(".git");
        let head_file = if git.is_dir() {
            git.join("HEAD")
        } else if git.is_file() {
            // Worktrees and submodules: `.git` is a file pointing elsewhere.
            let link = std::fs::read_to_string(&git).ok()?;
            let target = link.trim().strip_prefix("gitdir:")?.trim();
            d.join(target).join("HEAD")
        } else {
            dir = d.parent();
            continue;
        };
        return parse_head(&std::fs::read_to_string(head_file).ok()?);
    }
    None
}

fn parse_head(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref:") {
        let r = r.trim();
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_owned());
    }
    let short: String = head.chars().take(7).collect();
    (short.len() == 7 && short.chars().all(|c| c.is_ascii_hexdigit())).then_some(short)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
[workspace]
name = "demo"
channels = ["conda-forge"]
platforms = ["linux-64", "win-64"]

[dependencies]
python = "3.13.*"
polars = { version = ">=1.20", channel = "conda-forge" }
local = { path = "../pkg" }
odd = { build = "x" }

[pypi-dependencies]
great-tables = ">=0.15"

[feature.test.dependencies]
pytest = "*"

[feature.broken]
dependencies = 3

[environments]
test = ["test"]
"#;

    #[test]
    fn parses_tasks() {
        let m = PixiManifest::parse(
            r#"
[tasks]
fmt = "ruff format"
lint = { cmd = ["ruff", "check", "."], depends-on = "fmt", description = "Lint" }
check = { depends-on = ["lint", { task = "test" }] }
test = { cmd = "pytest", cwd = "tests", depends-on = ["fmt"] }
loop = { cmd = "x", depends-on = ["loop2"] }
loop2 = { cmd = "y", depends_on = ["loop"] }
empty = { description = "nothing" }
odd = 3

[feature.docs.tasks]
docs = "mkdocs build"
"#,
        )
        .unwrap();
        assert_eq!(m.tasks.len(), 9, "all tasks");
        let lint = m.tasks.iter().find(|t| t.name == "lint").unwrap();
        assert_eq!(lint.cmd.as_deref(), Some("ruff check ."), "array command");
        assert_eq!(lint.description.as_deref(), Some("Lint"), "description");
        let docs = m.tasks.iter().find(|t| t.name == "docs").unwrap();
        assert_eq!(docs.feature.as_deref(), Some("docs"), "feature task");
        assert_eq!(
            m.task_command("check").unwrap(),
            "ruff format && ruff check . && (cd \"tests\" && pytest)",
            "dependencies once, in order"
        );
        assert_eq!(m.task_command("docs").unwrap(), "mkdocs build", "plain");
        assert!(
            m.task_command("loop").unwrap_err().contains("cycle"),
            "cycle"
        );
        assert!(
            m.task_command("nope").unwrap_err().contains("No task"),
            "missing"
        );
        assert!(
            m.task_command("empty").unwrap_err().contains("no command"),
            "alias"
        );
        assert!(m.task_command("odd").is_err(), "not a command");
    }

    #[test]
    fn parses_manifest() {
        let m = PixiManifest::parse(MANIFEST).unwrap();
        assert_eq!(m.name.as_deref(), Some("demo"), "name");
        assert_eq!(m.channels, ["conda-forge"], "channels");
        assert_eq!(m.platforms, ["linux-64", "win-64"], "platforms");
        assert_eq!(
            m.environments,
            [Environment {
                name: "test".into(),
                features: vec!["test".into()],
                no_default: false
            }],
            "environments"
        );
        let specs: Vec<(&str, &str, Source, Option<&str>)> = m
            .packages
            .iter()
            .map(|p| {
                (
                    p.name.as_str(),
                    p.spec.as_str(),
                    p.source,
                    p.feature.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            specs,
            [
                ("local", "path: ../pkg", Source::Conda, None),
                ("odd", "*", Source::Conda, None),
                ("polars", ">=1.20", Source::Conda, None),
                ("python", "3.13.*", Source::Conda, None),
                ("great-tables", ">=0.15", Source::PyPi, None),
                ("pytest", "*", Source::Conda, Some("test")),
            ],
            "packages"
        );
        assert_eq!(describe(&Value::Integer(3)), "3", "integer spec");
        assert_eq!(describe(&Value::Float(1.5)), "1.5", "float spec");
        assert_eq!(describe(&Value::Boolean(true)), "true", "bool spec");
        assert_eq!(describe(&Value::Array(Vec::new())), "*", "other spec");
    }

    #[test]
    fn legacy_project_table_and_errors() {
        let m = PixiManifest::parse("[project]\nname = \"old\"\n").unwrap();
        assert_eq!(m.name.as_deref(), Some("old"), "[project] accepted");
        assert!(m.packages.is_empty(), "no deps");
        assert!(PixiManifest::parse("[[[").is_err(), "syntax error");
        let d = tempfile::tempdir().unwrap();
        assert!(PixiManifest::load(d.path()).is_none(), "no manifest");
        std::fs::write(d.path().join("pixi.toml"), MANIFEST).unwrap();
        assert!(PixiManifest::load(d.path()).unwrap().is_ok(), "loads");
    }

    #[test]
    fn builds_solve_requests() {
        let m = PixiManifest::parse(MANIFEST).unwrap();
        assert!(
            m.solve_request().unwrap_err().contains("local"),
            "source dependencies need pixi"
        );
        let m = PixiManifest::parse(
            r#"
[workspace]
channels = ["conda-forge"]
platforms = ["linux-64"]
[dependencies]
python = "3.13.*"
numpy = "*"
[feature.test.dependencies]
pytest = ">=8"
[feature.lint.dependencies]
ruff = "*"
[environments]
test = ["test"]
lint = { features = ["lint"], no-default-feature = true }
odd = 3
"#,
        )
        .unwrap();
        let r = m.solve_request().unwrap();
        assert_eq!(r.channels, ["conda-forge"], "channels");
        assert_eq!(r.platforms, ["linux-64"], "platforms");
        let envs: Vec<(&str, Vec<&str>)> = r
            .environments
            .iter()
            .map(|(n, s)| (n.as_str(), s.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(
            envs,
            [
                ("default", vec!["numpy", "python 3.13.*"]),
                ("lint", vec!["ruff"]),
                ("odd", vec!["numpy", "python 3.13.*"]),
                ("test", vec!["numpy", "python 3.13.*", "pytest >=8"]),
            ],
            "default first, then each environment with its features"
        );
        let m = PixiManifest::parse("[environments]\ndefault = []\n").unwrap();
        let r = m.solve_request().unwrap();
        assert_eq!(r.environments.len(), 1, "an explicit default replaces it");
    }

    #[test]
    fn reads_git_heads() {
        assert_eq!(
            parse_head("ref: refs/heads/main\n").as_deref(),
            Some("main"),
            "branch"
        );
        assert_eq!(
            parse_head("ref: refs/remotes/x").as_deref(),
            Some("refs/remotes/x"),
            "other ref"
        );
        assert_eq!(
            parse_head("0123456789abcdef").as_deref(),
            Some("0123456"),
            "detached"
        );
        assert_eq!(parse_head("short"), None, "garbage");
        assert_eq!(parse_head("zzzzzzzzzz"), None, "not hex");

        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("repo");
        let nested = repo.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(
            git_branch(&nested).as_deref(),
            Some("feature/x"),
            "walks up"
        );

        let wt = d.path().join("wt");
        std::fs::create_dir_all(wt.join("gitdir")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: gitdir\n").unwrap();
        std::fs::write(wt.join("gitdir/HEAD"), "ref: refs/heads/wt\n").unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("wt"), "gitdir link");
        std::fs::write(wt.join(".git"), "nonsense").unwrap();
        assert_eq!(git_branch(&wt), None, "bad link");
    }
}
