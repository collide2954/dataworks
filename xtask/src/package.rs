// SPDX-License-Identifier: Apache-2.0
//! `cargo xtask package`: builds a release binary and wraps it the way each
//! OS expects, into `target/dist/`:
//!
//! * Linux: a `.tar.gz` (binary, desktop entry, icons) and a `.deb`.
//! * macOS: `DataWorks.app`, signed ad hoc, inside a `.dmg`.
//! * Windows: a portable `.zip` and a per-user NSIS installer.
//!
//! Options: `--target <TRIPLE>` cross-builds (an Intel Mac build on
//! Apple silicon), `--label <NAME>` names the files (default: the version, CI
//! passes `nightly`), `--skip-build` packages what is already built.
//! `DATAWORKS_COMMIT`, if set, is compiled into About.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::{run, say};

/// The app's id: the Wayland app id, the desktop entry's and icon's names
/// and the macOS bundle identifier.
const APP_ID: &str = "dev.dataworks.DataWorks";
/// Shown in installers and package managers.
const SUMMARY: &str = "A fast, visual data science IDE";
const MAINTAINER: &str = "The DataWorks Authors <https://github.com/collide2954/dataworks>";
/// Linux icon sizes (hicolor theme).
const LINUX_ICONS: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];

/// The OS a package is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    const fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Mac => "macos",
            Self::Windows => "windows",
        }
    }
}

/// What to build and how to name it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    os: Os,
    /// `x86_64` or `aarch64`.
    arch: String,
    /// `--target`, when cross-building.
    triple: Option<String>,
}

impl Target {
    /// The target from `--target`, else this machine.
    fn new(triple: Option<String>) -> Result<Self> {
        let Some(t) = triple else {
            let os = match std::env::consts::OS {
                "linux" => Os::Linux,
                "macos" => Os::Mac,
                "windows" => Os::Windows,
                other => bail!("cannot package for {other}"),
            };
            return Ok(Self {
                os,
                arch: std::env::consts::ARCH.to_owned(),
                triple: None,
            });
        };
        let arch = t.split('-').next().unwrap_or_default().to_owned();
        let os = if t.contains("linux") {
            Os::Linux
        } else if t.contains("apple") {
            Os::Mac
        } else if t.contains("windows") {
            Os::Windows
        } else {
            bail!("cannot package for {t}");
        };
        Ok(Self {
            os,
            arch,
            triple: Some(t),
        })
    }
}

/// Parsed `cargo xtask package` options.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    triple: Option<String>,
    label: Option<String>,
    skip_build: bool,
}

fn options(args: &[String]) -> Result<Options> {
    let mut out = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--target" => out.triple = Some(value()?),
            "--label" => out.label = Some(value()?),
            "--skip-build" => out.skip_build = true,
            other => bail!("unknown option {other}"),
        }
    }
    Ok(out)
}

/// Runs `cargo xtask package` with `args` (after the command name).
pub(crate) fn package(root: &Path, args: &[String]) -> Result<()> {
    let opts = options(args)?;
    let target = Target::new(opts.triple)?;
    let version = workspace_version(&fs::read_to_string(root.join("Cargo.toml"))?)?;
    let label = opts.label.unwrap_or_else(|| version.clone());
    // Absolute, since the packaging tools run in other folders.
    let target_dir = root.join(
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), PathBuf::from),
    );
    if !opts.skip_build {
        let mut build = vec!["build", "--release", "--locked", "-p", "dataworks"];
        if let Some(t) = &target.triple {
            build.extend(["--target", t]);
        }
        run(root, "cargo", &build)?;
    }
    let mut bin = target_dir.clone();
    if let Some(t) = &target.triple {
        bin.push(t);
    }
    bin.push("release");
    bin.push(if target.os == Os::Windows {
        "dataworks.exe"
    } else {
        "dataworks"
    });
    if !bin.is_file() {
        bail!("{} is missing; build it first", bin.display());
    }
    let dist = target_dir.join("dist");
    fs::create_dir_all(&dist)?;
    let base = format!("dataworks-{label}-{}-{}", target.os.name(), target.arch);
    let p = Package {
        root,
        dist: &dist,
        bin: &bin,
        base: &base,
        version: &version,
    };
    match target.os {
        Os::Linux => p.linux(&target.arch)?,
        Os::Mac => p.macos()?,
        Os::Windows => p.windows()?,
    }
    say(&format!("packages are in {}", dist.display()));
    Ok(())
}

/// The `[workspace.package]` version.
fn workspace_version(manifest: &str) -> Result<String> {
    manifest
        .lines()
        .skip_while(|l| l.trim() != "[workspace.package]")
        .find_map(|l| l.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
        .context("no [workspace.package] version in Cargo.toml")
}

/// What every package is made from.
struct Package<'a> {
    root: &'a Path,
    dist: &'a Path,
    bin: &'a Path,
    /// File name without extension, e.g. `dataworks-nightly-linux-x86_64`.
    base: &'a str,
    version: &'a str,
}

impl Package<'_> {
    /// A fresh staging folder in `dist`.
    fn stage(&self, name: &str) -> Result<PathBuf> {
        let dir = self.dist.join(name);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn copy(from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from, to).with_context(|| format!("copying {}", from.display()))?;
        Ok(())
    }

    fn docs(&self, dir: &Path) -> Result<()> {
        for doc in ["LICENSE", "NOTICE", "README.md"] {
            Self::copy(&self.root.join(doc), &dir.join(doc))?;
        }
        Ok(())
    }

    /// The binary, desktop entry and icons under `usr`-style `prefix`.
    fn linux_tree(&self, prefix: &Path) -> Result<()> {
        Self::copy(self.bin, &prefix.join("bin/dataworks"))?;
        let share = prefix.join("share");
        let apps = share.join("applications");
        fs::create_dir_all(&apps)?;
        fs::write(apps.join(format!("{APP_ID}.desktop")), desktop_entry())?;
        let icons = self.root.join("assets/icons");
        for size in LINUX_ICONS {
            Self::copy(
                &icons.join(format!("dataworks-{size}.png")),
                &share.join(format!("icons/hicolor/{size}x{size}/apps/{APP_ID}.png")),
            )?;
        }
        Self::copy(
            &self.root.join("assets/logo/dataworks.svg"),
            &share.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg")),
        )
    }

    fn linux(&self, arch: &str) -> Result<()> {
        let tree = self.stage(self.base)?;
        self.linux_tree(&tree)?;
        self.docs(&tree)?;
        let tarball = format!("{}.tar.gz", self.base);
        run(
            self.dist,
            "tar",
            &["-czf", &tarball, "--owner=0", "--group=0", self.base],
        )?;
        fs::remove_dir_all(&tree)?;

        let deb = self.stage(&format!("{}-deb", self.base))?;
        let usr = deb.join("usr");
        self.linux_tree(&usr)?;
        let doc = usr.join("share/doc/dataworks");
        Self::copy(&self.root.join("LICENSE"), &doc.join("copyright"))?;
        let size_kb = dir_size(&usr)?.div_ceil(1024);
        let control = deb.join("DEBIAN/control");
        fs::create_dir_all(deb.join("DEBIAN"))?;
        fs::write(&control, deb_control(self.version, arch, size_kb))?;
        let out = format!("{}.deb", self.base);
        run(
            self.dist,
            "dpkg-deb",
            &[
                "--build",
                "--root-owner-group",
                &deb.to_string_lossy(),
                &out,
            ],
        )?;
        fs::remove_dir_all(&deb)?;
        say(&format!("built {tarball} and {out}"));
        Ok(())
    }

    fn macos(&self) -> Result<()> {
        let stage = self.stage(self.base)?;
        let app = stage.join("DataWorks.app/Contents");
        Self::copy(self.bin, &app.join("MacOS/dataworks"))?;
        Self::copy(
            &self.root.join("assets/icons/dataworks.icns"),
            &app.join("Resources/dataworks.icns"),
        )?;
        fs::write(app.join("Info.plist"), info_plist(self.version))?;
        // Apple silicon refuses unsigned code; an ad hoc signature lets the
        // app run once the user allows it.
        run(
            &stage,
            "codesign",
            &["--force", "--deep", "--sign", "-", "DataWorks.app"],
        )?;
        #[cfg(unix)]
        std::os::unix::fs::symlink("/Applications", stage.join("Applications"))?;
        let dmg = format!("{}.dmg", self.base);
        run(
            self.dist,
            "hdiutil",
            &[
                "create",
                "-volname",
                "DataWorks",
                "-srcfolder",
                self.base,
                "-ov",
                "-format",
                "UDZO",
                &dmg,
            ],
        )?;
        fs::remove_dir_all(&stage)?;
        say(&format!("built {dmg}"));
        Ok(())
    }

    fn windows(&self) -> Result<()> {
        let stage = self.stage(self.base)?;
        Self::copy(self.bin, &stage.join("dataworks.exe"))?;
        self.docs(&stage)?;
        let zip = format!("{}.zip", self.base);
        // Windows' own tar (bsdtar) writes zip files with `-a`.
        run(self.dist, "tar", &["-a", "-c", "-f", &zip, self.base])?;
        let setup = format!("{}-setup.exe", self.base);
        let script = self.dist.join(format!("{}.nsi", self.base));
        fs::write(
            &script,
            nsis_script(&NsisFiles {
                version: self.version,
                out: &self.dist.join(&setup),
                exe: &stage.join("dataworks.exe"),
                icon: &self.root.join("assets/icons/dataworks.ico"),
                license: &stage.join("LICENSE"),
                notice: &stage.join("NOTICE"),
            }),
        )?;
        run(self.dist, "makensis", &["/V2", &script.to_string_lossy()])?;
        fs::remove_file(&script)?;
        fs::remove_dir_all(&stage)?;
        say(&format!("built {zip} and {setup}"));
        Ok(())
    }
}

/// Total size of the files under `dir`, in bytes.
fn dir_size(dir: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        total += if meta.is_dir() {
            dir_size(&entry.path())?
        } else {
            meta.len()
        };
    }
    Ok(total)
}

/// The freedesktop.org desktop entry.
fn desktop_entry() -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=DataWorks\n\
         GenericName=Data Science IDE\n\
         Comment={SUMMARY}\n\
         Exec=dataworks %F\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Development;IDE;Science;DataVisualization;\n\
         StartupWMClass={APP_ID}\n"
    )
}

/// A Debian version: `-` starts Debian's own revision, so pre-releases
/// use `~`, which also sorts them before the release.
fn deb_version(version: &str) -> String {
    version.replace('-', "~")
}

/// Debian's name for `arch`.
fn deb_arch(arch: &str) -> &str {
    match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// The `.deb` control file.
fn deb_control(version: &str, arch: &str, size_kb: u64) -> String {
    format!(
        "Package: dataworks\n\
         Version: {}\n\
         Architecture: {}\n\
         Maintainer: {MAINTAINER}\n\
         Installed-Size: {size_kb}\n\
         Depends: libc6, libgcc-s1, libstdc++6\n\
         Recommends: libvulkan1, libxkbcommon-x11-0, libwayland-client0, xdg-desktop-portal\n\
         Section: devel\n\
         Priority: optional\n\
         Homepage: https://github.com/collide2954/dataworks\n\
         Description: {SUMMARY}\n \
         Explore tables of any size, query them with SQL and run Python,\n \
         in one native app.\n",
        deb_version(version),
        deb_arch(arch),
    )
}

/// `1.2.3` from `1.2.3-alpha.1`: macOS wants plain numbers.
fn numeric_version(version: &str) -> &str {
    version.split(['-', '+']).next().unwrap_or(version)
}

/// The macOS bundle's `Info.plist`.
fn info_plist(version: &str) -> String {
    let short = numeric_version(version);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>DataWorks</string>
  <key>CFBundleDisplayName</key><string>DataWorks</string>
  <key>CFBundleIdentifier</key><string>{APP_ID}</string>
  <key>CFBundleExecutable</key><string>dataworks</string>
  <key>CFBundleIconFile</key><string>dataworks</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{short}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Apache License 2.0</string>
</dict>
</plist>
"#
    )
}

/// What the NSIS installer is made from.
struct NsisFiles<'a> {
    version: &'a str,
    out: &'a Path,
    exe: &'a Path,
    icon: &'a Path,
    license: &'a Path,
    notice: &'a Path,
}

/// The NSIS script of a per-user installer: no administrator rights, a
/// Start menu shortcut and an entry in Installed apps.
fn nsis_script(f: &NsisFiles<'_>) -> String {
    let numeric = numeric_version(f.version);
    let path = |p: &Path| p.display().to_string();
    NSIS.replace("@VERSION@", f.version)
        .replace("@NUMERIC@", &format!("{numeric}.0"))
        .replace("@OUT@", &path(f.out))
        .replace("@EXE@", &path(f.exe))
        .replace("@ICON@", &path(f.icon))
        .replace("@LICENSE@", &path(f.license))
        .replace("@NOTICE@", &path(f.notice))
}

const NSIS: &str = r#"Unicode true
!include "MUI2.nsh"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\DataWorks"

Name "DataWorks"
OutFile "@OUT@"
InstallDir "$LOCALAPPDATA\Programs\DataWorks"
InstallDirRegKey HKCU "Software\DataWorks" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "@NUMERIC@"
VIAddVersionKey "ProductName" "DataWorks"
VIAddVersionKey "ProductVersion" "@VERSION@"
VIAddVersionKey "FileVersion" "@VERSION@"
VIAddVersionKey "FileDescription" "DataWorks installer"
VIAddVersionKey "LegalCopyright" "The DataWorks Authors, Apache License 2.0"

!define MUI_ICON "@ICON@"
!define MUI_UNICON "@ICON@"
!define MUI_FINISHPAGE_RUN "$INSTDIR\dataworks.exe"
!insertmacro MUI_PAGE_LICENSE "@LICENSE@"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "DataWorks"
  SetOutPath "$INSTDIR"
  File "@EXE@"
  File "@LICENSE@"
  File "@NOTICE@"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\DataWorks.lnk" "$INSTDIR\dataworks.exe"
  WriteRegStr HKCU "Software\DataWorks" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "DataWorks"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "@VERSION@"
  WriteRegStr HKCU "${UNINST}" "Publisher" "The DataWorks Authors"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\dataworks.exe"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\dataworks.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\DataWorks.lnk"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\DataWorks"
SectionEnd
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_targets_and_options() {
        let t = |s: &str| Target::new(Some(s.to_owned())).unwrap();
        assert_eq!(t("x86_64-apple-darwin").os, Os::Mac, "macOS");
        assert_eq!(t("aarch64-unknown-linux-gnu").arch, "aarch64", "arch");
        assert_eq!(t("x86_64-pc-windows-msvc").os.name(), "windows", "Windows");
        assert!(
            Target::new(Some("wasm32-unknown-unknown".into())).is_err(),
            "unsupported"
        );
        assert!(Target::new(None).is_ok(), "this machine");
        let args: Vec<String> = ["--target", "x", "--label", "nightly", "--skip-build"]
            .map(str::to_owned)
            .into();
        assert_eq!(
            options(&args).unwrap(),
            Options {
                triple: Some("x".into()),
                label: Some("nightly".into()),
                skip_build: true
            },
            "all options"
        );
        assert!(options(&["--target".to_owned()]).is_err(), "missing value");
        assert!(options(&["--nope".to_owned()]).is_err(), "unknown");
    }

    #[test]
    fn reads_the_workspace_version() {
        let manifest =
            "[package]\nversion = \"9\"\n[workspace.package]\nversion = \"0.1.0-alpha.1\"\n";
        assert_eq!(
            workspace_version(manifest).unwrap(),
            "0.1.0-alpha.1",
            "workspace's"
        );
        assert!(workspace_version("[package]\n").is_err(), "none");
        let real = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml"));
        assert!(
            workspace_version(&real.unwrap()).is_ok(),
            "this repository's"
        );
    }

    #[test]
    fn describes_the_app_to_each_os() {
        let desktop = desktop_entry();
        assert!(desktop.contains(&format!("Icon={APP_ID}\n")), "{desktop}");
        let control = deb_control("0.1.0-alpha.1", "x86_64", 42);
        assert!(control.contains("Version: 0.1.0~alpha.1\n"), "{control}");
        assert!(control.contains("Architecture: amd64\n"), "{control}");
        assert!(control.contains("Installed-Size: 42\n"), "{control}");
        assert!(control.ends_with(" in one native app.\n"), "{control}");
        assert_eq!(deb_arch("aarch64"), "arm64", "arm");
        assert_eq!(deb_arch("riscv64"), "riscv64", "others as they are");
        let plist = info_plist("0.1.0-alpha.1");
        assert!(plist.contains("<string>0.1.0</string>"), "short version");
        assert!(plist.contains("<string>0.1.0-alpha.1</string>"), "build");
        let nsis = nsis_script(&NsisFiles {
            version: "0.1.0-alpha.1",
            out: Path::new("out.exe"),
            exe: Path::new("dataworks.exe"),
            icon: Path::new("i.ico"),
            license: Path::new("LICENSE"),
            notice: Path::new("NOTICE"),
        });
        assert!(nsis.contains("VIProductVersion \"0.1.0.0\""), "numeric");
        assert!(nsis.contains("OutFile \"out.exe\""), "output");
        assert!(!nsis.contains('@'), "every placeholder filled");
        assert!(nsis.contains("RequestExecutionLevel user"), "no admin");
    }

    #[test]
    fn sizes_folders() {
        let d = std::env::temp_dir().join(format!("xtask-size-{}", std::process::id()));
        fs::create_dir_all(d.join("a")).unwrap();
        fs::write(d.join("a/b"), [0; 10]).unwrap();
        fs::write(d.join("c"), [0; 5]).unwrap();
        assert_eq!(dir_size(&d).unwrap(), 15, "nested");
        fs::remove_dir_all(&d).unwrap();
    }
}
