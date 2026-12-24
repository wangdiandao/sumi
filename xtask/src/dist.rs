//! `cargo run -p xtask -- dist`: builds the installers of
//! `docs/release.md#installer-packaging` for the host platform.
//!
//! ```text
//! cargo run -p xtask -- dist [--target <triple>] [--out <dir>] [--no-build]
//! ```
//!
//! - Windows: NSIS 3.x installer (`makensis`, or `MAKENSIS`).
//! - macOS: `Sumi.app` in a DMG (`hdiutil`, ad-hoc `codesign` when present).
//! - Linux: AppImage (`appimagetool`, or `APPIMAGETOOL`) and `.deb`
//!   (`dpkg-deb`, `dpkg-shlibdeps`).
//!
//! The version is `[workspace.package].version`. Every artifact gets a
//! `<artifact>.sha256`, and `SHA256SUMS.txt` lists every artifact in the
//! output directory (A13). Packaging inputs live in `packaging/`.

use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Name of the aggregate checksum file (`sumi_net::CHECKSUMS_FILE`).
pub const CHECKSUMS_FILE: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arch {
    X64,
    Arm64,
}

impl Arch {
    /// Label in Windows and macOS artifact names.
    fn label(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }

    /// Label in AppImage names (the AppImage convention).
    fn appimage(self) -> &'static str {
        match self {
            Self::X64 => "x86_64",
            Self::Arm64 => "aarch64",
        }
    }

    /// Debian architecture.
    fn deb(self) -> &'static str {
        match self {
            Self::X64 => "amd64",
            Self::Arm64 => "arm64",
        }
    }
}

/// Operating system and architecture of a target triple.
fn platform(triple: &str) -> Result<(Os, Arch), String> {
    let arch = match triple.split('-').next() {
        Some("x86_64") => Arch::X64,
        Some("aarch64") => Arch::Arm64,
        _ => return Err(format!("unsupported architecture in `{triple}`")),
    };
    let os = if triple.contains("-windows") {
        Os::Windows
    } else if triple.contains("-apple-darwin") {
        Os::Macos
    } else if triple.contains("-linux") {
        Os::Linux
    } else {
        return Err(format!("unsupported operating system in `{triple}`"));
    };
    Ok((os, arch))
}

/// Artifact file names for `version` (`docs/release.md#installer-packaging`).
fn artifact_names(os: Os, arch: Arch, version: &str) -> Vec<String> {
    match os {
        Os::Windows => vec![format!("Sumi-{version}-windows-{}-setup.exe", arch.label())],
        Os::Macos => vec![format!("Sumi-{version}-macos-{}.dmg", arch.label())],
        Os::Linux => vec![
            format!("Sumi-{version}-linux-{}.AppImage", arch.appimage()),
            format!("sumi_{version}_{}.deb", arch.deb()),
        ],
    }
}

/// `MAJOR.MINOR.PATCH` of a SemVer version (no pre-release or build).
fn core_version(version: &str) -> &str {
    version.split(['-', '+']).next().unwrap_or(version)
}

/// Debian version: a SemVer pre-release sorts before the release (`~`).
fn deb_version(version: &str) -> String {
    let no_build = version.split('+').next().unwrap_or(version);
    match no_build.split_once('-') {
        Some((core, pre)) => format!("{core}~{pre}"),
        None => no_build.to_owned(),
    }
}

/// Lowercase hex SHA-256 of a file.
fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut hex = String::with_capacity(64);
    for b in hasher.finalize().iter() {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

/// True for release artifacts (not checksum files).
fn is_artifact(name: &str) -> bool {
    (name.starts_with("Sumi-") || name.starts_with("sumi_"))
        && [".exe", ".dmg", ".AppImage", ".deb"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

/// Writes `<artifact>.sha256` for `artifacts` and `SHA256SUMS.txt` for
/// every artifact in `dir` (`sha256sum` format: `<hex>  <name>`).
pub fn write_checksums(dir: &Path, artifacts: &[PathBuf]) -> Result<(), String> {
    for artifact in artifacts {
        let name = file_name(artifact)?;
        let line = format!("{}  {name}\n", sha256_file(artifact)?);
        write(&dir.join(format!("{name}.sha256")), line.as_bytes())?;
    }
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_artifact(n))
        .collect();
    names.sort();
    let mut sums = String::new();
    for name in &names {
        let _ = writeln!(sums, "{}  {name}", sha256_file(&dir.join(name))?);
    }
    write(&dir.join(CHECKSUMS_FILE), sums.as_bytes())
}

fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("bad file name: {}", path.display()))
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::copy(from, to)
        .map(drop)
        .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

fn run(cmd: &mut Command) -> Result<(), String> {
    eprintln!("running {cmd:?}");
    let status = cmd
        .status()
        .map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} failed: {status}", cmd.get_program()))
    }
}

fn output(cmd: &mut Command) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if !out.status.success() {
        return Err(format!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `tool` from the environment variable `env`, else `PATH`.
fn tool(env: &str, name: &str) -> PathBuf {
    std::env::var_os(env).map_or_else(|| PathBuf::from(name), PathBuf::from)
}

/// Replaces `@KEY@` placeholders of a template.
fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(template.to_owned(), |text, (k, v)| {
        text.replace(&format!("@{k}@"), v)
    })
}

/// License notices shipped next to the executable: Sumi's license, the
/// bundled fonts' OFL texts and the bundled dictionaries' licenses. The
/// themes, fonts, dictionary and help documents themselves are compiled
/// into the executable.
fn license_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = vec![("LICENSE.txt".to_owned(), root.join("LICENSE"))];
    let groups = [
        ("crates/sumi-theme/fonts", "OFL.txt", "font"),
        ("crates/sumi-spell/dictionaries", "LICENSE", "dictionary"),
    ];
    for (dir, file, prefix) in groups {
        let dir = root.join(dir);
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.join(file).is_file())
            .collect();
        entries.sort();
        for entry in entries {
            let name = file_name(&entry)?;
            out.push((format!("{prefix}-{name}-{file}"), entry.join(file)));
        }
    }
    Ok(out.into_iter().map(|(n, p)| (fix_ext(&n), p)).collect())
}

fn fix_ext(name: &str) -> String {
    if Path::new(name).extension().is_some() {
        name.to_owned()
    } else {
        format!("{name}.txt")
    }
}

fn copy_licenses(root: &Path, to: &Path) -> Result<(), String> {
    for (name, src) in license_files(root)? {
        copy(&src, &to.join(name))?;
    }
    Ok(())
}

/// Inputs shared by the platform packagers.
#[derive(Debug)]
struct Ctx {
    root: PathBuf,
    version: String,
    repository: String,
    arch: Arch,
    binary: PathBuf,
    stage: PathBuf,
    out: PathBuf,
}

impl Ctx {
    fn packaging(&self, rel: &str) -> PathBuf {
        self.root.join("packaging").join(rel)
    }

    fn template(&self, rel: &str, vars: &[(&str, &str)]) -> Result<String, String> {
        let path = self.packaging(rel);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(fill(&text, vars))
    }
}

fn find_makensis() -> PathBuf {
    if let Some(p) = std::env::var_os("MAKENSIS") {
        return PathBuf::from(p);
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(var) {
            let p = Path::new(&dir).join("NSIS").join("makensis.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from("makensis")
}

fn windows(ctx: &Ctx, name: &str) -> Result<Vec<PathBuf>, String> {
    let app = ctx.stage.join("app");
    copy(&ctx.binary, &app.join("sumi.exe"))?;
    copy_licenses(&ctx.root, &app.join("resources").join("licenses"))?;
    let installer = ctx.out.join(name);
    let script = ctx.packaging("windows/sumi.nsi");
    run(Command::new(find_makensis())
        .arg("-V2")
        .arg("-INPUTCHARSET")
        .arg("UTF8")
        .arg(format!("-DVERSION={}", ctx.version))
        .arg(format!(
            "-DVERSION_NUMERIC={}.0",
            core_version(&ctx.version)
        ))
        .arg(format!("-DARCH={}", ctx.arch.label()))
        .arg(format!("-DSTAGE={}", app.display()))
        .arg(format!(
            "-DLICENSE_FILE={}",
            ctx.root.join("LICENSE").display()
        ))
        .arg(format!("-DOUTFILE={}", installer.display()))
        .arg(&script))?;
    Ok(vec![installer])
}

fn macos(ctx: &Ctx, name: &str) -> Result<Vec<PathBuf>, String> {
    let dmg_root = ctx.stage.join("dmg");
    let bundle = dmg_root.join("Sumi.app");
    let contents = bundle.join("Contents");
    let exe = contents.join("MacOS").join("sumi");
    copy(&ctx.binary, &exe)?;
    set_executable(&exe)?;
    let plist = ctx.template(
        "macos/Info.plist",
        &[("CORE_VERSION", core_version(&ctx.version))],
    )?;
    write(&contents.join("Info.plist"), plist.as_bytes())?;
    write(&contents.join("PkgInfo"), b"APPL????")?;
    copy_licenses(&ctx.root, &contents.join("Resources").join("licenses"))?;
    // Signing and notarization are settled for 0.1.0; an ad-hoc signature
    // keeps the bundle consistent for Apple Silicon.
    if Command::new("codesign").arg("--help").output().is_ok() {
        run(Command::new("codesign")
            .args(["--force", "--deep", "--sign", "-"])
            .arg(&bundle))?;
    }
    applications_link(&dmg_root)?;
    let dmg = ctx.out.join(name);
    let _ = fs::remove_file(&dmg);
    run(Command::new("hdiutil")
        .args([
            "create", "-volname", "Sumi", "-fs", "HFS+", "-format", "UDZO", "-ov",
        ])
        .arg("-srcfolder")
        .arg(&dmg_root)
        .arg(&dmg))?;
    Ok(vec![dmg])
}

#[cfg(unix)]
fn applications_link(dmg_root: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink("/Applications", dmg_root.join("Applications"))
        .map_err(|e| format!("Applications link: {e}"))
}

#[cfg(not(unix))]
fn applications_link(_: &Path) -> Result<(), String> {
    Err("macOS packages are built on macOS".into())
}

/// Installs the executable, desktop entry and icon under `usr/`.
fn linux_tree(ctx: &Ctx, root: &Path) -> Result<(), String> {
    let exe = root.join("usr/bin/sumi");
    copy(&ctx.binary, &exe)?;
    set_executable(&exe)?;
    copy(
        &ctx.packaging("linux/sumi.desktop"),
        &root.join("usr/share/applications/sumi.desktop"),
    )?;
    copy(
        &ctx.packaging("linux/sumi.svg"),
        &root.join("usr/share/icons/hicolor/scalable/apps/sumi.svg"),
    )?;
    copy_licenses(&ctx.root, &root.join("usr/share/doc/sumi"))
}

fn linux(ctx: &Ctx, names: &[String]) -> Result<Vec<PathBuf>, String> {
    let [appimage_name, deb_name] = names else {
        return Err("expected an AppImage and a .deb name".into());
    };

    // AppImage.
    let appdir = ctx.stage.join("Sumi.AppDir");
    linux_tree(ctx, &appdir)?;
    copy(&ctx.packaging("linux/AppRun"), &appdir.join("AppRun"))?;
    set_executable(&appdir.join("AppRun"))?;
    copy(
        &ctx.packaging("linux/sumi.desktop"),
        &appdir.join("sumi.desktop"),
    )?;
    copy(&ctx.packaging("linux/sumi.svg"), &appdir.join("sumi.svg"))?;
    let appimage = ctx.out.join(appimage_name);
    let _ = fs::remove_file(&appimage);
    run(Command::new(tool("APPIMAGETOOL", "appimagetool"))
        .env("ARCH", ctx.arch.appimage())
        .env("APPIMAGE_EXTRACT_AND_RUN", "1")
        .arg(&appdir)
        .arg(&appimage))?;

    // Debian package.
    let debroot = ctx.stage.join("deb");
    linux_tree(ctx, &debroot)?;
    let depends = deb_depends(ctx, &debroot.join("usr/bin/sumi"))?;
    let size_kib = dir_size(&debroot.join("usr"))?.div_ceil(1024).to_string();
    let control = ctx.template(
        "linux/control",
        &[
            ("VERSION", &deb_version(&ctx.version)),
            ("ARCH", ctx.arch.deb()),
            ("DEPENDS", &depends),
            ("INSTALLED_SIZE", &size_kib),
            ("HOMEPAGE", &ctx.repository),
        ],
    )?;
    write(&debroot.join("DEBIAN/control"), control.as_bytes())?;
    let copyright = format!(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n\
         Upstream-Name: Sumi\nSource: {}\n\nFiles: *\nLicense: Apache-2.0\n \
         See /usr/share/doc/sumi/LICENSE.txt; bundled font and dictionary\n \
         licenses are in the same directory.\n",
        ctx.repository
    );
    write(
        &debroot.join("usr/share/doc/sumi/copyright"),
        copyright.as_bytes(),
    )?;
    let deb = ctx.out.join(deb_name);
    run(Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group", "-Zxz"])
        .arg(&debroot)
        .arg(&deb))?;
    Ok(vec![appimage, deb])
}

/// Libraries GPUI loads at run time (`dlopen`), which `dpkg-shlibdeps`
/// cannot see.
const DLOPEN_DEPENDS: &[&str] = &[
    "libvulkan1",
    "libxkbcommon0",
    "libxkbcommon-x11-0",
    "libwayland-client0",
    "libx11-xcb1",
    "libfontconfig1",
];

/// `Depends:` of the `.deb`: `dpkg-shlibdeps` plus [`DLOPEN_DEPENDS`].
fn deb_depends(ctx: &Ctx, exe: &Path) -> Result<String, String> {
    let work = ctx.stage.join("shlibdeps");
    write(
        &work.join("debian/control"),
        b"Source: sumi\n\nPackage: sumi\nArchitecture: any\n",
    )?;
    let out = output(
        Command::new("dpkg-shlibdeps")
            .args(["-O", "-e"])
            .arg(exe)
            .current_dir(&work),
    )?;
    let found = out
        .lines()
        .find_map(|l| l.strip_prefix("shlibs:Depends="))
        .unwrap_or_default();
    Ok(merge_depends(found, DLOPEN_DEPENDS))
}

/// Appends `extra` packages that `depends` does not already name.
fn merge_depends(depends: &str, extra: &[&str]) -> String {
    let mut items: Vec<String> = depends
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let named = |item: &str, pkg: &str| {
        item.split('|')
            .any(|alt| alt.split_whitespace().next() == Some(pkg))
    };
    for pkg in extra {
        if !items.iter().any(|i| named(i, pkg)) {
            items.push((*pkg).to_owned());
        }
    }
    items.join(", ")
}

fn dir_size(dir: &Path) -> Result<u64, String> {
    let mut total = 0;
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        total += if meta.is_dir() {
            dir_size(&entry.path())?
        } else {
            meta.len()
        };
    }
    Ok(total)
}

fn host_triple() -> Result<String, String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let out = output(Command::new(rustc).arg("-vV"))?;
    out.lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(str::to_owned)
        .ok_or_else(|| "rustc -vV printed no host".into())
}

/// `[workspace.package]` version, repository URL and target directory.
fn workspace_info(metadata: &Value) -> Result<(String, String, PathBuf, PathBuf), String> {
    let app = metadata["packages"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["name"] == "sumi-app"))
        .ok_or("sumi-app is not in the workspace")?;
    let field = |v: &Value, what: &str| {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("cargo metadata has no {what}"))
    };
    Ok((
        field(&app["version"], "version")?,
        field(&app["repository"], "repository")?,
        PathBuf::from(field(&metadata["workspace_root"], "workspace root")?),
        PathBuf::from(field(&metadata["target_directory"], "target directory")?),
    ))
}

/// Entry point of `xtask dist`.
pub fn main(args: &[String]) -> Result<(), String> {
    let mut target = None;
    let mut out = None;
    let mut build = true;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--target" => target = Some(it.next().ok_or("--target needs a triple")?.clone()),
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a directory")?)),
            "--no-build" => build = false,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let metadata = crate::metadata()?;
    let (version, repository, root, target_dir) = workspace_info(&metadata)?;
    let triple = match &target {
        Some(t) => t.clone(),
        None => host_triple()?,
    };
    let (os, arch) = platform(&triple)?;
    if build {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut cmd = Command::new(cargo);
        cmd.args(["build", "--release", "--locked", "-p", "sumi-app"])
            .current_dir(&root);
        if let Some(t) = &target {
            cmd.args(["--target", t]);
        }
        run(&mut cmd)?;
    }
    let mut release = target_dir.clone();
    if let Some(t) = &target {
        release.push(t);
    }
    release.push("release");
    let binary = release.join(if os == Os::Windows {
        "sumi.exe"
    } else {
        "sumi"
    });
    if !binary.is_file() {
        return Err(format!("{} does not exist", binary.display()));
    }
    let out = match out {
        Some(o) if o.is_absolute() => o,
        Some(o) => std::env::current_dir().map_err(|e| e.to_string())?.join(o),
        None => target_dir.join("dist"),
    };
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let stage = target_dir.join("dist-stage").join(&triple);
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    }
    let ctx = Ctx {
        root,
        version: version.clone(),
        repository,
        arch,
        binary,
        stage,
        out: out.clone(),
    };
    let names = artifact_names(os, arch, &version);
    let artifacts = match os {
        Os::Windows => windows(&ctx, &names[0])?,
        Os::Macos => macos(&ctx, &names[0])?,
        Os::Linux => linux(&ctx, &names)?,
    };
    write_checksums(&out, &artifacts)?;
    for a in &artifacts {
        eprintln!("built {}", a.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_names_match_the_updater() {
        assert_eq!(
            artifact_names(Os::Windows, Arch::X64, "0.1.0"),
            ["Sumi-0.1.0-windows-x64-setup.exe"]
        );
        assert_eq!(
            artifact_names(Os::Macos, Arch::Arm64, "0.1.0"),
            ["Sumi-0.1.0-macos-arm64.dmg"]
        );
        assert_eq!(
            artifact_names(Os::Linux, Arch::X64, "0.2.0-beta.1"),
            [
                "Sumi-0.2.0-beta.1-linux-x86_64.AppImage",
                "sumi_0.2.0-beta.1_amd64.deb"
            ]
        );
        assert_eq!(
            artifact_names(Os::Linux, Arch::Arm64, "0.1.0"),
            ["Sumi-0.1.0-linux-aarch64.AppImage", "sumi_0.1.0_arm64.deb"]
        );
    }

    #[test]
    fn platforms_from_triples() {
        assert_eq!(
            platform("x86_64-pc-windows-msvc"),
            Ok((Os::Windows, Arch::X64))
        );
        assert_eq!(
            platform("aarch64-apple-darwin"),
            Ok((Os::Macos, Arch::Arm64))
        );
        assert_eq!(
            platform("x86_64-unknown-linux-gnu"),
            Ok((Os::Linux, Arch::X64))
        );
        assert!(platform("riscv64gc-unknown-linux-gnu").is_err());
    }

    #[test]
    fn versions() {
        assert_eq!(core_version("0.2.0-beta.1+abc"), "0.2.0");
        assert_eq!(deb_version("0.2.0-beta.1"), "0.2.0~beta.1");
        assert_eq!(deb_version("0.1.0+build.5"), "0.1.0");
        assert_eq!(deb_version("1.0.0"), "1.0.0");
    }

    #[test]
    fn depends_are_merged_without_duplicates() {
        assert_eq!(
            merge_depends(
                "libc6 (>= 2.34), libvulkan1 | libvulkan-dev",
                &["libvulkan1", "libxkbcommon0"]
            ),
            "libc6 (>= 2.34), libvulkan1 | libvulkan-dev, libxkbcommon0"
        );
        assert_eq!(merge_depends("", &["a"]), "a");
    }

    #[test]
    fn checksums_cover_every_artifact() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let a = dir.join("Sumi-0.1.0-windows-x64-setup.exe");
        fs::write(&a, b"abc").unwrap();
        fs::write(dir.join("sumi_0.1.0_amd64.deb"), b"").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        write_checksums(&dir, std::slice::from_ref(&a)).unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(
            fs::read_to_string(dir.join("Sumi-0.1.0-windows-x64-setup.exe.sha256")).unwrap(),
            format!("{abc}  Sumi-0.1.0-windows-x64-setup.exe\n")
        );
        assert_eq!(
            fs::read_to_string(dir.join(CHECKSUMS_FILE)).unwrap(),
            format!("{abc}  Sumi-0.1.0-windows-x64-setup.exe\n{empty}  sumi_0.1.0_amd64.deb\n")
        );
    }

    #[test]
    fn license_notices_are_found() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let files = license_files(&root).unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"LICENSE.txt"), "{names:?}");
        assert!(names.contains(&"font-open-sans-OFL.txt"), "{names:?}");
        assert!(names.contains(&"dictionary-en-US-LICENSE.txt"), "{names:?}");
        assert!(files.iter().all(|(_, p)| p.is_file()));
    }

    #[test]
    fn templates_are_filled() {
        assert_eq!(
            fill("v@VERSION@ @A@@A@", &[("VERSION", "1"), ("A", "x")]),
            "v1 xx"
        );
    }
}
