// SPDX-License-Identifier: Apache-2.0
//! # dataworks-env
//!
//! pixi environments, read in-process with `rattler`: the packages
//! `pixi.lock` pins for this platform, the packages installed in each
//! environment's prefix (`.pixi/envs/<name>`), and how the two differ.
//! Everything here is synchronous and does file IO, so the app calls it from
//! its blocking pool.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use rattler_conda_types::Subdir;
use rattler_lock::{LockFile, LockedPackage as RawPackage};

// Linked only to align a feature with polars; see the workspace manifest.
use simd_json as _;

mod install;
mod solve;
pub use install::{InstallReport, Progress, cache_dir, install, locked_records, package_cache_dir};
pub use solve::{SolveReport, SolveRequest, solve};

/// The lock file in a pixi workspace.
pub const LOCK_FILE: &str = "pixi.lock";
/// The environment pixi uses when none is named.
pub const DEFAULT_ENVIRONMENT: &str = "default";

/// Errors reading environments.
#[derive(Debug, thiserror::Error)]
pub enum EnvError {
    /// `pixi.lock` could not be parsed.
    #[error("pixi.lock: {0}")]
    Lock(String),
    /// Solving failed.
    #[error("solve failed: {0}")]
    Solve(String),
    /// Installing failed.
    #[error("install failed: {0}")]
    Install(String),
    /// An environment prefix could not be read.
    #[error("{path}: {message}")]
    Prefix {
        /// The prefix.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
}

/// Where a package comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A conda package.
    Conda,
    /// A Python package from PyPI.
    PyPi,
}

/// A package pinned in `pixi.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPackage {
    /// Its name.
    pub name: String,
    /// Its exact version.
    pub version: String,
    /// The conda build string, if a conda package.
    pub build: Option<String>,
    /// Conda or PyPI.
    pub kind: Kind,
    /// Download size in bytes, when the lock records it.
    pub size: Option<u64>,
}

/// One environment of `pixi.lock`, for one platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedEnvironment {
    /// The environment's name.
    pub name: String,
    /// Channels it was solved against.
    pub channels: Vec<String>,
    /// Its packages for the platform, conda first, each kind by name.
    pub packages: Vec<LockedPackage>,
}

/// What `pixi.lock` pins for one platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock {
    /// The platform, e.g. `linux-64`.
    pub platform: String,
    /// Environments locked for the platform, `default` first.
    pub environments: Vec<LockedEnvironment>,
}

impl Lock {
    /// The environment called `name`.
    #[must_use]
    pub fn environment(&self, name: &str) -> Option<&LockedEnvironment> {
        self.environments.iter().find(|e| e.name == name)
    }
}

/// The conda platform this program runs on, e.g. `osx-arm64`.
#[must_use]
pub fn current_platform() -> Option<&'static str> {
    Subdir::current().map(Subdir::as_str)
}

/// Reads `pixi.lock` in `root` for `platform`. `Ok(None)` when there is no
/// lock file.
///
/// # Errors
///
/// Fails when the lock file cannot be read or parsed.
pub fn read_lock(root: &Path, platform: &str) -> Result<Option<Lock>, EnvError> {
    let path = root.join(LOCK_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let lock = LockFile::from_path(&path).map_err(|e| EnvError::Lock(e.to_string()))?;
    Ok(Some(lock_for(&lock, platform)))
}

/// Parses lock file text, for `platform`.
///
/// # Errors
///
/// Fails when the text is not a lock file.
pub fn parse_lock(text: &str, root: &Path, platform: &str) -> Result<Lock, EnvError> {
    let lock = LockFile::from_str_with_base_directory(text, Some(root))
        .map_err(|e| EnvError::Lock(e.to_string()))?;
    Ok(lock_for(&lock, platform))
}

fn lock_for(lock: &LockFile, platform: &str) -> Lock {
    let mut environments: Vec<LockedEnvironment> = lock
        .environments()
        .filter_map(|(name, env)| {
            let p = lock.platform(platform)?;
            let mut packages: Vec<LockedPackage> = env.packages(p)?.map(package).collect();
            packages.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
            Some(LockedEnvironment {
                name: name.to_owned(),
                channels: env.channels().iter().map(|c| c.url.clone()).collect(),
                packages,
            })
        })
        .collect();
    environments.sort_by(|a, b| {
        (a.name != DEFAULT_ENVIRONMENT)
            .cmp(&(b.name != DEFAULT_ENVIRONMENT))
            .then_with(|| a.name.cmp(&b.name))
    });
    Lock {
        platform: platform.to_owned(),
        environments,
    }
}

fn package(p: &RawPackage) -> LockedPackage {
    match p {
        RawPackage::Conda(c) => {
            let record = c.record();
            LockedPackage {
                name: c.name().as_source().to_owned(),
                version: record.map_or_else(String::new, |r| r.version.to_string()),
                build: record.map(|r| r.build.to_string()),
                kind: Kind::Conda,
                size: record.and_then(|r| r.size),
            }
        }
        RawPackage::Pypi(p) => LockedPackage {
            name: p.name().to_string(),
            version: p.version_string(),
            build: None,
            kind: Kind::PyPi,
            size: None,
        },
    }
}

/// Where pixi installs environment `name` of the workspace at `root`.
#[must_use]
pub fn prefix(root: &Path, name: &str) -> PathBuf {
    root.join(".pixi").join("envs").join(name)
}

/// A conda package installed in a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its build string.
    pub build: String,
}

/// The conda packages installed in `prefix`, by name. A missing prefix
/// holds none.
///
/// # Errors
///
/// Fails when `conda-meta` cannot be read.
pub fn installed(prefix: &Path) -> Result<Vec<Installed>, EnvError> {
    let records = rattler_conda_types::collect_minimal_prefix_records(prefix).map_err(|e| {
        EnvError::Prefix {
            path: prefix.to_path_buf(),
            message: e.to_string(),
        }
    })?;
    let mut out: Vec<Installed> = records
        .into_iter()
        .map(|r| Installed {
            name: r.name.as_source().to_owned(),
            version: r.version.to_string(),
            build: r.build.to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// How an installed environment differs from its lock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Drift {
    /// Locked conda packages not installed.
    pub missing: Vec<String>,
    /// Installed with another version or build than locked.
    pub changed: Vec<String>,
    /// Installed but not locked.
    pub extra: Vec<String>,
}

impl Drift {
    /// Whether the prefix matches the lock.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty() && self.extra.is_empty()
    }
}

/// Compares the conda packages of `locked` with what is `installed`. PyPI
/// packages are not compared: pixi installs them separately.
#[must_use]
pub fn drift(locked: &LockedEnvironment, installed: &[Installed]) -> Drift {
    let have: HashMap<&str, &Installed> = installed.iter().map(|i| (i.name.as_str(), i)).collect();
    let mut d = Drift::default();
    for p in locked.packages.iter().filter(|p| p.kind == Kind::Conda) {
        match have.get(p.name.as_str()) {
            None => d.missing.push(p.name.clone()),
            Some(i) if i.version != p.version || Some(&i.build) != p.build.as_ref() => {
                d.changed.push(p.name.clone());
            }
            Some(_) => {}
        }
    }
    d.extra = installed
        .iter()
        .filter(|i| {
            !locked
                .packages
                .iter()
                .any(|p| p.kind == Kind::Conda && p.name == i.name)
        })
        .map(|i| i.name.clone())
        .collect();
    d
}

#[cfg(test)]
mod tests;
