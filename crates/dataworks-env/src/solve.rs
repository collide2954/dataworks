// SPDX-License-Identifier: Apache-2.0
//! Solving: the conda packages each environment asks for, resolved against
//! the channels' repodata for every platform and written to `pixi.lock`.
//! The previous lock's versions are preferred, so a re-solve changes as
//! little as it can. PyPI packages are not resolved here: those already
//! locked are kept, and pixi resolves the rest.

use std::path::Path;
use std::time::{Duration, Instant};

use rattler_conda_types::package::BuildString;
use rattler_conda_types::{
    Channel, ChannelConfig, GenericVirtualPackage, MatchSpec, ParseStrictness, RepoDataRecord,
    Subdir,
};
use rattler_lock::{LockFile, LockFileBuilder, PlatformData};
use rattler_repodata_gateway::Gateway;
use rattler_solve::{SolverImpl as _, SolverTask, resolvo};

use crate::{EnvError, LOCK_FILE};

/// What to solve: the parts of `pixi.toml` that decide the lock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SolveRequest {
    /// Channel names (`conda-forge`) or URLs, highest priority first.
    pub channels: Vec<String>,
    /// Platforms to lock, e.g. `linux-64`.
    pub platforms: Vec<String>,
    /// Each environment and the conda match specs it asks for, e.g.
    /// `python 3.13.*`.
    pub environments: Vec<(String, Vec<String>)>,
}

/// What a solve did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveReport {
    /// Conda packages locked, summed over environments and platforms.
    pub packages: usize,
    /// Wall-clock time.
    pub elapsed: Duration,
}

fn solve_error(e: impl std::fmt::Display) -> EnvError {
    EnvError::Solve(e.to_string())
}

/// Solves `request` and writes `pixi.lock` in `root`, with repodata cached
/// in `cache`.
///
/// # Errors
///
/// Fails when a channel, platform or spec is not valid, repodata cannot be
/// fetched, an environment has no solution, or the lock cannot be written.
pub async fn solve(
    root: &Path,
    request: &SolveRequest,
    cache: &Path,
) -> Result<SolveReport, EnvError> {
    let start = Instant::now();
    let (channels, platforms) = parse_request(root, request)?;
    let previous = LockFile::from_path(&root.join(LOCK_FILE)).ok();
    let gateway = Gateway::builder().with_cache_dir(cache).finish();
    let mut builder = LockFileBuilder::new()
        .with_platforms(
            platforms
                .iter()
                .map(|s| PlatformData {
                    name: s.into(),
                    subdir: *s,
                    virtual_packages: Vec::new(),
                })
                .collect(),
        )
        .map_err(solve_error)?;
    let mut packages = 0;
    for (env, specs) in &request.environments {
        let specs = specs
            .iter()
            .map(|s| MatchSpec::from_str(s, ParseStrictness::Lenient).map_err(solve_error))
            .collect::<Result<Vec<_>, _>>()?;
        builder.set_channels(
            env.as_str(),
            channels.iter().map(|c| c.base_url.to_string()),
        );
        let old = previous
            .as_ref()
            .and_then(|l| Some((l, l.environment(env)?)));
        if let Some(indexes) = old.as_ref().and_then(|(_, e)| e.pypi_indexes()) {
            builder.set_pypi_indexes(env.as_str(), indexes.clone());
        }
        for &platform in &platforms {
            let old_platform = old
                .as_ref()
                .and_then(|(l, e)| Some((e, l.platform(platform.as_str())?)));
            let locked: Vec<RepoDataRecord> = old_platform
                .and_then(|(e, p)| e.conda_repodata_records(p).ok()?)
                .unwrap_or_default();
            let records = solve_platform(&gateway, &channels, &specs, platform, &locked)
                .await
                .map_err(|e| solve_error(format!("{env} on {platform}: {e}")))?;
            builder
                .add_environment_platform(env.as_str(), platform.as_str())
                .map_err(solve_error)?;
            packages += records.len();
            for record in records {
                builder
                    .add_conda_package(env.as_str(), platform.as_str(), record.into())
                    .map_err(solve_error)?;
            }
            let pypi = old_platform.and_then(|(e, p)| e.pypi_packages(p));
            for package in pypi.into_iter().flatten() {
                builder
                    .add_pypi_package(env.as_str(), platform.as_str(), package.clone())
                    .map_err(solve_error)?;
            }
        }
    }
    builder
        .finish()
        .to_path(&root.join(LOCK_FILE))
        .map_err(solve_error)?;
    Ok(SolveReport {
        packages,
        elapsed: start.elapsed(),
    })
}

/// The request's channels, relative to `root` for local paths, and its
/// platforms.
fn parse_request(
    root: &Path,
    request: &SolveRequest,
) -> Result<(Vec<Channel>, Vec<Subdir>), EnvError> {
    let config = ChannelConfig::default_with_root_dir(root.to_path_buf());
    let channels = request
        .channels
        .iter()
        .map(|c| Channel::from_str(c, &config).map_err(|e| solve_error(format!("{c}: {e}"))))
        .collect::<Result<Vec<_>, _>>()?;
    let platforms = request
        .platforms
        .iter()
        .map(|p| {
            p.parse::<Subdir>()
                .map_err(|e| solve_error(format!("{p}: {e}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((channels, platforms))
}

/// Fetches the repodata `specs` can reach on `platform` and solves them,
/// preferring the `locked` versions.
async fn solve_platform(
    gateway: &Gateway,
    channels: &[Channel],
    specs: &[MatchSpec],
    platform: Subdir,
    locked: &[RepoDataRecord],
) -> Result<Vec<RepoDataRecord>, String> {
    let records = gateway
        .query(
            channels.to_vec(),
            [platform, Subdir::NoArch],
            specs.to_vec(),
        )
        .recursive(true)
        .execute()
        .await
        .map_err(|e| e.to_string())?
        .repodata;
    let task = SolverTask {
        locked_packages: locked.iter().collect(),
        virtual_packages: virtual_packages(platform),
        specs: specs.to_vec(),
        ..SolverTask::from_iter(records.iter())
    };
    resolvo::Solver
        .solve(task)
        .map(|s| s.records)
        .map_err(|e| e.to_string())
}

/// The system a lock assumes for `platform`: pixi's default system
/// requirements (glibc 2.28 and Linux 4.18, macOS 13), so a lock solved on
/// one machine installs on any machine pixi supports.
fn virtual_packages(platform: Subdir) -> Vec<GenericVirtualPackage> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    if platform.is_unix() {
        out.push(("__unix", "0"));
    }
    if platform.is_linux() {
        out.extend([("__linux", "4.18"), ("__glibc", "2.28")]);
    } else if platform.is_osx() {
        out.push(("__osx", "13.0"));
    } else if platform.is_windows() {
        out.push(("__win", "0"));
    }
    out.into_iter()
        .filter_map(|(name, version)| {
            Some(GenericVirtualPackage {
                name: name.parse().ok()?,
                version: version.parse().ok()?,
                build_string: BuildString::new_unchecked("0"),
            })
        })
        .collect()
}
