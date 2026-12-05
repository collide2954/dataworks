// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// A pixi.lock (format 6) with a default and a `test` environment.
const LOCK: &str = r"version: 6
environments:
  default:
    channels:
    - url: https://conda.anaconda.org/conda-forge/
    packages:
      linux-64:
      - conda: https://conda.anaconda.org/conda-forge/linux-64/python-3.13.1-ha99a958_102_cp313.conda
      - conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
      - pypi: https://files.pythonhosted.org/packages/00/aa/narwhals-1.20.0-py3-none-any.whl
      osx-arm64:
      - conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
  test:
    channels:
    - url: https://conda.anaconda.org/conda-forge/
    packages:
      linux-64:
      - conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
packages:
- conda: https://conda.anaconda.org/conda-forge/linux-64/python-3.13.1-ha99a958_102_cp313.conda
  build_number: 102
  depends:
  - tzdata
  license: Python-2.0
  size: 33263183
  timestamp: 1733407937000
- conda: https://conda.anaconda.org/conda-forge/noarch/tzdata-2025a-h78e105d_0.conda
  license: LicenseRef-Public-Domain
  noarch: generic
  size: 122921
  timestamp: 1737119101183
- pypi: https://files.pythonhosted.org/packages/00/aa/narwhals-1.20.0-py3-none-any.whl
  name: narwhals
  version: 1.20.0
  requires_python: '>=3.8'
";

#[test]
fn reads_the_lock_for_a_platform() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(read_lock(d.path(), "linux-64").unwrap(), None, "no lock");
    fs::write(d.path().join(LOCK_FILE), LOCK).unwrap();
    let lock = read_lock(d.path(), "linux-64").unwrap().unwrap();
    assert_eq!(lock.platform, "linux-64", "platform");
    let names: Vec<&str> = lock.environments.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["default", "test"], "default first");
    let env = lock.environment(DEFAULT_ENVIRONMENT).unwrap();
    assert_eq!(
        env.channels,
        ["https://conda.anaconda.org/conda-forge/"],
        "channels"
    );
    let python = &env.packages[0];
    assert_eq!(
        (python.name.as_str(), python.version.as_str()),
        ("python", "3.13.1"),
        "conda packages first, by name"
    );
    assert_eq!(python.build.as_deref(), Some("ha99a958_102_cp313"), "build");
    assert_eq!(python.size, Some(33_263_183), "size");
    let pypi = env.packages.last().unwrap();
    assert_eq!(
        (pypi.name.as_str(), pypi.version.as_str(), pypi.kind),
        ("narwhals", "1.20.0", Kind::PyPi),
        "then PyPI"
    );
    assert!(lock.environment("nope").is_none(), "unknown environment");

    let mac = read_lock(d.path(), "osx-arm64").unwrap().unwrap();
    assert_eq!(
        mac.environments.len(),
        1,
        "only environments with the platform"
    );
    let none = read_lock(d.path(), "win-64").unwrap().unwrap();
    assert!(none.environments.is_empty(), "platform not locked");

    fs::write(d.path().join(LOCK_FILE), "version: [").unwrap();
    assert!(
        matches!(read_lock(d.path(), "linux-64"), Err(EnvError::Lock(_))),
        "broken lock"
    );
    assert!(
        parse_lock("nope", d.path(), "linux-64").is_err(),
        "not a lock"
    );
    assert_eq!(
        parse_lock(LOCK, d.path(), "linux-64").unwrap(),
        lock,
        "text and file agree"
    );
}

#[test]
fn compares_prefixes_with_the_lock() {
    let d = tempfile::tempdir().unwrap();
    let lock = parse_lock(LOCK, d.path(), "linux-64").unwrap();
    let env = lock.environment(DEFAULT_ENVIRONMENT).unwrap();
    let prefix = prefix(d.path(), DEFAULT_ENVIRONMENT);
    assert!(prefix.ends_with(".pixi/envs/default"), "pixi's layout");
    assert!(installed(&prefix).unwrap().is_empty(), "not installed");
    let all = drift(env, &[]);
    assert_eq!(all.missing, ["python", "tzdata"], "everything missing");
    assert!(!all.is_empty(), "drifted");

    let meta = prefix.join("conda-meta");
    fs::create_dir_all(&meta).unwrap();
    fs::write(meta.join("python-3.13.1-ha99a958_102_cp313.json"), "{}").unwrap();
    fs::write(meta.join("tzdata-2024b-hc8b5060_0.json"), "{}").unwrap();
    fs::write(meta.join("zlib-1.3.1-hb9d3cd8_2.json"), "{}").unwrap();
    fs::write(meta.join("history"), "").unwrap();
    let have = installed(&prefix).unwrap();
    assert_eq!(have.len(), 3, "conda-meta records only: {have:?}");
    assert_eq!(have[0].build, "ha99a958_102_cp313", "from the file name");
    let d2 = drift(env, &have);
    assert!(d2.missing.is_empty(), "all present");
    assert_eq!(d2.changed, ["tzdata"], "another version");
    assert_eq!(d2.extra, ["zlib"], "not locked");

    fs::remove_file(meta.join("tzdata-2024b-hc8b5060_0.json")).unwrap();
    fs::remove_file(meta.join("zlib-1.3.1-hb9d3cd8_2.json")).unwrap();
    fs::write(meta.join("tzdata-2025a-h78e105d_0.json"), "{}").unwrap();
    assert!(
        drift(env, &installed(&prefix).unwrap()).is_empty(),
        "matches"
    );

    fs::write(meta.join("broken.json"), "{}").unwrap();
    assert!(
        matches!(installed(&prefix), Err(EnvError::Prefix { .. })),
        "unreadable record"
    );
}

#[test]
fn knows_the_current_platform() {
    let p = current_platform().unwrap();
    assert!(p.contains('-'), "{p}");
}

/// Writes a tiny `noarch` conda package `hello-1.0-0.tar.bz2` into `dir`.
fn hello_package(dir: &Path) -> PathBuf {
    let src = dir.join("hello-src");
    fs::create_dir_all(src.join("info")).unwrap();
    fs::create_dir_all(src.join("share")).unwrap();
    fs::write(
        src.join("info/index.json"),
        r#"{"name": "hello", "version": "1.0", "build": "0", "build_number": 0,
            "depends": [], "noarch": "generic", "subdir": "noarch"}"#,
    )
    .unwrap();
    fs::write(
        src.join("info/paths.json"),
        r#"{"paths": [{"_path": "share/hello.txt", "path_type": "hardlink",
            "size_in_bytes": 6}], "paths_version": 1}"#,
    )
    .unwrap();
    fs::write(src.join("share/hello.txt"), "hello\n").unwrap();
    let archive = dir.join("hello-1.0-0.tar.bz2");
    let files = ["info/index.json", "info/paths.json", "share/hello.txt"].map(|f| src.join(f));
    rattler_package_streaming::write::write_tar_bz2_package(
        fs::File::create(&archive).unwrap(),
        &src,
        &files,
        rattler_conda_types::compression_level::CompressionLevel::Default,
        None,
        None,
    )
    .unwrap();
    archive
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_from_the_lock() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let platform = Subdir::current().unwrap();
    let cache = root.join("cache");
    assert!(
        matches!(
            locked_records(root, "default", platform),
            Err(EnvError::Lock(_))
        ),
        "no lock"
    );
    let archive = hello_package(root);
    let url = format!(
        "file:///{}",
        archive
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );
    fs::write(
        root.join(LOCK_FILE),
        format!(
            "version: 6\nenvironments:\n  default:\n    channels: []\n    packages:\n      \
             {platform}:\n      - conda: {url}\npackages:\n\
             - conda: {url}\n  name: hello\n  version: '1.0'\n  \
             build: '0'\n  subdir: noarch\n  noarch: generic\n"
        ),
    )
    .unwrap();
    assert!(
        locked_records(root, "nope", platform).is_err(),
        "no such environment"
    );
    let other = if platform == Subdir::Win64 {
        Subdir::Linux64
    } else {
        Subdir::Win64
    };
    assert!(
        locked_records(root, "default", other).is_err(),
        "platform not locked"
    );

    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = std::sync::Arc::clone(&seen);
    let report = install(root, "default", platform, &cache, move |p| {
        log.lock().unwrap().push(p);
    })
    .await
    .unwrap();
    assert_eq!((report.changed, report.removed), (1, 0), "installed");
    let prefix = prefix(root, "default");
    assert_eq!(
        fs::read_to_string(prefix.join("share/hello.txt")).unwrap(),
        "hello\n",
        "linked"
    );
    let last = *seen.lock().unwrap().last().unwrap();
    assert_eq!((last.linked, last.total), (1, 1), "progress reported");
    let lock = read_lock(root, platform.as_str()).unwrap().unwrap();
    let env = lock.environment("default").unwrap();
    assert!(
        drift(env, &installed(&prefix).unwrap()).is_empty(),
        "matches the lock"
    );
    let again = install(root, "default", platform, &cache, |_| {})
        .await
        .unwrap();
    assert_eq!(again.changed, 0, "nothing to do");
    assert!(
        package_cache_dir()
            .unwrap()
            .starts_with(cache_dir().unwrap()),
        "a cache folder"
    );

    let broken = install(root, "nope", platform, &cache, |_| {}).await;
    assert!(broken.is_err(), "unknown environment");
}

/// Writes a local channel with `hello` 1.0 and 2.0 (2.0 needs `dep`) for
/// `noarch`, and empty `linux-64` and `win-64` subdirs.
fn local_channel(dir: &Path) -> PathBuf {
    let channel = dir.join("channel");
    let record = |name: &str, version: &str, depends: &str| {
        format!(
            r#""{name}-{version}-0.tar.bz2": {{"name": "{name}", "version": "{version}",
                "build": "0", "build_number": 0, "depends": [{depends}],
                "subdir": "noarch", "noarch": "generic"}}"#
        )
    };
    for subdir in ["noarch", "linux-64", "win-64"] {
        fs::create_dir_all(channel.join(subdir)).unwrap();
        let packages = if subdir == "noarch" {
            [
                record("hello", "1.0", ""),
                record("hello", "2.0", r#""dep >=1""#),
                record("dep", "1.0", ""),
            ]
            .join(",")
        } else {
            String::new()
        };
        fs::write(
            channel.join(subdir).join("repodata.json"),
            format!(
                r#"{{"info": {{"subdir": "{subdir}"}}, "packages": {{{packages}}}, "packages.conda": {{}}}}"#
            ),
        )
        .unwrap();
    }
    channel
}

#[tokio::test(flavor = "multi_thread")]
async fn solves_into_the_lock() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let cache = root.join("cache");
    let channel = local_channel(root);
    let request = |specs: &[&str]| SolveRequest {
        channels: vec![channel.to_string_lossy().into_owned()],
        platforms: vec!["linux-64".into(), "win-64".into()],
        environments: vec![
            (
                DEFAULT_ENVIRONMENT.into(),
                specs.iter().map(|s| (*s).to_owned()).collect(),
            ),
            ("empty".into(), Vec::new()),
        ],
    };
    let report = solve(root, &request(&["hello 1.*"]), &cache).await.unwrap();
    assert_eq!(report.packages, 2, "hello on both platforms");
    let lock = read_lock(root, "win-64").unwrap().unwrap();
    let env = lock.environment(DEFAULT_ENVIRONMENT).unwrap();
    let versions: Vec<(&str, &str)> = env
        .packages
        .iter()
        .map(|p| (p.name.as_str(), p.version.as_str()))
        .collect();
    assert_eq!(versions, [("hello", "1.0")], "pinned by the spec");
    assert!(
        lock.environment("empty").unwrap().packages.is_empty(),
        "an empty environment is still locked"
    );

    solve(root, &request(&["hello"]), &cache).await.unwrap();
    let lock = read_lock(root, "linux-64").unwrap().unwrap();
    let env = lock.environment(DEFAULT_ENVIRONMENT).unwrap();
    assert_eq!(env.packages[0].version, "1.0", "the locked version is kept");
    fs::remove_file(root.join(LOCK_FILE)).unwrap();
    solve(root, &request(&["hello"]), &cache).await.unwrap();
    let lock = read_lock(root, "linux-64").unwrap().unwrap();
    let names: Vec<(&str, &str)> = lock.environments[0]
        .packages
        .iter()
        .map(|p| (p.name.as_str(), p.version.as_str()))
        .collect();
    assert_eq!(
        names,
        [("dep", "1.0"), ("hello", "2.0")],
        "without a lock, the newest, with its dependency"
    );

    for (specs, why) in [(&["nothing"][..], "unsolvable"), (&[">>>"][..], "bad spec")] {
        let e = solve(root, &request(specs), &cache).await.unwrap_err();
        assert!(matches!(e, EnvError::Solve(_)), "{why}: {e}");
    }
    let mut bad = request(&[]);
    bad.platforms = vec!["nope-64".into()];
    assert!(solve(root, &bad, &cache).await.is_err(), "bad platform");
}
