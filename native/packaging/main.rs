//! Reproduce a native package with a clean staging directory. Only this build
//! helper works with archives or compilers. Its code is never linked into Caelum.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

mod linux;
mod notices;
mod runtime;

const FEATURES: &str = "desktop,packaged-speech";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let flag = |name| args.iter().any(|a| a == name);
    if flag("--help") {
        println!(
            "caelum-package [--test | --check | --prepare-only] [--no-installer] [--distribution=TARGET] [--no-portable]\nLinux targets: debian-12, ubuntu-24.04, ubuntu-26.04, arch, fedora-43, appimage.\nUse --no-portable with an installer or distribution to omit the extra ZIP or tar.gz.\nRun from the native crate. CAELUM_PACKAGE_CACHE can point to a populated archive directory."
        );
        return Ok(());
    }
    let distro = linux::distribution(&args)?;
    ensure!(
        args.iter().all(|a| matches!(
            a.as_str(),
            "--test" | "--check" | "--prepare-only" | "--no-installer" | "--no-portable"
        ) || a.starts_with("--distribution=")),
        "Unknown packaging option."
    );
    ensure!(
        cfg!(target_arch = "x86_64") && (cfg!(windows) || cfg!(target_os = "linux")),
        "Packaging requires x64 Windows or Linux."
    );
    ensure!(
        !(flag("--check") || flag("--prepare-only")) || args.len() == 1,
        "Run --check or --prepare-only on its own."
    );
    let portable = !flag("--no-portable");
    ensure!(
        portable || distro.is_some() || (cfg!(windows) && !flag("--no-installer")),
        "Use --no-portable with a Windows installer or a Linux distribution."
    );
    let native = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    env::set_current_dir(&native)?;
    let repo = native.parent().context("Missing source root.")?;
    let target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let meta: Value = serde_json::from_slice(&output(cargo("metadata").args([
        "--format-version",
        "1",
        "--filter-platform",
        target,
    ]))?)?;
    let target_dir = PathBuf::from(
        meta["target_directory"]
            .as_str()
            .context("Missing Cargo output directory.")?,
    );
    let work = target_dir.join("packaging");
    fs::create_dir_all(&work)?;
    let _lock = lock(&work)?;
    let ct2 = package_source(&meta, "ct2rs-sys")?.join("CTranslate2");
    let runtime = runtime::prepare(&work, &ct2)?;
    if flag("--prepare-only") {
        println!("Build libraries in {}", runtime.lib.display());
        return Ok(());
    }
    if flag("--check") {
        run(
            Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
                .args(["fmt", "--all", "--", "--check"]),
        )?;
        run(runtime.environment(&mut cargo("clippy")).args([
            "--features",
            "package",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]))?;
    }
    if flag("--test") || flag("--check") {
        run(runtime.environment(&mut cargo("test")).args([
            "--features",
            "package",
            "--",
            "--test-threads=2",
        ]))?;
    }
    if flag("--check") {
        return Ok(());
    }
    let mut build = cargo("build");
    remap_paths(&mut build, target, repo)?;
    run(runtime
        .environment(&mut build)
        .args(["--release", "--bin", "caelum"]))?;

    let os = if cfg!(windows) { "windows" } else { "linux" };
    let label = format!("Caelum-{VERSION}-{os}-x64");
    let output = repo.join("dist/native");
    fs::create_dir_all(&output)?;
    let tmp = tempfile::Builder::new()
        .prefix(".package-")
        .tempdir_in(&output)?;
    let stage = tmp.path().join(&label);
    fs::create_dir(&stage)?;
    let bin = if cfg!(windows) {
        stage.clone()
    } else {
        stage.join("lib/caelum")
    };
    fs::create_dir_all(&bin)?;
    let exe = if cfg!(windows) {
        "caelum.exe"
    } else {
        "caelum"
    };
    fs::copy(target_dir.join("release").join(exe), bin.join(exe))
        .context("Cannot stage the release executable.")?;
    runtime.stage(&bin)?;
    notices::collect(&meta, &stage, &runtime.licenses, repo, os)?;
    if cfg!(target_os = "linux") {
        linux_layout(repo, &stage, &bin)?;
    }
    caelum_native::blas::verified_path(&bin)?;
    let size = check_package(&stage)?;
    ensure!(
        size < 400_000_000,
        "The base package is over the 400 MB budget."
    );
    // Use a disposable profile and avoid the compiler's DLL search paths.
    let profile = tempfile::tempdir()?;
    let mut smoke = Command::new(bin.join(exe));
    smoke
        .current_dir(profile.path())
        .arg("--profile")
        .arg(profile.path())
        .args(["models", "list"]);
    if cfg!(windows) {
        smoke.env(
            "PATH",
            PathBuf::from(env::var_os("SystemRoot").context("Missing SystemRoot.")?)
                .join("System32"),
        );
    } else {
        smoke.env_remove("LD_LIBRARY_PATH");
    }
    let result = output_text(&mut smoke)?;
    let expected = caelum_native::models::catalog()
        .iter()
        .filter(|model| !model.retired())
        .map(|model| model.id.as_str());
    ensure!(
        !result.is_empty()
            && result
                .lines()
                .map(|line| line.split('\t').next().unwrap_or_default())
                .eq(expected),
        "Staged model list does not match the active catalog."
    );
    println!("Verified {size} installed bytes before installer bookkeeping.");
    if cfg!(windows) {
        let zip = format!("{label}.zip");
        if portable {
            write_zip(&stage, &tmp.path().join(&zip))?;
        }
        if !flag("--no-installer") {
            let installer = format!("{label}-setup.exe");
            let removal = tmp.path().join("uninstall-files.nsh");
            let mut script = File::create(&removal)?;
            for file in files(&stage)? {
                let path = file
                    .strip_prefix(&stage)?
                    .to_str()
                    .context("Invalid installation path.")?;
                ensure!(
                    !path.contains(['$', '"', '\n', '\r', '*', '?']),
                    "Invalid file in installer."
                );
                writeln!(script, "Delete \"$INSTDIR\\{path}\"")?;
            }
            drop(script);
            let mut nsis =
                Command::new(env::var_os("MAKENSIS").unwrap_or_else(|| "makensis".into()));
            nsis.args(["/V2", "/INPUTCHARSET", "UTF8"])
                .arg(format!("/DSTAGE={}", stage.display()))
                .arg(format!("/DOUT={}", tmp.path().join(&installer).display()))
                .arg(format!("/DVERSION={VERSION}"))
                .arg(format!("/DKIB={}", size.div_ceil(1024)))
                .arg(format!("/DREMOVAL={}", removal.display()))
                .arg(native.join("packaging/windows.nsi"));
            run(&mut nsis)?;
            publish(tmp.path(), &output, &installer)?;
        }
        if portable {
            publish(tmp.path(), &output, &zip)?;
        }
    } else {
        let epoch = env::var("SOURCE_DATE_EPOCH")
            .ok()
            .map(|s| s.parse::<u64>())
            .transpose()?
            .unwrap_or_else(|| chrono::Utc::now().timestamp().max(0) as u64);
        // Build the optional archive before adding target-specific update metadata.
        let archive = portable
            .then(|| linux::portable(tmp.path(), &label, epoch))
            .transpose()?;
        if let Some(target) = distro {
            if target == "appimage" {
                runtime::appimage_tools(&work, tmp.path())?;
            }
            let package = linux::build(target, &stage, tmp.path(), size, epoch)?;
            publish(tmp.path(), &output, &package)?;
        }
        if let Some(name) = archive {
            publish(tmp.path(), &output, &name)?;
        }
    }
    // Replace only directories this tool previously staged.
    let dest = output.join(&label);
    if dest.exists() {
        ensure!(
            !dest.is_symlink() && dest.join("licenses/dependencies.json").is_file(),
            "Refusing to overwrite an unrelated directory."
        );
        fs::rename(&dest, tmp.path().join("previous"))
            .context("Close the earlier staged build and try again.")?;
    }
    if let Err(e) = fs::rename(&stage, &dest) {
        if tmp.path().join("previous").exists() {
            fs::rename(tmp.path().join("previous"), &dest)?;
        }
        return Err(e.into());
    }
    println!("Application directory: {}", dest.display());
    Ok(())
}

fn lock(work: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(work.join("build.lock"))?;
    file.try_lock()
        .context("Another native package is being built.")?;
    Ok(file)
}

/// Rust includes source locations in panic messages even after stripping.
/// Keep the builder's home, registry and checkout out of distributed binaries.
fn remap_paths(build: &mut Command, target: &str, repo: &Path) -> Result<()> {
    let mut maps = Vec::new();
    // MSVC also embeds source paths in wide strings emitted by C++ assert,
    // including paths to cxxbridge headers generated under the build tree.
    let mut cl = env::var_os("CL").unwrap_or_default();
    if cfg!(windows) {
        cl.push(" /experimental:deterministic");
    }
    for (root, label) in [
        (
            env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
            "~",
        ),
        (env::var_os("CARGO_HOME"), "cargo"),
        (Some(repo.as_os_str().to_owned()), "caelum"),
    ] {
        if let Some(dir) = root.filter(|p| Path::new(p).is_absolute()) {
            let dir = dir.to_str().context("Non-UTF-8 build directory.")?;
            maps.push(format!("--remap-path-prefix={dir}={label}"));
            if cfg!(windows) {
                cl.push(format!(" \"/pathmap:{dir}={label}\""));
            }
        }
    }
    if cfg!(windows) {
        build.env("CL", cl);
    }
    // Cargo chooses exactly one of these inputs. Keep any supplied flags,
    // including flags containing spaces, when appending our remappings.
    if let Ok(encoded) = env::var("CARGO_ENCODED_RUSTFLAGS") {
        if !encoded.is_empty() {
            maps.insert(0, encoded);
        }
    } else if let Ok(flags) = env::var("RUSTFLAGS") {
        maps.splice(0..0, flags.split_ascii_whitespace().map(str::to_owned));
    } else {
        build.arg("--config").arg(format!(
            "target.{target}.rustflags={}",
            serde_json::to_string(&maps)?
        ));
        return Ok(());
    }
    build.env("CARGO_ENCODED_RUSTFLAGS", maps.join("\x1f"));
    Ok(())
}

fn cargo(cmd: &str) -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args([
        cmd,
        "--locked",
        "--no-default-features",
        "--features",
        FEATURES,
    ]);
    cargo
}
fn run(cmd: &mut Command) -> Result<()> {
    let code = cmd
        .status()
        .with_context(|| format!("Cannot launch {:?}", cmd.get_program()))?;
    ensure!(code.success(), "{:?} returned {code}", cmd.get_program());
    Ok(())
}
fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    let result = cmd
        .output()
        .with_context(|| format!("Cannot launch {:?}", cmd.get_program()))?;
    ensure!(
        result.status.success(),
        "{:?} failed: {}",
        cmd.get_program(),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(result.stdout)
}
fn output_text(cmd: &mut Command) -> Result<String> {
    Ok(String::from_utf8(output(cmd)?)?)
}
fn package_source(meta: &Value, name: &str) -> Result<PathBuf> {
    let package = meta["packages"]
        .as_array()
        .and_then(|v| v.iter().find(|p| p["name"] == name))
        .context("Dependency absent from Cargo metadata.")?;
    let manifest = Path::new(
        package["manifest_path"]
            .as_str()
            .context("Missing manifest path.")?,
    );
    Ok(manifest
        .parent()
        .context("Incomplete Cargo source.")?
        .to_owned())
}
fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut all = vec![];
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_file() {
            all.push(entry.path())
        } else if kind.is_dir() {
            all.extend(files(&entry.path())?);
        }
    }
    all.sort();
    Ok(all)
}
fn check_package(stage: &Path) -> Result<u64> {
    let mut size = 0;
    for path in files(stage)? {
        let lower = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        ensure!(
            !lower.contains("webview2loader")
                && !lower.starts_with("python")
                && ![
                    "py",
                    "pyc",
                    "pyd",
                    "onnx",
                    "gguf",
                    "safetensors",
                    "pdb",
                    "sqlite",
                    "toml",
                    "whl"
                ]
                .contains(&path.extension().unwrap_or_default().to_str().unwrap_or("")),
            "Unexpected file in package: {}",
            path.display()
        );
        size += path.metadata()?.len();
    }
    Ok(size)
}
fn write_zip(stage: &Path, dest: &Path) -> Result<()> {
    let mut zip = zip::ZipWriter::new(File::create(dest)?);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6));
    for path in files(stage)? {
        let name = path
            .strip_prefix(stage)?
            .to_str()
            .context("Invalid file name.")?
            .replace('\\', "/");
        zip.start_file(name, opts)?;
        io::copy(&mut File::open(path)?, &mut zip)?;
    }
    zip.finish()?.sync_all()?;
    Ok(())
}
fn publish(temp: &Path, destination: &Path, name: &str) -> Result<()> {
    let src = temp.join(name);
    let sum = caelum_native::models::sha256(&src)?;
    let bytes = src.metadata()?.len();
    let path = destination.join(name);
    fs::rename(src, &path)?;
    fs::write(
        destination.join(format!("{name}.sha256")),
        format!("{sum}  {name}\n"),
    )?;
    println!("{} ({bytes} bytes) SHA-256 {sum}", path.display());
    Ok(())
}
fn linux_layout(repo: &Path, stage: &Path, bin: &Path) -> Result<()> {
    for name in [
        "bin",
        "share/applications",
        "share/icons/hicolor/scalable/apps",
    ] {
        fs::create_dir_all(stage.join(name))?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("../lib/caelum/caelum", stage.join("bin/caelum"))?;
    for icon in ["caelum.svg", "caelum-symbolic.svg"] {
        fs::copy(
            repo.join("native/assets/icons/hicolor/scalable/apps")
                .join(icon),
            stage.join("share/icons/hicolor/scalable/apps").join(icon),
        )?;
    }
    fs::copy(
        repo.join("packaging/io.caelum.Dictation.desktop"),
        stage.join("share/applications/io.caelum.Dictation.desktop"),
    )?;
    for path in files(bin)? {
        let name = path.file_name().unwrap().to_string_lossy();
        // The pinned BLAS binaries already resolve their private dependencies
        // relative to $ORIGIN. Modifying them would invalidate their digests.
        if caelum_native::blas::LIBRARIES
            .iter()
            .any(|&(file, _)| file == name)
        {
            continue;
        }
        if name == "caelum" || name.contains(".so") {
            run(Command::new("patchelf")
                .args(["--set-rpath", "$ORIGIN"])
                .arg(path))?;
        }
    }
    Ok(())
}
