// SPDX-License-Identifier: Apache-2.0
//! Installing an environment exactly as `pixi.lock` pins it, in-process with
//! rattler: packages are downloaded into the package cache pixi also uses,
//! then linked into `.pixi/envs/<name>`. PyPI packages are left to pixi.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rattler::install::{Installer, Reporter, Transaction};
use rattler::package_cache::PackageCache;
use rattler_conda_types::{PrefixRecord, RepoDataRecord, Subdir};
use rattler_lock::LockFile;

use crate::{EnvError, LOCK_FILE, prefix};

/// How far an install has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Packages downloaded (or found in the cache) so far.
    pub fetched: usize,
    /// Packages linked into the environment so far.
    pub linked: usize,
    /// Packages the install fetches and links in all.
    pub total: usize,
}

/// What an install did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallReport {
    /// Packages installed or replaced.
    pub changed: usize,
    /// Packages removed.
    pub removed: usize,
    /// Wall-clock time.
    pub elapsed: Duration,
}

/// The cache shared with pixi: `$RATTLER_CACHE_DIR`, or the user cache
/// folder's `rattler/cache`. Repodata goes here, packages into
/// [`package_cache_dir`].
///
/// # Errors
///
/// Fails when the platform has no cache folder.
pub fn cache_dir() -> Result<PathBuf, EnvError> {
    rattler_cache::default_cache_dir().map_err(|e| EnvError::Install(e.to_string()))
}

/// The package cache shared with pixi: `pkgs` in [`cache_dir`].
///
/// # Errors
///
/// Fails when the platform has no cache folder.
pub fn package_cache_dir() -> Result<PathBuf, EnvError> {
    cache_dir().map(|d| d.join(rattler_cache::PACKAGE_CACHE_DIR))
}

/// The conda packages `pixi.lock` in `root` pins for environment `env` on
/// `platform`.
///
/// # Errors
///
/// Fails when the lock cannot be read or does not lock the environment for
/// the platform.
pub fn locked_records(
    root: &Path,
    env: &str,
    platform: Subdir,
) -> Result<Vec<RepoDataRecord>, EnvError> {
    let lock =
        LockFile::from_path(&root.join(LOCK_FILE)).map_err(|e| EnvError::Lock(e.to_string()))?;
    let environment = lock
        .environment(env)
        .ok_or_else(|| EnvError::Lock(format!("no environment {env}")))?;
    let locked = lock
        .platform(platform.as_str())
        .ok_or_else(|| EnvError::Lock(format!("{platform} is not locked")))?;
    environment
        .conda_repodata_records(locked)
        .map_err(|e| EnvError::Lock(e.to_string()))?
        .ok_or_else(|| EnvError::Lock(format!("{env} is not locked for {platform}")))
}

/// Installs environment `env` of the workspace at `root` as `pixi.lock`
/// pins it for `platform`, with packages cached in `cache`. `progress` is
/// called from the installer's threads as packages arrive.
///
/// # Errors
///
/// Fails when the lock cannot be read, a download fails, or a package
/// cannot be linked.
pub async fn install(
    root: &Path,
    env: &str,
    platform: Subdir,
    cache: &Path,
    progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Result<InstallReport, EnvError> {
    let start = Instant::now();
    let records = locked_records(root, env, platform)?;
    let reporter = Counter {
        fetched: AtomicUsize::new(0),
        linked: AtomicUsize::new(0),
        total: AtomicUsize::new(0),
        progress: Arc::new(progress),
    };
    let result = Installer::new()
        .with_package_cache(PackageCache::new(cache))
        .with_target_platform(platform)
        .with_reporter(reporter)
        .install(prefix(root, env), records)
        .await
        .map_err(|e| EnvError::Install(e.to_string()))?;
    let removed = result
        .transaction
        .operations
        .iter()
        .filter(|op| op.record_to_install().is_none())
        .count();
    Ok(InstallReport {
        changed: result.transaction.operations.len() - removed,
        removed,
        elapsed: start.elapsed(),
    })
}

/// Counts fetched and linked packages for [`Progress`].
struct Counter {
    fetched: AtomicUsize,
    linked: AtomicUsize,
    total: AtomicUsize,
    progress: Arc<dyn Fn(Progress) + Send + Sync>,
}

impl Counter {
    fn report(&self) {
        (self.progress)(Progress {
            fetched: self.fetched.load(Ordering::Relaxed),
            linked: self.linked.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
        });
    }
}

impl Reporter for Counter {
    fn on_transaction_start(&self, transaction: &Transaction<PrefixRecord, RepoDataRecord>) {
        self.total
            .store(transaction.packages_to_install(), Ordering::Relaxed);
        self.report();
    }
    fn on_transaction_operation_start(&self, _: usize) {}
    fn on_populate_cache_start(&self, operation: usize, _: &RepoDataRecord) -> usize {
        operation
    }
    fn on_validate_start(&self, cache_entry: usize) -> usize {
        cache_entry
    }
    fn on_validate_complete(&self, _: usize) {}
    fn on_download_start(&self, cache_entry: usize) -> usize {
        cache_entry
    }
    fn on_download_progress(&self, _: usize, _: u64, _: Option<u64>) {}
    fn on_download_completed(&self, _: usize) {}
    fn on_populate_cache_complete(&self, _: usize) {
        self.fetched.fetch_add(1, Ordering::Relaxed);
        self.report();
    }
    fn on_unlink_start(&self, operation: usize, _: &PrefixRecord) -> usize {
        operation
    }
    fn on_unlink_complete(&self, _: usize) {}
    fn on_link_start(&self, operation: usize, _: &RepoDataRecord) -> usize {
        operation
    }
    fn on_link_complete(&self, _: usize) {
        self.linked.fetch_add(1, Ordering::Relaxed);
        self.report();
    }
    fn on_transaction_operation_complete(&self, _: usize) {}
    fn on_transaction_complete(&self) {}
    fn on_post_link_start(&self, _: &str, _: &str) -> usize {
        0
    }
    fn on_post_link_complete(&self, _: usize, _: bool) {}
    fn on_pre_unlink_start(&self, _: &str, _: &str) -> usize {
        0
    }
    fn on_pre_unlink_complete(&self, _: usize, _: bool) {}
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn counts_what_the_installer_reports() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let c = Counter {
            fetched: AtomicUsize::new(0),
            linked: AtomicUsize::new(0),
            total: AtomicUsize::new(2),
            progress: Arc::new(move |p| sink.lock().unwrap().push(p)),
        };
        assert_eq!(c.on_validate_start(4), 4, "cache entry kept");
        c.on_validate_complete(4);
        assert_eq!(c.on_download_start(5), 5, "cache entry kept");
        c.on_download_progress(5, 10, Some(20));
        c.on_download_completed(5);
        c.on_populate_cache_complete(5);
        c.on_transaction_operation_start(0);
        c.on_unlink_complete(0);
        c.on_link_complete(0);
        c.on_transaction_operation_complete(0);
        assert_eq!(c.on_post_link_start("p", "s"), 0, "post-link");
        c.on_post_link_complete(0, true);
        assert_eq!(c.on_pre_unlink_start("p", "s"), 0, "pre-unlink");
        c.on_pre_unlink_complete(0, true);
        c.on_transaction_complete();
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen.last(),
            Some(&Progress {
                fetched: 1,
                linked: 1,
                total: 2
            }),
            "fetched and linked counted"
        );
    }
}
