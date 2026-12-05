// SPDX-License-Identifier: Apache-2.0
//! The project's pixi environments: what `pixi.lock` pins for this platform
//! and what each environment's prefix holds, read on a background thread at
//! startup and whenever the manifest or lock file changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dataworks_env::{Drift, InstallReport, Installed, Lock, Progress, SolveReport};
use iced::Task;
use iced::futures::SinkExt as _;

use super::{App, Level, Message, blocking};
use crate::workspace::PixiManifest;

/// What was read about the environments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct EnvInfo {
    /// What `pixi.lock` pins for this platform; `None` without a lock file.
    pub lock: Option<Lock>,
    /// Installed conda packages, by environment.
    pub installed: HashMap<String, Vec<Installed>>,
}

impl EnvInfo {
    /// How environment `name` differs from its lock, when locked.
    pub(crate) fn drift(&self, name: &str) -> Option<Drift> {
        let locked = self.lock.as_ref()?.environment(name)?;
        let installed = self.installed.get(name).map_or(&[][..], Vec::as_slice);
        Some(dataworks_env::drift(locked, installed))
    }
}

/// Work on the environment that runs in the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnvJob {
    /// Solving into `pixi.lock`.
    Locking,
    /// Installing, this far along.
    Installing(Progress),
}

/// Environment events.
#[derive(Debug, Clone)]
pub(crate) enum EnvEvent {
    /// The lock file and prefixes were read.
    Loaded(Result<EnvInfo, String>),
    /// Solve `pixi.toml` and write `pixi.lock`.
    Lock,
    /// A solve finished.
    Locked(Result<SolveReport, String>),
    /// Install the default environment as locked.
    Install,
    /// An install moved on.
    Progress(Progress),
    /// An install finished.
    Installed(Result<InstallReport, String>),
}

/// Reads the lock file and the prefix of every locked environment of the
/// workspace at `root`.
pub(crate) fn read(root: &Path) -> Result<EnvInfo, String> {
    let platform = dataworks_env::current_platform().unwrap_or("unknown");
    let lock = dataworks_env::read_lock(root, platform).map_err(|e| e.to_string())?;
    let mut installed = HashMap::new();
    for env in lock.iter().flat_map(|l| &l.environments) {
        let prefix = dataworks_env::prefix(root, &env.name);
        let packages = dataworks_env::installed(&prefix).map_err(|e| e.to_string())?;
        installed.insert(env.name.clone(), packages);
    }
    Ok(EnvInfo { lock, installed })
}

impl App {
    /// Reads the environments in the background, for a pixi workspace.
    pub(super) fn load_env(&mut self) -> Task<Message> {
        let Some(root) = self.pixi_root() else {
            return Task::none();
        };
        Task::perform(blocking(move || read(&root)), |r| {
            Message::Env(EnvEvent::Loaded(r))
        })
    }

    /// The project folder, when it is a pixi workspace.
    fn pixi_root(&self) -> Option<PathBuf> {
        self.pixi.is_some().then(|| self.explorer.root.clone())?
    }

    pub(super) fn env_event(&mut self, event: EnvEvent) -> Task<Message> {
        match event {
            EnvEvent::Loaded(Ok(info)) => {
                if let Some(d) = info.drift(dataworks_env::DEFAULT_ENVIRONMENT)
                    && !d.is_empty()
                {
                    self.log(
                        Level::Info,
                        format!(
                            "pixi: default environment has {} to install, {} to update",
                            crate::view::count(d.missing.len(), "package", "packages"),
                            d.changed.len()
                        ),
                    );
                }
                self.env = Some(Ok(info));
            }
            EnvEvent::Loaded(Err(e)) => {
                self.log(Level::Warning, format!("pixi environments not read: {e}"));
                self.env = Some(Err(e));
            }
            EnvEvent::Lock => return self.lock_env(),
            EnvEvent::Locked(result) => {
                self.env_job = None;
                match result {
                    Ok(r) => self.log(
                        Level::Info,
                        format!(
                            "pixi: locked {} in {:.1} s",
                            crate::view::count(r.packages, "package", "packages"),
                            r.elapsed.as_secs_f64()
                        ),
                    ),
                    Err(e) => self.log(Level::Error, format!("pixi: {e}")),
                }
                return self.load_env();
            }
            EnvEvent::Install => return self.install_env(),
            EnvEvent::Progress(p) => {
                if matches!(self.env_job, Some(EnvJob::Installing(_))) {
                    self.env_job = Some(EnvJob::Installing(p));
                }
            }
            EnvEvent::Installed(result) => {
                self.env_job = None;
                match result {
                    Ok(r) => self.log(
                        Level::Info,
                        format!(
                            "pixi: installed {}, removed {} in {:.1} s",
                            crate::view::count(r.changed, "package", "packages"),
                            r.removed,
                            r.elapsed.as_secs_f64()
                        ),
                    ),
                    Err(e) => self.log(Level::Error, format!("pixi: {e}")),
                }
                return self.load_env();
            }
        }
        Task::none()
    }

    /// Solves the manifest's environments into `pixi.lock`, unless a solve
    /// is running.
    fn lock_env(&mut self) -> Task<Message> {
        let (Some(root), Some(Ok(manifest))) = (self.pixi_root(), &self.pixi) else {
            return Task::none();
        };
        if self.env_job.is_some() {
            return Task::none();
        }
        let request = match manifest.solve_request() {
            Ok(r) => r,
            Err(e) => {
                self.log(Level::Warning, format!("pixi: {e}"));
                return Task::none();
            }
        };
        self.env_job = Some(EnvJob::Locking);
        self.log(Level::Info, "pixi: solving the environments".to_owned());
        Task::perform(
            async move {
                let cache = dataworks_env::cache_dir().map_err(|e| e.to_string())?;
                dataworks_env::solve(&root, &request, &cache)
                    .await
                    .map_err(|e| e.to_string())
            },
            |r| Message::Env(EnvEvent::Locked(r)),
        )
    }

    /// Installs the default environment as `pixi.lock` pins it, reporting
    /// progress, unless an install is running.
    fn install_env(&mut self) -> Task<Message> {
        let (Some(root), Some(platform)) = (self.pixi_root(), dataworks_env::Subdir::current())
        else {
            return Task::none();
        };
        if self.env_job.is_some() {
            return Task::none();
        }
        self.env_job = Some(EnvJob::Installing(Progress {
            fetched: 0,
            linked: 0,
            total: 0,
        }));
        self.log(
            Level::Info,
            "pixi: installing the default environment".to_owned(),
        );
        let stream = iced::stream::channel(64, async move |mut out| {
            let result = match dataworks_env::package_cache_dir() {
                Ok(cache) => {
                    let progress = out.clone();
                    dataworks_env::install(
                        &root,
                        dataworks_env::DEFAULT_ENVIRONMENT,
                        platform,
                        &cache,
                        move |p| {
                            // Progress is best effort: a full channel drops it.
                            let _dropped = progress.clone().try_send(EnvEvent::Progress(p));
                        },
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            let _closed = out
                .send(EnvEvent::Installed(result.map_err(|e| e.to_string())))
                .await;
        });
        Task::run(stream, Message::Env)
    }

    /// Re-reads `pixi.toml` and the environments after either changed.
    pub(super) fn reload_pixi(&mut self) -> Task<Message> {
        self.pixi = self.explorer.root.as_deref().and_then(PixiManifest::load);
        self.load_env()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::tests::{LOCK, app};
    use crate::args::Args;

    #[test]
    fn reads_lock_and_prefixes() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.load_env();
        assert!(a.pixi_root().is_none(), "not a pixi workspace");

        fs::write(d.path().join("pixi.toml"), "[workspace]\nname = \"p\"\n").unwrap();
        let _task = a.reload_pixi();
        assert!(a.pixi_root().is_some(), "now it is");
        let info = read(d.path()).unwrap();
        assert_eq!(info, EnvInfo::default(), "no lock yet");
        assert!(info.drift("default").is_none(), "nothing locked");

        let platform = dataworks_env::current_platform().unwrap();
        fs::write(
            d.path().join("pixi.lock"),
            LOCK.replace("PLATFORM", platform),
        )
        .unwrap();
        let _task = a.update(Message::Env(EnvEvent::Loaded(read(d.path()))));
        let info = a.env.clone().unwrap().unwrap();
        assert_eq!(
            info.drift("default").unwrap().missing,
            ["tzdata"],
            "not installed"
        );
        assert!(
            a.log.last().unwrap().text.contains("1 package to install"),
            "logged"
        );
        let meta = dataworks_env::prefix(d.path(), "default").join("conda-meta");
        fs::create_dir_all(&meta).unwrap();
        fs::write(meta.join("tzdata-2025a-h78e105d_0.json"), "{}").unwrap();
        let _task = a.update(Message::Env(EnvEvent::Loaded(read(d.path()))));
        let info = a.env.clone().unwrap().unwrap();
        assert!(info.drift("default").unwrap().is_empty(), "installed");

        fs::write(meta.join("broken.json"), "{}").unwrap();
        let broken = read(d.path());
        assert!(broken.is_err(), "unreadable prefix");
        let _task = a.update(Message::Env(EnvEvent::Loaded(broken)));
        assert!(matches!(a.env, Some(Err(_))), "error kept");
        fs::write(d.path().join("pixi.lock"), "version: [").unwrap();
        assert!(read(d.path()).is_err(), "broken lock");
    }

    #[test]
    fn installs_with_progress() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Env(EnvEvent::Install));
        assert_eq!(a.env_job, None, "no pixi workspace");
        fs::write(d.path().join("pixi.toml"), "[workspace]\n").unwrap();
        let _task = a.reload_pixi();
        let _task = a.update(Message::Env(EnvEvent::Install));
        let start = Progress {
            fetched: 0,
            linked: 0,
            total: 0,
        };
        assert_eq!(a.env_job, Some(EnvJob::Installing(start)), "installing");
        let _task = a.update(Message::Env(EnvEvent::Install));
        let _task = a.update(Message::Env(EnvEvent::Lock));
        assert_eq!(
            a.env_job,
            Some(EnvJob::Installing(start)),
            "one job at a time"
        );
        let p = Progress {
            fetched: 2,
            linked: 1,
            total: 3,
        };
        let _task = a.update(Message::Env(EnvEvent::Progress(p)));
        assert_eq!(a.env_job, Some(EnvJob::Installing(p)), "moved on");
        let report = InstallReport {
            changed: 3,
            removed: 1,
            elapsed: std::time::Duration::from_secs(2),
        };
        let _task = a.update(Message::Env(EnvEvent::Installed(Ok(report))));
        assert_eq!(a.env_job, None, "done");
        assert!(
            a.log
                .last()
                .unwrap()
                .text
                .contains("installed 3 packages, removed 1"),
            "logged"
        );
        let _task = a.update(Message::Env(EnvEvent::Progress(p)));
        assert_eq!(a.env_job, None, "late progress ignored");
        let _task = a.update(Message::Env(EnvEvent::Installed(Err("disk".into()))));
        assert_eq!(a.log.last().unwrap().level, Level::Error, "failure logged");
    }

    #[test]
    fn locks_the_manifest() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let _task = a.update(Message::Env(EnvEvent::Lock));
        assert_eq!(a.env_job, None, "no pixi workspace");

        fs::write(
            d.path().join("pixi.toml"),
            "[workspace]\nchannels = []\nplatforms = []\n[dependencies]\nx = { path = \"x\" }\n",
        )
        .unwrap();
        let _task = a.reload_pixi();
        let _task = a.update(Message::Env(EnvEvent::Lock));
        assert_eq!(a.env_job, None, "source dependencies are refused");
        assert!(a.log.last().unwrap().text.contains("source"), "and why");

        fs::write(d.path().join("pixi.toml"), "[workspace]\n").unwrap();
        let _task = a.reload_pixi();
        let _task = a.update(Message::Env(EnvEvent::Lock));
        assert_eq!(a.env_job, Some(EnvJob::Locking), "solving");
        let _task = a.update(Message::Env(EnvEvent::Lock));
        let _task = a.update(Message::Env(EnvEvent::Install));
        assert_eq!(a.env_job, Some(EnvJob::Locking), "one job at a time");
        let report = SolveReport {
            packages: 3,
            elapsed: std::time::Duration::from_millis(1500),
        };
        let _task = a.update(Message::Env(EnvEvent::Locked(Ok(report))));
        assert_eq!(a.env_job, None, "done");
        assert!(
            a.log.last().unwrap().text.contains("locked 3 packages"),
            "logged"
        );
        let _task = a.update(Message::Env(EnvEvent::Locked(Err("nope".into()))));
        assert_eq!(a.log.last().unwrap().level, Level::Error, "failure logged");
    }
}
